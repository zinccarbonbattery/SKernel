#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;

#[repr(align(16))]
struct Stack([u8; 8192]);

#[no_mangle]
static mut INIT_STACK: Stack = Stack([0; 8192]);
#[no_mangle]
static mut FB_ADDR: u64 = 0;
#[no_mangle]
static mut FB_WIDTH: u64 = 0;
#[no_mangle]
static mut FB_HEIGHT: u64 = 0;
#[no_mangle]
static mut FB_STRIDE: u64 = 0;
#[no_mangle]
static mut FB_BPP: u64 = 0;
#[no_mangle]
static mut FB_IS_BGR: u64 = 0;

const MARGIN_X: usize = 20;
const LINE_H: usize = 10;
const HIST_CAP: usize = 8;
const LINE_CAP: usize = 128;

static mut CX: usize = MARGIN_X;
static mut CY: usize = 104;
static mut TOP_LIMIT: usize = 100;
static mut SHIFT_DOWN: bool = false;
static mut E0_PREFIX: bool = false;
static mut ESC_STATE: u8 = 0;

static mut HISTORY: [[u8; LINE_CAP]; HIST_CAP] = [[0; LINE_CAP]; HIST_CAP];
static mut HIST_LENS: [usize; HIST_CAP] = [0; HIST_CAP];
static mut HIST_COUNT: usize = 0;
static mut HIST_HEAD: usize = 0;

global_asm!(
    ".global _start",
    ".section .text._start",
    "_start:",
    "    cli",
    "    cld",
    "    mov [rip + FB_ADDR], rdi",
    "    mov [rip + FB_WIDTH], rsi",
    "    mov [rip + FB_HEIGHT], rdx",
    "    mov [rip + FB_STRIDE], rcx",
    "    mov [rip + FB_BPP], r8",
    "    mov [rip + FB_IS_BGR], r9",
    "    lea rsp, [rip + INIT_STACK + 8192]",
    "    and rsp, -16",
    "    xor ebp, ebp",
    "    call shell_main",
    "2:",
    "    cli",
    "    hlt",
    "    jmp 2b"
);

#[inline(always)]
unsafe fn outb(port: u16, val: u8) {
    asm!("out dx, al", in("dx") port, in("al") val, options(nomem, nostack, preserves_flags));
}

#[inline(always)]
unsafe fn inb(port: u16) -> u8 {
    let ret: u8;
    asm!("in al, dx", out("al") ret, in("dx") port, options(nomem, nostack, preserves_flags));
    ret
}

#[inline(always)]
unsafe fn outl(port: u16, val: u32) {
    asm!("out dx, eax", in("dx") port, in("eax") val, options(nomem, nostack, preserves_flags));
}

#[inline(always)]
unsafe fn inl(port: u16) -> u32 {
    let ret: u32;
    asm!("in eax, dx", out("eax") ret, in("dx") port, options(nomem, nostack, preserves_flags));
    ret
}

