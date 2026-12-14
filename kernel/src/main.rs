#![no_std]
#![no_main]

#[cfg(feature = "panic_audio")]
mod audio;
mod framebuffer;

use bootloader_api::config::{BootloaderConfig, Mapping};
use bootloader_api::info::{FrameBuffer, MemoryRegionKind, MemoryRegions, PixelFormat};
use bootloader_api::{entry_point, BootInfo};
use core::arch::asm;
use core::panic::PanicInfo;
use core::ptr::{copy_nonoverlapping, write_bytes};
use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use framebuffer::Screen;
use x86_64::instructions::port::Port;
use x86_64::registers::control::{Cr0, Cr0Flags, Cr3, Cr4, Cr4Flags};
use x86_64::structures::paging::mapper::{MapToError, TranslateResult};
use x86_64::structures::paging::{
    FrameAllocator, Mapper, OffsetPageTable, Page, PageTable, PageTableFlags, PhysFrame, Size4KiB,
    Translate,
};
use x86_64::{PhysAddr, VirtAddr};

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const ET_DYN: u16 = 3;
const DT_NULL: u64 = 0;
const DT_RELA: u64 = 7;
const DT_RELASZ: u64 = 8;
const R_X86_64_RELATIVE: u64 = 8;
const INIT_LOAD_BASE: u64 = 0x200000;
const PF_X: u32 = 1 << 2;

#[derive(Clone, Copy)]
struct FbPassInfo {
    addr: u64,
    width: u64,
    height: u64,
    stride: u64,
    bpp: u64,
    is_bgr: u64,
}

pub static BOOTLOADER_CONFIG: BootloaderConfig = {
    let mut cfg = BootloaderConfig::new_default();
    cfg.mappings.physical_memory = Some(Mapping::Dynamic);
    cfg
};

static FRAMEBUFFER_PTR: AtomicPtr<FrameBuffer> = AtomicPtr::new(core::ptr::null_mut());
static PHYS_MEM_OFFSET: AtomicU64 = AtomicU64::new(0);

entry_point!(kernel_main, config = &BOOTLOADER_CONFIG);

struct BumpFrameAllocator<'a> {
    regions: &'a MemoryRegions,
    next_addr: u64,
}

impl<'a> BumpFrameAllocator<'a> {
    fn new(regions: &'a MemoryRegions) -> Self {
        Self { regions, next_addr: 0x100000 }
    }
}

unsafe impl<'a> FrameAllocator<Size4KiB> for BumpFrameAllocator<'a> {
    fn allocate_frame(&mut self) -> Option<PhysFrame<Size4KiB>> {
        for r in self.regions.iter() {
            if r.kind != MemoryRegionKind::Usable {
                continue;
            }
            let start = r.start.max(self.next_addr);
            let aligned = (start + 0xFFF) & !0xFFF;
            let end = r.end & !0xFFF;
            if aligned < end {
                self.next_addr = aligned + 0x1000;
                return Some(PhysFrame::containing_address(PhysAddr::new(aligned)));
            }
        }
        None
    }
}

unsafe fn enable_sse() {
    let mut cr0 = Cr0::read();
    cr0.remove(Cr0Flags::EMULATE_COPROCESSOR);
    cr0.remove(Cr0Flags::TASK_SWITCHED);
    cr0.insert(Cr0Flags::MONITOR_COPROCESSOR);
    Cr0::write(cr0);
    asm!("fninit", options(nomem, nostack));

    let mut cr4 = Cr4::read();
    cr4.insert(Cr4Flags::OSFXSR);
    cr4.insert(Cr4Flags::OSXMMEXCPT_ENABLE);
    Cr4::write(cr4);
}

unsafe fn active_level_4_table(phys_offset: VirtAddr) -> &'static mut PageTable {
    let (frame, _) = Cr3::read();
    let virt = phys_offset + frame.start_address().as_u64();
    &mut *(virt.as_mut_ptr() as *mut PageTable)
}

