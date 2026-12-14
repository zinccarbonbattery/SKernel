
// UNUSED YET, AS IT IS NOT WORKING

use core::ptr::{addr_of, addr_of_mut};
use nanomp3_core::{Decoder, MAX_SAMPLES_PER_FRAME};
use x86_64::instructions::port::Port;

static PANIC_MP3: &[u8] = include_bytes!("../../assets/panic.mp3");

const AC97_VENDOR_ID: u16 = 0x8086;
const AC97_DEVICE_ID: u16 = 0x2415;

const NABM_PO_BDBAR: u16 = 0x10;
const NABM_PO_CIV: u16 = 0x14;
const NABM_PO_LVI: u16 = 0x15;
const NABM_PO_SR: u16 = 0x16;
const NABM_PO_CR: u16 = 0x1B;

const NAM_RESET: u16 = 0x00;
const NAM_MASTER_VOL: u16 = 0x02;
const NAM_PCM_OUT_VOL: u16 = 0x18;
const NAM_EXT_AUDIO_ID: u16 = 0x28;
const NAM_EXT_AUDIO_CTRL: u16 = 0x2A;
const NAM_PCM_FRONT_DAC_RATE: u16 = 0x2C;

const BDL_ENTRIES: usize = 32;
const SAMPLES_PER_BUF: usize = MAX_SAMPLES_PER_FRAME;

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct BdlEntry {
    buf_phys_addr: u32,
    samples_count: u16,
    flags: u16,
}

#[repr(align(16))]
struct PcmPool {
    bdl: [BdlEntry; BDL_ENTRIES],
    buffers: [[i16; SAMPLES_PER_BUF]; BDL_ENTRIES],
}

static mut PCM_POOL: PcmPool = PcmPool {
    bdl: [BdlEntry {
        buf_phys_addr: 0,
        samples_count: 0,
        flags: 0,
    }; BDL_ENTRIES],
    buffers: [[0i16; SAMPLES_PER_BUF]; BDL_ENTRIES],
};

static mut DECODER_PCM_BUF: [i16; MAX_SAMPLES_PER_FRAME] = [0i16; MAX_SAMPLES_PER_FRAME];
static mut DECODER_STATE: Option<Decoder> = None;

fn aud_log(s: &str) {
    unsafe {
        let mut status_port = Port::<u8>::new(0x3F8 + 5);
        for &b in s.as_bytes() {
            if b == b'\n' {
                for _ in 0..10_000 {
                    if (status_port.read() & 0x20) != 0 {
                        break;
                    }
                }
                Port::<u8>::new(0x3F8).write(b'\r');
            }
            for _ in 0..10_000 {
                if (status_port.read() & 0x20) != 0 {
                    break;
                }
            }
            Port::<u8>::new(0x3F8).write(b);
        }
    }
}

pub struct Ac97Audio {
    nam_base: u16,
    nabm_base: u16,
    phys_offset: u64,
    next_slot: usize,
    configured_rate: u32,
}

impl Ac97Audio {
    fn virt_to_phys(&self, virt: u64) -> u32 {
        if self.phys_offset != 0 && virt >= self.phys_offset {
            (virt - self.phys_offset) as u32
        } else {
            virt as u32
        }
    }

    pub unsafe fn probe(phys_offset: u64) -> Option<Self> {
        for bus in 0u16..=255 {
            for device in 0u16..32 {
                for function in 0u16..8 {
                    let id = pci_read_u32(bus as u8, device as u8, function as u8, 0x00);
                    let vendor = (id & 0xFFFF) as u16;
                    let dev = ((id >> 16) & 0xFFFF) as u16;

                    if vendor == AC97_VENDOR_ID && dev == AC97_DEVICE_ID {
                        let cmd_reg = pci_read_u32(bus as u8, device as u8, function as u8, 0x04);
                        pci_write_u32(
                            bus as u8,
                            device as u8,
                            function as u8,
                            0x04,
                            cmd_reg | 0x05,
                        );

                        let bar0 = pci_read_u32(bus as u8, device as u8, function as u8, 0x10);
                        let bar1 = pci_read_u32(bus as u8, device as u8, function as u8, 0x14);

                        let nam_base = (bar0 & !0x3) as u16;
                        let nabm_base = (bar1 & !0x3) as u16;

                        if nam_base != 0 && nabm_base != 0 {
                            return Some(Self {
                                nam_base,
                                nabm_base,
                                phys_offset,
                                next_slot: 0,
                                configured_rate: 48_000,
                            });
                        }
                    }
                }
            }
        }
        None
    }