fn com1_write(b: u8) {
    unsafe {
        for _ in 0..10_000 {
            if (inb(0x3FD) & 0x20) != 0 {
                break;
            }
        }
        outb(0x3F8, b);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyEvent {
    Byte(u8),
    Up,
    Down,
    Left,
    Right,
}

fn com1_read_event() -> Option<KeyEvent> {
    unsafe {
        if (inb(0x3FD) & 0x01) == 0 {
            return None;
        }
        let b = inb(0x3F8);
        match ESC_STATE {
            0 => {
                if b == 0x1B {
                    ESC_STATE = 1;
                    None
                } else {
                    Some(KeyEvent::Byte(b))
                }
            }
            1 => {
                ESC_STATE = if b == b'[' { 2 } else { 0 };
                None
            }
            2 => {
                ESC_STATE = 0;
                match b {
                    b'A' => Some(KeyEvent::Up),
                    b'B' => Some(KeyEvent::Down),
                    b'C' => Some(KeyEvent::Right),
                    b'D' => Some(KeyEvent::Left),
                    _ => Some(KeyEvent::Byte(b)),
                }
            }
            _ => {
                ESC_STATE = 0;
                None
            }
        }
    }
}

fn scancode_to_ascii(sc: u8, shift: bool) -> Option<u8> {
    let c = match sc {
        0x1E => if shift { b'A' } else { b'a' },
        0x30 => if shift { b'B' } else { b'b' },
        0x2E => if shift { b'C' } else { b'c' },
        0x20 => if shift { b'D' } else { b'd' },
        0x12 => if shift { b'E' } else { b'e' },
        0x21 => if shift { b'F' } else { b'f' },
        0x22 => if shift { b'G' } else { b'g' },
        0x23 => if shift { b'H' } else { b'h' },
        0x17 => if shift { b'I' } else { b'i' },
        0x24 => if shift { b'J' } else { b'j' },
        0x25 => if shift { b'K' } else { b'k' },
        0x26 => if shift { b'L' } else { b'l' },
        0x32 => if shift { b'M' } else { b'm' },
        0x31 => if shift { b'N' } else { b'n' },
        0x18 => if shift { b'O' } else { b'o' },
        0x19 => if shift { b'P' } else { b'p' },
        0x10 => if shift { b'Q' } else { b'q' },
        0x13 => if shift { b'R' } else { b'r' },
        0x1F => if shift { b'S' } else { b's' },
        0x14 => if shift { b'T' } else { b't' },
        0x16 => if shift { b'U' } else { b'u' },
        0x2F => if shift { b'V' } else { b'v' },
        0x11 => if shift { b'W' } else { b'w' },
        0x2D => if shift { b'X' } else { b'x' },
        0x15 => if shift { b'Y' } else { b'y' },
        0x2C => if shift { b'Z' } else { b'z' },
        0x02 => if shift { b'!' } else { b'1' },
        0x03 => if shift { b'@' } else { b'2' },
        0x04 => if shift { b'#' } else { b'3' },
        0x05 => if shift { b'$' } else { b'4' },
        0x06 => if shift { b'%' } else { b'5' },
        0x07 => if shift { b'^' } else { b'6' },
        0x08 => if shift { b'&' } else { b'7' },
        0x09 => if shift { b'*' } else { b'8' },
        0x0A => if shift { b'(' } else { b'9' },
        0x0B => if shift { b')' } else { b'0' },
        0x0C => if shift { b'_' } else { b'-' },
        0x0D => if shift { b'+' } else { b'=' },
        0x39 => b' ',
        0x1C => b'\n',
        0x0E => 0x08,
        0x33 => if shift { b'<' } else { b',' },
        0x34 => if shift { b'>' } else { b'.' },
        0x35 => if shift { b'?' } else { b'/' },
        0x27 => if shift { b':' } else { b';' },
        0x28 => if shift { b'"' } else { b'\'' },
        0x1A => if shift { b'{' } else { b'[' },
        0x1B => if shift { b'}' } else { b']' },
        _ => return None,
    };
    Some(c)
}

fn ps2_try_event() -> Option<KeyEvent> {
    unsafe {
        let st = inb(0x64);
        if (st & 0x01) == 0 || (st & 0x20) != 0 {
            return None;
        }
        let sc = inb(0x60);
        if sc == 0xE0 {
            E0_PREFIX = true;
            return None;
        }
        if E0_PREFIX {
            E0_PREFIX = false;
            if (sc & 0x80) != 0 {
                return None;
            }
            return match sc {
                0x48 => Some(KeyEvent::Up),
                0x50 => Some(KeyEvent::Down),
                0x4B => Some(KeyEvent::Left),
                0x4D => Some(KeyEvent::Right),
                _ => None,
            };
        }
        if sc == 0x2A || sc == 0x36 {
            SHIFT_DOWN = true;
            return None;
        }
        if sc == 0xAA || sc == 0xB6 {
            SHIFT_DOWN = false;
            return None;
        }
        if (sc & 0x80) != 0 {
            return None;
        }
        scancode_to_ascii(sc, SHIFT_DOWN).map(KeyEvent::Byte)
    }
}

fn next_event() -> Option<KeyEvent> {
    com1_read_event().or_else(ps2_try_event)
}

fn glyph_8x8(ch: u8) -> [u8; 8] {
    match ch.to_ascii_uppercase() {
        b' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'!' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00],
        b'"' => [0x24, 0x24, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'#' => [0x24, 0x24, 0x7E, 0x24, 0x7E, 0x24, 0x24, 0x00],
        b'$' => [0x18, 0x3E, 0x40, 0x3C, 0x02, 0x7C, 0x18, 0x00],
        b'%' => [0x62, 0x64, 0x08, 0x10, 0x26, 0x46, 0x00, 0x00],
        b'&' => [0x38, 0x44, 0x38, 0x4A, 0x44, 0x3A, 0x00, 0x00],
        b'\'' => [0x18, 0x18, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'(' => [0x0C, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0C, 0x00],
        b')' => [0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x18, 0x30, 0x00],
        b'*' => [0x00, 0x66, 0x3C, 0xFF, 0x3C, 0x66, 0x00, 0x00],
        b'+' => [0x00, 0x18, 0x18, 0x7E, 0x18, 0x18, 0x00, 0x00],
        b',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x30],
        b'-' => [0x00, 0x00, 0x00, 0x7E, 0x00, 0x00, 0x00, 0x00],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00],
        b'/' => [0x02, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x40, 0x00],
        b'0' => [0x3C, 0x66, 0x6E, 0x76, 0x66, 0x66, 0x3C, 0x00],
        b'1' => [0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00],
        b'2' => [0x3C, 0x66, 0x06, 0x1C, 0x30, 0x60, 0x7E, 0x00],
        b'3' => [0x7E, 0x0C, 0x18, 0x1C, 0x06, 0x66, 0x3C, 0x00],
        b'4' => [0x0C, 0x1C, 0x3C, 0x6C, 0x7E, 0x0C, 0x0C, 0x00],
        b'5' => [0x7E, 0x60, 0x7C, 0x06, 0x06, 0x66, 0x3C, 0x00],
        b'6' => [0x1C, 0x30, 0x60, 0x7C, 0x66, 0x66, 0x3C, 0x00],
        b'7' => [0x7E, 0x06, 0x0C, 0x18, 0x30, 0x30, 0x30, 0x00],
        b'8' => [0x3C, 0x66, 0x66, 0x3C, 0x66, 0x66, 0x3C, 0x00],
        b'9' => [0x3C, 0x66, 0x66, 0x3E, 0x06, 0x0C, 0x38, 0x00],
        b':' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00],
        b';' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x30, 0x00],
        b'<' => [0x06, 0x0C, 0x18, 0x30, 0x18, 0x0C, 0x06, 0x00],
        b'=' => [0x00, 0x00, 0x7E, 0x00, 0x7E, 0x00, 0x00, 0x00],
        b'>' => [0x60, 0x30, 0x18, 0x0C, 0x18, 0x30, 0x60, 0x00],
        b'?' => [0x3C, 0x66, 0x06, 0x0C, 0x18, 0x00, 0x18, 0x00],
        b'@' => [0x3C, 0x42, 0x5A, 0x5A, 0x5C, 0x40, 0x3C, 0x00],
        b'A' => [0x18, 0x3C, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x00],
        b'B' => [0x7C, 0x66, 0x66, 0x7C, 0x66, 0x66, 0x7C, 0x00],
        b'C' => [0x3C, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3C, 0x00],
        b'D' => [0x78, 0x6C, 0x66, 0x66, 0x66, 0x6C, 0x78, 0x00],
        b'E' => [0x7E, 0x60, 0x60, 0x78, 0x60, 0x60, 0x7E, 0x00],
        b'F' => [0x7E, 0x60, 0x60, 0x78, 0x60, 0x60, 0x60, 0x00],
        b'G' => [0x3C, 0x66, 0x60, 0x6E, 0x66, 0x66, 0x3E, 0x00],
        b'H' => [0x66, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x00],
        b'I' => [0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00],
        b'J' => [0x1E, 0x0C, 0x0C, 0x0C, 0x6C, 0x6C, 0x38, 0x00],
        b'K' => [0x66, 0x6C, 0x78, 0x70, 0x78, 0x6C, 0x66, 0x00],
        b'L' => [0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7E, 0x00],
        b'M' => [0x63, 0x77, 0x7F, 0x6B, 0x63, 0x63, 0x63, 0x00],
        b'N' => [0x66, 0x76, 0x7E, 0x7E, 0x6E, 0x66, 0x66, 0x00],
        b'O' => [0x3C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'P' => [0x7C, 0x66, 0x66, 0x7C, 0x60, 0x60, 0x60, 0x00],
        b'Q' => [0x3C, 0x66, 0x66, 0x66, 0x6A, 0x6C, 0x36, 0x00],
        b'R' => [0x7C, 0x66, 0x66, 0x7C, 0x6C, 0x66, 0x66, 0x00],
        b'S' => [0x3C, 0x66, 0x60, 0x3C, 0x06, 0x66, 0x3C, 0x00],
        b'T' => [0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        b'U' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'V' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00],
        b'W' => [0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00],
        b'X' => [0x66, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x66, 0x00],
        b'Y' => [0x66, 0x66, 0x66, 0x3C, 0x18, 0x18, 0x18, 0x00],
        b'Z' => [0x7E, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x7E, 0x00],
        b'[' => [0x3C, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3C, 0x00],
        b']' => [0x3C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x3C, 0x00],
        b'_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF],
        _ => [0x7E, 0x42, 0x42, 0x42, 0x42, 0x42, 0x7E, 0x00],
    }
}

unsafe fn fb_pixel(x: usize, y: usize, rgb: (u8, u8, u8)) {
    let w = FB_WIDTH as usize;
    let h = FB_HEIGHT as usize;
    let s = FB_STRIDE as usize;
    let bpp = FB_BPP as usize;
    if FB_ADDR == 0 || x >= w || y >= h || bpp < 3 {
        return;
    }
    let ptr = (FB_ADDR as *mut u8).add(y.saturating_mul(s).saturating_add(x).saturating_mul(bpp));
    if FB_IS_BGR != 0 {
        *ptr = rgb.2; *ptr.add(1) = rgb.1; *ptr.add(2) = rgb.0;
    } else {
        *ptr = rgb.0; *ptr.add(1) = rgb.1; *ptr.add(2) = rgb.2;
    }
}

unsafe fn fb_rect(x0: usize, y0: usize, rw: usize, rh: usize, rgb: (u8, u8, u8)) {
    let w = FB_WIDTH as usize;
    let h = FB_HEIGHT as usize;
    if FB_ADDR == 0 || w == 0 || h == 0 {
        return;
    }
    let x1 = x0.saturating_add(rw).min(w);
    let y1 = y0.saturating_add(rh).min(h);
    for y in y0..y1 {
        for x in x0..x1 {
            fb_pixel(x, y, rgb);
        }
    }
}

unsafe fn fb_scroll_up(lines: usize) {
    let w = FB_WIDTH as usize;
    let h = FB_HEIGHT as usize;
    let s = FB_STRIDE as usize;
    let bpp = FB_BPP as usize;
    let top = TOP_LIMIT.min(h);
    let px_shift = lines.saturating_mul(LINE_H);
    if FB_ADDR == 0 || w == 0 || h <= top + px_shift || bpp < 3 {
        return;
    }
    let row_bytes = w.saturating_mul(bpp);
    let pitch_bytes = s.saturating_mul(bpp);
    let base = FB_ADDR as *mut u8;

    for y in top..(h - px_shift) {
        let dst = base.add(y * pitch_bytes);
        let src = base.add((y + px_shift) * pitch_bytes);
        core::ptr::copy_nonoverlapping(src, dst, row_bytes);
    }
    fb_rect(0, h - px_shift, w, px_shift, (12, 14, 18));
    CY = CY.saturating_sub(px_shift).max(top);
}

unsafe fn fb_clear(from_y: usize) {
    let w = FB_WIDTH as usize;
    let h = FB_HEIGHT as usize;
    if FB_ADDR == 0 || w == 0 || h == 0 {
        return;
    }
    let y0 = from_y.min(h);
    fb_rect(0, y0, w, h - y0, (12, 14, 18));
    CX = MARGIN_X;
    CY = y0.max(MARGIN_X);
}

unsafe fn fb_draw_cursor(on: bool) {
    let col = if on { (110, 220, 255) } else { (12, 14, 18) };
    fb_rect(CX, CY + 8, 8, 2, col);
}

unsafe fn fb_char(ch: u8) {
    let w = FB_WIDTH as usize;
    let h = FB_HEIGHT as usize;
    if FB_ADDR == 0 || w == 0 || h == 0 || ch == b'\r' {
        return;
    }
    fb_draw_cursor(false);

    if ch == b'\n' {
        CX = MARGIN_X;
        CY += LINE_H;
        if CY + LINE_H >= h {
            fb_scroll_up(2);
        }
        fb_draw_cursor(true);
        return;
    }
    if ch == 0x08 {
        if CX >= MARGIN_X + 8 {
            CX -= 8;
            fb_rect(CX, CY, 8, LINE_H, (12, 14, 18));
        }
        fb_draw_cursor(true);
        return;
    }
    if CX + 8 >= w.saturating_sub(MARGIN_X) {
        CX = MARGIN_X;
        CY += LINE_H;
        if CY + LINE_H >= h {
            fb_scroll_up(2);
        }
    }
    let g = glyph_8x8(ch);
    for r in 0..8 {
        for c in 0..8 {
            if (g[r] & (1 << (7 - c))) != 0 {
                fb_pixel(CX + c, CY + r, (225, 235, 245));
            }
        }
    }
    CX += 8;
    fb_draw_cursor(true);
}

fn puts(s: &str) {
    for &b in s.as_bytes() {
        if b == b'\n' {
            com1_write(b'\r');
        }
        com1_write(b);
        unsafe { fb_char(b); }
    }
}

fn put_u64(mut n: u64) {
    let mut buf = [0u8; 20];
    let mut i = 0;
    if n == 0 {
        puts("0");
        return;
    }
    while n > 0 {
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        i += 1;
    }
    while i > 0 {
        i -= 1;
        let b = buf[i];
        com1_write(b);
        unsafe { fb_char(b); }
    }
}

fn put_hex_byte(b: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let hi = HEX[(b >> 4) as usize];
    let lo = HEX[(b & 0xF) as usize];
    com1_write(hi);
    com1_write(lo);
    unsafe {
        fb_char(hi);
        fb_char(lo);
    }
}

fn put_hex64(val: u64) {
    puts("0x");
    for i in (0..8).rev() {
        put_hex_byte(((val >> (i * 8)) & 0xFF) as u8);
    }
}

fn trim_ws(mut s: &[u8]) -> &[u8] {
    while let Some(&b) = s.first() {
        if b == b' ' || b == b'\t' || b == b'\r' || b == b'\n' { s = &s[1..]; } else { break; }
    }
    while let Some(&b) = s.last() {
        if b == b' ' || b == b'\t' || b == b'\r' || b == b'\n' { s = &s[..s.len() - 1]; } else { break; }
    }
    s
}

fn parse_hex_u64(s: &[u8]) -> Option<u64> {
    let s = trim_ws(s);
    let s = if s.len() >= 2 && s[0] == b'0' && (s[1] == b'x' || s[1] == b'X') {
        &s[2..]
    } else {
        s
    };
    if s.is_empty() {
        return None;
    }
    let mut val = 0u64;
    for &b in s {
        let d = match b {
            b'0'..=b'9' => (b - b'0') as u64,
            b'a'..=b'f' => (b - b'a' + 10) as u64,
            b'A'..=b'F' => (b - b'A' + 10) as u64,
            _ => return None,
        };
        val = val.checked_mul(16)?.checked_add(d)?;
    }
    Some(val)
}

fn parse_dec_usize(s: &[u8]) -> Option<usize> {
    let s = trim_ws(s);
    if s.is_empty() {
        return None;
    }
    let mut val = 0usize;
    for &b in s {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add((b - b'0') as usize)?;
    }
    Some(val)
}

fn next_token<'a>(s: &'a [u8]) -> (&'a [u8], &'a [u8]) {
    let s = trim_ws(s);
    let mut i = 0;
    while i < s.len() && s[i] != b' ' && s[i] != b'\t' {
        i += 1;
    }
    (&s[..i], &s[i..])
}

fn history_push(line: &[u8]) {
    let trimmed = trim_ws(line);
    if trimmed.is_empty() {
        return;
    }
    let n = trimmed.len().min(LINE_CAP);
    unsafe {
        let slot = HIST_HEAD;
        HISTORY[slot][..n].copy_from_slice(&trimmed[..n]);
        HIST_LENS[slot] = n;
        HIST_HEAD = (HIST_HEAD + 1) % HIST_CAP;
        if HIST_COUNT < HIST_CAP {
            HIST_COUNT += 1;
        }
    }
}

fn history_get(back_idx: usize) -> Option<&'static [u8]> {
    unsafe {
        if back_idx == 0 || back_idx > HIST_COUNT {
            return None;
        }
        let slot = (HIST_HEAD + HIST_CAP - back_idx) % HIST_CAP;
        let len = HIST_LENS[slot];
        Some(&HISTORY[slot][..len])
    }
}