fn map_range(
    mapper: &mut OffsetPageTable<'_>,
    alloc: &mut BumpFrameAllocator<'_>,
    vaddr_start: u64,
    len: usize,
    flags: PageTableFlags,
) {
    if len == 0 {
        return;
    }
    let start = Page::containing_address(VirtAddr::new(vaddr_start));
    let end = Page::containing_address(VirtAddr::new(vaddr_start.saturating_add(len as u64).saturating_sub(1)));

    for page in Page::range_inclusive(start, end) {
        if let TranslateResult::Mapped { flags: old, .. } = mapper.translate(page.start_address()) {
            let mut merged = (old | flags) & !PageTableFlags::NO_EXECUTE;
            if old.contains(PageTableFlags::NO_EXECUTE) && flags.contains(PageTableFlags::NO_EXECUTE) {
                merged |= PageTableFlags::NO_EXECUTE;
            }
            if let Ok(flush) = unsafe { mapper.update_flags(page, merged) } {
                flush.flush();
            }
            continue;
        }
        let frame = alloc.allocate_frame().expect("OUT OF USABLE PHYSICAL FRAMES");
        match unsafe { mapper.map_to(page, frame, flags, alloc) } {
            Ok(flush) => flush.flush(),
            Err(MapToError::PageAlreadyMapped(_)) => {}
            Err(_) => panic!("FAILED TO MAP INIT PAGE"),
        }
    }
}

fn serial_init() {
    unsafe {
        Port::<u8>::new(0x3F9).write(0x00);
        Port::<u8>::new(0x3FB).write(0x80);
        Port::<u8>::new(0x3F8).write(0x03);
        Port::<u8>::new(0x3F9).write(0x00);
        Port::<u8>::new(0x3FB).write(0x03);
        Port::<u8>::new(0x3FA).write(0xC7);
        Port::<u8>::new(0x3FC).write(0x0B);
    }
}

fn serial_print(s: &str) {
    unsafe {
        let mut lsr = Port::<u8>::new(0x3FD);
        let mut thr = Port::<u8>::new(0x3F8);
        for &b in s.as_bytes() {
            if b == b'\n' {
                for _ in 0..10_000 {
                    if (lsr.read() & 0x20) != 0 {
                        break;
                    }
                }
                thr.write(b'\r');
            }
            for _ in 0..10_000 {
                if (lsr.read() & 0x20) != 0 {
                    break;
                }
            }
            thr.write(b);
        }
    }
}

fn boot_log(y: &mut usize, line: &str, rgb: (u8, u8, u8)) {
    serial_print(line);
    serial_print("\n");
    if let Some(fb) = unsafe { FRAMEBUFFER_PTR.load(Ordering::SeqCst).as_mut() } {
        Screen::new(fb).draw_str(20, *y, line, rgb);
        *y += 14;
    }
}