    pub unsafe fn init(&mut self) {
        Port::<u16>::new(self.nam_base + NAM_RESET).write(0x0001);
        Port::<u16>::new(self.nam_base + NAM_MASTER_VOL).write(0x0000);
        Port::<u16>::new(self.nam_base + NAM_PCM_OUT_VOL).write(0x0000);

        let ext_id = Port::<u16>::new(self.nam_base + NAM_EXT_AUDIO_ID).read();
        if (ext_id & 0x0001) != 0 {
            let ctrl = Port::<u16>::new(self.nam_base + NAM_EXT_AUDIO_CTRL).read();
            Port::<u16>::new(self.nam_base + NAM_EXT_AUDIO_CTRL).write(ctrl | 0x0001);
        }

        Port::<u8>::new(self.nabm_base + NABM_PO_CR).write(0x02);

        for i in 0..BDL_ENTRIES {
            let buf_virt = addr_of!((*addr_of!(PCM_POOL)).buffers[i]) as u64;
            let buf_phys = self.virt_to_phys(buf_virt);

            let entry_ptr = addr_of_mut!((*addr_of_mut!(PCM_POOL)).bdl[i]);
            (*entry_ptr).buf_phys_addr = buf_phys;
            (*entry_ptr).samples_count = SAMPLES_PER_BUF as u16;
            (*entry_ptr).flags = 0;
        }

        let bdl_virt = addr_of!((*addr_of!(PCM_POOL)).bdl) as u64;
        let bdl_phys = self.virt_to_phys(bdl_virt);

        Port::<u32>::new(self.nabm_base + NABM_PO_BDBAR).write(bdl_phys);
        Port::<u8>::new(self.nabm_base + NABM_PO_LVI).write(0);
    }

    pub unsafe fn set_sample_rate(&mut self, rate: u32) {
        if rate == 0 || rate == self.configured_rate {
            return;
        }
        let ext_id = Port::<u16>::new(self.nam_base + NAM_EXT_AUDIO_ID).read();
        if (ext_id & 0x0001) != 0 {
            Port::<u16>::new(self.nam_base + NAM_PCM_FRONT_DAC_RATE).write(rate as u16);
        }
        self.configured_rate = rate;
    }

    pub unsafe fn push_samples(&mut self, samples: &[i16]) {
        if samples.is_empty() {
            return;
        }

        let slot = self.next_slot % BDL_ENTRIES;
        let copy_len = samples.len().min(SAMPLES_PER_BUF);

        let buf_ptr = addr_of_mut!((*addr_of_mut!(PCM_POOL)).buffers[slot]);
        let buf_slice: &mut [i16; SAMPLES_PER_BUF] = &mut *buf_ptr;

        buf_slice[..copy_len].copy_from_slice(&samples[..copy_len]);
        for s in &mut buf_slice[copy_len..] {
            *s = 0;
        }

        let entry_ptr = addr_of_mut!((*addr_of_mut!(PCM_POOL)).bdl[slot]);
        (*entry_ptr).samples_count = copy_len as u16;
        (*entry_ptr).flags = 0;

        Port::<u8>::new(self.nabm_base + NABM_PO_LVI).write(slot as u8);

        let cr = Port::<u8>::new(self.nabm_base + NABM_PO_CR).read();
        if (cr & 0x01) == 0 {
            Port::<u8>::new(self.nabm_base + NABM_PO_CR).write(cr | 0x01);
        }

        self.next_slot = (self.next_slot + 1) % BDL_ENTRIES;

        for _ in 0..200_000 {
            let civ = Port::<u8>::new(self.nabm_base + NABM_PO_CIV).read() as usize;
            let next_after_write = (slot + 1) % BDL_ENTRIES;
            if civ != next_after_write {
                break;
            }
            let sr = Port::<u16>::new(self.nabm_base + NABM_PO_SR).read();
            if sr != 0 {
                Port::<u16>::new(self.nabm_base + NABM_PO_SR).write(sr);
            }
            core::hint::spin_loop();
        }
    }
}