fn set_line_ui(buf: &mut [u8], len: &mut usize, new_line: &[u8]) {
    while *len > 0 {
        *len -= 1;
        puts("\x08 \x08");
    }
    let n = new_line.len().min(buf.len());
    buf[..n].copy_from_slice(&new_line[..n]);
    *len = n;
    for &b in &buf[..n] {
        com1_write(b);
        unsafe { fb_char(b); }
    }
}

fn cmd_lspci() {
    let mut found = 0u64;
    for bus in 0u16..=255 {
        for dev in 0u16..32 {
            for func in 0u16..8 {
                let addr: u32 = 0x8000_0000
                    | ((bus as u32) << 16)
                    | ((dev as u32) << 11)
                    | ((func as u32) << 8);
                unsafe {
                    outl(0xCF8, addr);
                    let id = inl(0xCFC);
                    if id != 0xFFFF_FFFF && (id & 0xFFFF) != 0xFFFF {
                        let vendor = (id & 0xFFFF) as u16;
                        let device = ((id >> 16) & 0xFFFF) as u16;
                        put_hex_byte(bus as u8);
                        puts(":");
                        put_hex_byte(dev as u8);
                        puts(".");
                        put_u64(func as u64);
                        puts(" ");
                        put_hex_byte((vendor >> 8) as u8);
                        put_hex_byte((vendor & 0xFF) as u8);
                        puts(":");
                        put_hex_byte((device >> 8) as u8);
                        put_hex_byte((device & 0xFF) as u8);
                        puts("\n");
                        found += 1;
                        if found >= 16 {
                            return;
                        }
                    }
                }
            }
        }
    }
}