unsafe fn load_elf_and_jump(
    elf: &[u8],
    mapper: &mut OffsetPageTable<'_>,
    alloc: &mut BumpFrameAllocator<'_>,
    fb_info: FbPassInfo,
    y: &mut usize,
) -> ! {
    if elf.len() < 64 || &elf[0..4] != b"\x7fELF" {
        panic!("INVALID INIT ELF");
    }

    let e_type = u16::from_le_bytes(elf[0x10..0x12].try_into().unwrap());
    let bias = if e_type == ET_DYN { INIT_LOAD_BASE } else { 0 };
    let entry_raw = u64::from_le_bytes(elf[0x18..0x20].try_into().unwrap());
    let entry = entry_raw.wrapping_add(bias);
    let phoff = u64::from_le_bytes(elf[0x20..0x28].try_into().unwrap()) as usize;
    let phentsize = u16::from_le_bytes(elf[0x36..0x38].try_into().unwrap()) as usize;
    let phnum = u16::from_le_bytes(elf[0x38..0x3A].try_into().unwrap()) as usize;
    let mut dyn_info = None;

    if entry_raw == 0 {
        panic!("INIT ENTRY IS NULL");
    }

    for i in 0..phnum {
        let base = phoff.saturating_add(i.saturating_mul(phentsize));
        if base.saturating_add(phentsize) > elf.len() || phentsize < 0x30 {
            panic!("CORRUPT ELF PHDR");
        }
        let ph = &elf[base..base + phentsize];
        let p_type = u32::from_le_bytes(ph[0x00..0x04].try_into().unwrap());

        if p_type == PT_DYNAMIC {
            let d_vaddr = u64::from_le_bytes(ph[0x10..0x18].try_into().unwrap());
            let d_memsz = u64::from_le_bytes(ph[0x28..0x30].try_into().unwrap());
            dyn_info = Some((d_vaddr, d_memsz));
            continue;
        }
        if p_type != PT_LOAD {
            continue;
        }

        let p_flags = u32::from_le_bytes(ph[0x04..0x08].try_into().unwrap());
        let p_offset = u64::from_le_bytes(ph[0x08..0x10].try_into().unwrap()) as usize;
        let p_vaddr_u64 = u64::from_le_bytes(ph[0x10..0x18].try_into().unwrap()).wrapping_add(bias);
        let p_filesz = u64::from_le_bytes(ph[0x20..0x28].try_into().unwrap()) as usize;
        let p_memsz = u64::from_le_bytes(ph[0x28..0x30].try_into().unwrap()) as usize;

        if p_memsz == 0 || p_vaddr_u64 == 0 {
            continue;
        }

        let mut flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE;
        if (p_flags & PF_X) == 0 {
            flags |= PageTableFlags::NO_EXECUTE;
        }
        map_range(mapper, alloc, p_vaddr_u64, p_memsz, flags);

        let dst = p_vaddr_u64 as *mut u8;
        if p_filesz > 0 {
            let end = p_offset.checked_add(p_filesz).unwrap_or(usize::MAX);
            if end > elf.len() {
                panic!("CORRUPT ELF SEGMENT");
            }
            copy_nonoverlapping(elf[p_offset..end].as_ptr(), dst, p_filesz);
        }
        if p_memsz > p_filesz {
            write_bytes(dst.add(p_filesz), 0, p_memsz - p_filesz);
        }
    }

    if bias != 0 {
        if let Some((d_vaddr, d_size)) = dyn_info {
            let mut rela_addr = 0u64;
            let mut rela_size = 0u64;
            let dyn_ptr = d_vaddr.wrapping_add(bias) as *const u64;
            for k in 0..(d_size / 16) as usize {
                let tag = core::ptr::read_unaligned(dyn_ptr.add(k * 2));
                let val = core::ptr::read_unaligned(dyn_ptr.add(k * 2 + 1));
                match tag {
                    DT_NULL => break,
                    DT_RELA => rela_addr = val,
                    DT_RELASZ => rela_size = val,
                    _ => {}
                }
            }
            if rela_addr != 0 {
                let rp = rela_addr.wrapping_add(bias) as *const u64;
                for k in 0..(rela_size / 24) as usize {
                    let r_off = core::ptr::read_unaligned(rp.add(k * 3));
                    let r_info = core::ptr::read_unaligned(rp.add(k * 3 + 1));
                    let r_add = core::ptr::read_unaligned(rp.add(k * 3 + 2));
                    if (r_info & 0xffff_ffff) == R_X86_64_RELATIVE {
                        core::ptr::write_unaligned(r_off.wrapping_add(bias) as *mut u64, bias.wrapping_add(r_add));
                    }
                }
            }
        }
    }

    enable_sse();
    boot_log(y, "[  OK  ] Loaded ELF segments and applied relocations", (100, 235, 130));
    boot_log(y, "[    0.000040] Run /sbin/init as init process", (230, 235, 245));

    asm!(
        "cli",
        "cld",
        "jmp {entry}",
        entry = in(reg) entry,
        in("rdi") fb_info.addr,
        in("rsi") fb_info.width,
        in("rdx") fb_info.height,
        in("rcx") fb_info.stride,
        in("r8") fb_info.bpp,
        in("r9") fb_info.is_bgr,
        options(noreturn)
    );
}