pub fn play_panic_mp3_loop(phys_offset: u64) -> ! {
    aud_log("[AUD] enter play_panic_mp3_loop\n");
    unsafe {
        if let Some(mut ac97) = Ac97Audio::probe(phys_offset) {
            aud_log("[AUD] ac97 found\n");
            ac97.init();
            aud_log("[AUD] ac97 init ok\n");

            let pcm_buf: &mut [i16; MAX_SAMPLES_PER_FRAME] = &mut *addr_of_mut!(DECODER_PCM_BUF);

            // Krótki sygnał testowy 440 Hz, aby potwierdzić działanie toru audio w QEMU
            ac97.set_sample_rate(48_000);
            for i in 0..512 {
                let val: i16 = if (i / 54) % 2 == 0 { 6_000 } else { -6_000 };
                pcm_buf[i] = val;
            }
            ac97.push_samples(&pcm_buf[..512]);
            aud_log("[AUD] test tone queued\n");

            if PANIC_MP3.is_empty() {
                aud_log("[AUD] PANIC_MP3 empty\n");
                loop {
                    core::arch::asm!("cli", "hlt", options(nomem, nostack));
                }
            }

            *addr_of_mut!(DECODER_STATE) = Some(Decoder::new());
            let decoder = (*addr_of_mut!(DECODER_STATE)).as_mut().unwrap();
            let mut offset: usize = 0;
            let mut logged_ok = false;

            loop {
                if offset >= PANIC_MP3.len() {
                    offset = 0;
                    *decoder = Decoder::new();
                }

                let (consumed, result) = decoder.decode(&PANIC_MP3[offset..], pcm_buf);
                if consumed == 0 || consumed > PANIC_MP3.len() - offset {
                    offset = 0;
                    *decoder = Decoder::new();
                    continue;
                }

                offset += consumed;

                if let Ok(frame) = result {
                    ac97.set_sample_rate(frame.sample_rate);
                    let total_samples = frame.samples_produced;
                    if total_samples > 0 && total_samples <= pcm_buf.len() {
                        ac97.push_samples(&pcm_buf[..total_samples]);
                        if !logged_ok {
                            aud_log("[AUD] playing mp3 frame\n");
                            logged_ok = true;
                        }
                    }
                }
            }
        } else {
            aud_log("[AUD] ac97 not found\n");
        }
    }

    loop {
        unsafe {
            core::arch::asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}

unsafe fn pci_read_u32(bus: u8, dev: u8, func: u8, offset: u8) -> u32 {
    let addr: u32 = 0x8000_0000
        | ((bus as u32) << 16)
        | ((dev as u32) << 11)
        | ((func as u32) << 8)
        | ((offset as u32) & 0xFC);
    Port::<u32>::new(0xCF8).write(addr);
    Port::<u32>::new(0xCFC).read()
}

unsafe fn pci_write_u32(bus: u8, dev: u8, func: u8, offset: u8, val: u32) {
    let addr: u32 = 0x8000_0000
        | ((bus as u32) << 16)
        | ((dev as u32) << 11)
        | ((func as u32) << 8)
        | ((offset as u32) & 0xFC);
    Port::<u32>::new(0xCF8).write(addr);
    Port::<u32>::new(0xCFC).write(val);
}