fn cmd_colors() {
    let palette: [(u8, u8, u8); 8] = [
        (220, 40, 40),
        (40, 220, 70),
        (50, 120, 240),
        (235, 215, 50),
        (210, 60, 220),
        (50, 220, 220),
        (240, 240, 240),
        (90, 95, 110),
    ];
    unsafe {
        let w = (FB_WIDTH as usize).saturating_sub(MARGIN_X * 2);
        let y = CY + 4;
        if w >= 8 {
            let sw = w / palette.len();
            for (i, &rgb) in palette.iter().enumerate() {
                fb_rect(MARGIN_X + i * sw, y, sw, 18, rgb);
            }
            CY = y + 24;
            CX = MARGIN_X;
            fb_draw_cursor(true);
        }
    }
    puts("RGB test bar drawn\n");
}

fn cmd_bars() {
    unsafe {
        let w = ((FB_WIDTH as usize).saturating_sub(MARGIN_X * 2)).min(320);
        let y0 = CY + 4;
        if w > 20 {
            let pcts = [25usize, 60usize, 100usize];
            let cols = [(90, 180, 250), (235, 190, 60), (90, 230, 120)];
            for (idx, &p) in pcts.iter().enumerate() {
                let y = y0 + idx * 16;
                fb_rect(MARGIN_X, y, w, 10, (40, 45, 58));
                fb_rect(MARGIN_X, y, (w * p) / 100, 10, cols[idx]);
            }
            CY = y0 + 54;
            CX = MARGIN_X;
            fb_draw_cursor(true);
        }
    }
    puts("Progress bars drawn\n");
}