fn kernel_main(boot_info: &'static mut BootInfo) -> ! {
    serial_init();
    let mut y = 20usize;

    let phys_offset_val = match boot_info.physical_memory_offset.into_option() {
        Some(o) => {
            PHYS_MEM_OFFSET.store(o, Ordering::SeqCst);
            o
        }
        None => panic!("MISSING PHYSICAL MEMORY OFFSET"),
    };

    let mut fb_info = FbPassInfo {
        addr: 0, width: 0, height: 0, stride: 0, bpp: 0, is_bgr: 0,
    };

    if let Some(fb) = boot_info.framebuffer.as_mut() {
        let info = fb.info();
        fb_info = FbPassInfo {
            addr: fb.buffer().as_ptr() as u64,
            width: info.width as u64,
            height: info.height as u64,
            stride: info.stride as u64,
            bpp: info.bytes_per_pixel as u64,
            is_bgr: match info.pixel_format { PixelFormat::Bgr => 1, _ => 0 },
        };
        FRAMEBUFFER_PTR.store(fb as *mut FrameBuffer, Ordering::SeqCst);
        Screen::new(fb).clear((12, 14, 18));
    }

    boot_log(&mut y, "[    0.000000] skernel 0.1.0 (x86_64) booting...", (210, 220, 235));
    boot_log(&mut y, "[  OK  ] Initialized COM1 UART and linear framebuffer", (100, 235, 130));
    boot_log(&mut y, "[    0.000018] Mapping physical memory offset & page tables", (185, 205, 240));

    let init_bytes = match (boot_info.ramdisk_addr.into_option(), boot_info.ramdisk_len as usize) {
        (Some(addr), len) if len > 0 => unsafe { core::slice::from_raw_parts(addr as *const u8, len) },
        _ => panic!("CANNOT FIND INIT FILE"),
    };
    if init_bytes.len() < 4 || &init_bytes[0..4] != b"\x7fELF" {
        panic!("CANNOT FIND INIT FILE");
    }

    boot_log(&mut y, "[  OK  ] Found ramdisk init ELF image", (100, 235, 130));

    let phys_offset = VirtAddr::new(phys_offset_val);
    let l4 = unsafe { active_level_4_table(phys_offset) };
    let mut mapper = unsafe { OffsetPageTable::new(l4, phys_offset) };
    let mut alloc = BumpFrameAllocator::new(&boot_info.memory_regions);

    unsafe {
        load_elf_and_jump(init_bytes, &mut mapper, &mut alloc, fb_info, &mut y);
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    serial_print("[PANIC] ");
    if let Some(m) = info.message().as_str() {
        serial_print(m);
    }
    serial_print("\n");

    let fb_ptr = FRAMEBUFFER_PTR.load(Ordering::SeqCst);
    if !fb_ptr.is_null() {
        let mut screen = Screen::new(unsafe { &mut *fb_ptr });
        screen.clear((190, 25, 25));
        screen.draw_str(28, 28, "=== KERNEL PANIC ===", (255, 255, 255));
        screen.draw_str(28, 52, info.message().as_str().unwrap_or("FATAL KERNEL ERROR"), (255, 235, 235));
        screen.draw_str(28, 84, "SYSTEM HALTED.", (255, 210, 210));
    }

    #[cfg(feature = "panic_audio")]
    {
        let off = PHYS_MEM_OFFSET.load(Ordering::SeqCst);
        if off != 0 {
            audio::play_panic_mp3_loop(off);
        }
    }

    loop {
        unsafe { asm!("cli", "hlt", options(nomem, nostack)); }
    }
}