fn cmd_snake() {
    puts("Snake: WASD/Arrows move, Q quit\n");
    unsafe {
        let w = FB_WIDTH as usize;
        let h = FB_HEIGHT as usize;
        if FB_ADDR == 0 || w < 200 || h < 200 {
            puts("Framebuffer too small\n");
            return;
        }
        let arena_x = MARGIN_X;
        let arena_y = (CY + 6).min(h.saturating_sub(120));
        let cell = 12usize;
        let cols = ((w.saturating_sub(arena_x * 2)) / cell).clamp(8, 36);
        let rows = ((h.saturating_sub(arena_y + 12)) / cell).clamp(8, 22);
        let aw = cols * cell;
        let ah = rows * cell;

        fb_rect(arena_x, arena_y, aw, ah, (18, 22, 30));

        let mut sx = (cols / 2) as isize;
        let mut sy = (rows / 2) as isize;
        let mut dx = 1isize;
        let mut dy = 0isize;
        let mut fx = ((cols * 3) / 4) as isize;
        let mut fy = (rows / 2) as isize;
        let mut score = 0u64;
        let mut rng = 0x1234_5678_9ABC_DEF0u64;

        loop {
            for _ in 0..80_000 {
                if let Some(ev) = next_event() {
                    match ev {
                        KeyEvent::Up | KeyEvent::Byte(b'w') | KeyEvent::Byte(b'W') => {
                            if dy != 1 { dx = 0; dy = -1; }
                        }
                        KeyEvent::Down | KeyEvent::Byte(b's') | KeyEvent::Byte(b'S') => {
                            if dy != -1 { dx = 0; dy = 1; }
                        }
                        KeyEvent::Left | KeyEvent::Byte(b'a') | KeyEvent::Byte(b'A') => {
                            if dx != 1 { dx = -1; dy = 0; }
                        }
                        KeyEvent::Right | KeyEvent::Byte(b'd') | KeyEvent::Byte(b'D') => {
                            if dx != -1 { dx = 1; dy = 0; }
                        }
                        KeyEvent::Byte(b'q') | KeyEvent::Byte(b'Q') => {
                            fb_rect(arena_x, arena_y, aw, ah, (12, 14, 18));
                            CX = MARGIN_X;
                            CY = arena_y;
                            fb_draw_cursor(true);
                            puts("Snake exited (score=");
                            put_u64(score);
                            puts(")\n");
                            return;
                        }
                        _ => {}
                    }
                }
                core::hint::spin_loop();
            }

            fb_rect(arena_x + (sx as usize) * cell + 1, arena_y + (sy as usize) * cell + 1, cell - 2, cell - 2, (18, 22, 30));
            sx += dx;
            sy += dy;
            if sx < 0 { sx = (cols - 1) as isize; }
            if sx >= cols as isize { sx = 0; }
            if sy < 0 { sy = (rows - 1) as isize; }
            if sy >= rows as isize { sy = 0; }

            if sx == fx && sy == fy {
                score += 1;
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                fx = ((rng >> 16) % (cols as u64)) as isize;
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                fy = ((rng >> 16) % (rows as u64)) as isize;
            }

            fb_rect(arena_x + (fx as usize) * cell + 2, arena_y + (fy as usize) * cell + 2, cell - 4, cell - 4, (240, 80, 90));
            fb_rect(arena_x + (sx as usize) * cell + 1, arena_y + (sy as usize) * cell + 1, cell - 2, cell - 2, (90, 235, 130));
        }
    }
}

fn run_cmd(line: &[u8]) {
    let (cmd, rest) = next_token(line);
    if cmd.is_empty() {
        return;
    }

    if cmd == b"help" {
        puts("Shell: help, clear, echo <msg>, info, fb\n");
        puts("HW:    lspci, peek <addr>, poke <addr> <hex>, inb <port>, outb <port> <hex>\n");
        puts("GFX:   colors, bars, rect <x> <y> <w> <h> <rgb>, snake, panic, reboot\n");
    } else if cmd == b"clear" {
        com1_write(0x1B);
        puts("[2J[H");
        unsafe {
            TOP_LIMIT = MARGIN_X;
            fb_clear(MARGIN_X);
        }
    } else if cmd == b"echo" {
        let msg = trim_ws(rest);
        if let Ok(txt) = core::str::from_utf8(msg) {
            puts(txt);
            puts("\n");
        }
    } else if cmd == b"info" {
        puts("pid=1 name=/sbin/init arch=x86_64 io=com1+ps2 hist=8\n");
    } else if cmd == b"fb" {
        unsafe {
            puts("fb="); put_hex64(FB_ADDR);
            puts(" "); put_u64(FB_WIDTH); puts("x"); put_u64(FB_HEIGHT);
            puts(" bpp="); put_u64(FB_BPP); puts("\n");
        }
    } else if cmd == b"lspci" {
        cmd_lspci();
    } else if cmd == b"peek" {
        let (a_tok, _) = next_token(rest);
        match parse_hex_u64(a_tok) {
            Some(addr) => unsafe {
                let val = core::ptr::read_volatile(addr as *const u8);
                put_hex64(addr); puts(" -> "); put_hex_byte(val); puts("\n");
            },
            None => puts("Usage: peek <hex_addr>\n"),
        }
    } else if cmd == b"poke" {
        let (a_tok, r2) = next_token(rest);
        let (v_tok, _) = next_token(r2);
        match (parse_hex_u64(a_tok), parse_hex_u64(v_tok)) {
            (Some(addr), Some(val)) => unsafe {
                core::ptr::write_volatile(addr as *mut u8, val as u8);
                puts("OK\n");
            },
            _ => puts("Usage: poke <hex_addr> <hex_byte>\n"),
        }
    } else if cmd == b"inb" {
        let (p_tok, _) = next_token(rest);
        match parse_hex_u64(p_tok) {
            Some(port) => unsafe {
                let val = inb(port as u16);
                puts("port "); put_hex_byte(((port >> 8) & 0xFF) as u8); put_hex_byte((port & 0xFF) as u8);
                puts(" -> "); put_hex_byte(val); puts("\n");
            },
            None => puts("Usage: inb <hex_port>\n"),
        }
    } else if cmd == b"outb" {
        let (p_tok, r2) = next_token(rest);
        let (v_tok, _) = next_token(r2);
        match (parse_hex_u64(p_tok), parse_hex_u64(v_tok)) {
            (Some(port), Some(val)) => unsafe {
                outb(port as u16, val as u8);
                puts("OK\n");
            },
            _ => puts("Usage: outb <hex_port> <hex_byte>\n"),
        }
    } else if cmd == b"colors" {
        cmd_colors();
    } else if cmd == b"bars" {
        cmd_bars();
    } else if cmd == b"rect" {
        let (t1, r1) = next_token(rest);
        let (t2, r2) = next_token(r1);
        let (t3, r3) = next_token(r2);
        let (t4, r4) = next_token(r3);
        let (t5, _) = next_token(r4);
        match (
            parse_dec_usize(t1),
            parse_dec_usize(t2),
            parse_dec_usize(t3),
            parse_dec_usize(t4),
            parse_hex_u64(t5),
        ) {
            (Some(x), Some(y), Some(rw), Some(rh), Some(rgb)) => unsafe {
                let col = (((rgb >> 16) & 0xFF) as u8, ((rgb >> 8) & 0xFF) as u8, (rgb & 0xFF) as u8);
                fb_rect(x, y, rw, rh, col);
                puts("Rect drawn\n");
            },
            _ => puts("Usage: rect <x> <y> <w> <h> <hex_rgb>\n"),
        }
    } else if cmd == b"snake" {
        cmd_snake();
    } else if cmd == b"panic" {
        panic!("manual init test panic");
    } else if cmd == b"reboot" {
        puts("Rebooting system...\n");
        unsafe { outb(0x64, 0xFE); }
        loop { unsafe { asm!("cli", "hlt", options(nomem, nostack)); } }
    } else {
        puts("Unknown command. Type 'help'.\n");
    }
}

#[no_mangle]
pub extern "C" fn shell_main() -> ! {
    puts("[    0.000042] init: console ready (COM1 + PS/2)\n");
    puts("[  OK  ] Started /sbin/init shell\n");
    puts("init# ");

    let mut buf = [0u8; LINE_CAP];
    let mut len = 0usize;
    let mut hist_pos = 0usize;

    loop {
        if let Some(ev) = next_event() {
            match ev {
                KeyEvent::Up => {
                    let next_pos = hist_pos + 1;
                    if let Some(entry) = history_get(next_pos) {
                        hist_pos = next_pos;
                        set_line_ui(&mut buf, &mut len, entry);
                    }
                }
                KeyEvent::Down => {
                    if hist_pos > 1 {
                        hist_pos -= 1;
                        if let Some(entry) = history_get(hist_pos) {
                            set_line_ui(&mut buf, &mut len, entry);
                        }
                    } else if hist_pos == 1 {
                        hist_pos = 0;
                        set_line_ui(&mut buf, &mut len, &[]);
                    }
                }
                KeyEvent::Left | KeyEvent::Right => {}
                KeyEvent::Byte(b) => {
                    if b == b'\n' || b == b'\r' {
                        puts("\n");
                        let line_slice = &buf[..len];
                        history_push(line_slice);
                        run_cmd(line_slice);
                        len = 0;
                        hist_pos = 0;
                        puts("init# ");
                    } else if b == 0x08 || b == 0x7F {
                        if len > 0 {
                            len -= 1;
                            puts("\x08 \x08");
                        }
                    } else if len < buf.len() && (b.is_ascii_graphic() || b == b' ') {
                        buf[len] = b;
                        len += 1;
                        com1_write(b);
                        unsafe { fb_char(b); }
                    }
                }
            }
        } else {
            core::hint::spin_loop();
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    puts("\n[INIT PANIC] ");
    if let Some(m) = info.message().as_str() {
        puts(m);
    }
    puts("\n");
    loop {
        unsafe { asm!("cli", "hlt", options(nomem, nostack)); }
    }
}
