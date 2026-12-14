// init file, loaded by kernel
#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;

#[repr(align(16))]
struct Stack([u8; 32768]);

#[no_mangle]
static mut INIT_STACK: Stack = Stack([0; 32768]);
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

const MAX_W: usize = 800;
const MAX_H: usize = 600;
const TOPBAR_H: usize = 22;
const TITLE_H: usize = 16;
const LINE_H: usize = 10;
const LINE_CAP: usize = 96;
const TERM_LINES: usize = 14;
const PAINT_W: usize = 240;
const PAINT_H: usize = 140;
const CUR_W: isize = 12;
const CUR_H: isize = 14;

static mut BACKBUF: [u32; MAX_W * MAX_H] = [0; MAX_W * MAX_H];
static mut SCENE_DIRTY: bool = true;

static mut SHIFT_DOWN: bool = false;
static mut E0_PREFIX: bool = false;
static mut ESC_STATE: u8 = 0;

static mut MOUSE_X: isize = 320;
static mut MOUSE_Y: isize = 200;
static mut PREV_MOUSE_X: isize = 320;
static mut PREV_MOUSE_Y: isize = 200;
static mut MOUSE_BTN: u8 = 0;
static mut PREV_BTN: u8 = 0;
static mut MOUSE_PKT: [u8; 3] = [0; 3];
static mut MOUSE_PKT_IDX: usize = 0;

static mut DRAG_WIN: Option<usize> = None;
static mut DRAG_OFF_X: isize = 0;
static mut DRAG_OFF_Y: isize = 0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AppKind {
    Terminal = 0,
    SysMon = 1,
    Paint = 2,
    Snake = 3,
}

#[derive(Clone, Copy)]
struct Window {
    app: AppKind,
    x: isize,
    y: isize,
    w: usize,
    h: usize,
    open: bool,
    minimized: bool,
}

static mut WINDOWS: [Window; 4] = [
    Window {
        app: AppKind::Terminal,
        x: 24,
        y: 36,
        w: 440,
        h: 210,
        open: true,
        minimized: false,
    },
    Window {
        app: AppKind::SysMon,
        x: 484,
        y: 36,
        w: 270,
        h: 170,
        open: true,
        minimized: false,
    },
    Window {
        app: AppKind::Paint,
        x: 24,
        y: 266,
        w: 264,
        h: 182,
        open: false,
        minimized: false,
    },
    Window {
        app: AppKind::Snake,
        x: 310,
        y: 266,
        w: 268,
        h: 210,
        open: false,
        minimized: false,
    },
];

static mut Z_ORDER: [usize; 4] = [2, 3, 1, 0];

static mut TERM_BUF: [[u8; LINE_CAP]; TERM_LINES] = [[0; LINE_CAP]; TERM_LINES];
static mut TERM_LENS: [usize; TERM_LINES] = [0; TERM_LINES];
static mut TERM_COUNT: usize = 0;
static mut TERM_INPUT: [u8; LINE_CAP] = [0; LINE_CAP];
static mut TERM_IN_LEN: usize = 0;
static mut TERM_INITED: bool = false;

static mut PAINT_CANVAS: [u8; PAINT_W * PAINT_H] = [0; PAINT_W * PAINT_H];
static mut PAINT_COLOR: u8 = 1;

static mut SNAKE_SX: isize = 8;
static mut SNAKE_SY: isize = 6;
static mut SNAKE_DX: isize = 1;
static mut SNAKE_DY: isize = 0;
static mut SNAKE_FX: isize = 14;
static mut SNAKE_FY: isize = 6;
static mut SNAKE_SCORE: u64 = 0;
static mut SNAKE_RNG: u64 = 0x5A17_39B1_C0DE_1234;
static mut SNAKE_TICK: u32 = 0;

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
    "    lea rsp, [rip + INIT_STACK + 32768]",
    "    and rsp, -16",
    "    xor ebp, ebp",
    "    call comp_main",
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

fn com1_write(b: u8) {
    unsafe {
        for _ in 0..2_000 {
            if (inb(0x3FD) & 0x20) != 0 {
                break;
            }
        }
        outb(0x3F8, b);
    }
}

fn com1_puts(s: &str) {
    for &b in s.as_bytes() {
        if b == b'\n' {
            com1_write(b'\r');
        }
        com1_write(b);
    }
}

unsafe fn ps2_wait_write() {
    for _ in 0..10_000 {
        if (inb(0x64) & 0x02) == 0 {
            return;
        }
    }
}

unsafe fn ps2_wait_read() -> bool {
    for _ in 0..10_000 {
        if (inb(0x64) & 0x01) != 0 {
            return true;
        }
    }
    false
}

unsafe fn mouse_init() {
    for _ in 0..32 {
        if (inb(0x64) & 0x01) != 0 {
            let _ = inb(0x60);
        } else {
            break;
        }
    }
    ps2_wait_write();
    outb(0x64, 0xA8);

    ps2_wait_write();
    outb(0x64, 0x20);
    if ps2_wait_read() {
        let mut cfg = inb(0x60);
        cfg &= !(1 << 5);
        ps2_wait_write();
        outb(0x64, 0x60);
        ps2_wait_write();
        outb(0x60, cfg);
    }

    for &cmd in &[0xF6u8, 0xF4u8] {
        ps2_wait_write();
        outb(0x64, 0xD4);
        ps2_wait_write();
        outb(0x60, cmd);
        let _ = ps2_wait_read();
        let _ = inb(0x60);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Event {
    Char(u8),
    MouseMove,
    MouseDown(u8),
    MouseUp(u8),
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

fn poll_event() -> Option<Event> {
    unsafe {
        if (inb(0x3FD) & 0x01) != 0 {
            let b = inb(0x3F8);
            match ESC_STATE {
                0 => {
                    if b == 0x1B {
                        ESC_STATE = 1;
                        return None;
                    }
                    return Some(Event::Char(b));
                }
                1 => {
                    ESC_STATE = if b == b'[' { 2 } else { 0 };
                    return None;
                }
                2 => {
                    ESC_STATE = 0;
                    return match b {
                        b'A' => Some(Event::Char(b'w')),
                        b'B' => Some(Event::Char(b's')),
                        b'C' => Some(Event::Char(b'd')),
                        b'D' => Some(Event::Char(b'a')),
                        _ => Some(Event::Char(b)),
                    };
                }
                _ => {
                    ESC_STATE = 0;
                    return None;
                }
            }
        }

        let st = inb(0x64);
        if (st & 0x01) == 0 {
            return None;
        }
        let data = inb(0x60);

        if (st & 0x20) != 0 {
            if MOUSE_PKT_IDX == 0 && (data & 0x08) == 0 {
                return None;
            }
            MOUSE_PKT[MOUSE_PKT_IDX] = data;
            MOUSE_PKT_IDX += 1;
            if MOUSE_PKT_IDX < 3 {
                return None;
            }
            MOUSE_PKT_IDX = 0;

            let flags = MOUSE_PKT[0];
            if (flags & 0x80) != 0 || (flags & 0x40) != 0 {
                return None;
            }

            let dx = MOUSE_PKT[1] as i8 as isize;
            let dy = MOUSE_PKT[2] as i8 as isize;
            let w = (FB_WIDTH as isize).min(MAX_W as isize).max(1);
            let h = (FB_HEIGHT as isize).min(MAX_H as isize).max(1);

            let nx = (MOUSE_X + dx).clamp(0, w - 1);
            let ny = (MOUSE_Y - dy).clamp(0, h - 1);
            let moved = nx != MOUSE_X || ny != MOUSE_Y;
            MOUSE_X = nx;
            MOUSE_Y = ny;

            let btn = flags & 0x07;
            let changed = btn ^ PREV_BTN;
            PREV_BTN = btn;
            MOUSE_BTN = btn;

            if (changed & btn) != 0 {
                return Some(Event::MouseDown(btn));
            }
            if (changed & !btn) != 0 {
                return Some(Event::MouseUp(btn));
            }
            if moved {
                return Some(Event::MouseMove);
            }
            return None;
        }

        if data == 0xE0 {
            E0_PREFIX = true;
            return None;
        }
        if E0_PREFIX {
            E0_PREFIX = false;
            if (data & 0x80) != 0 {
                return None;
            }
            return match data {
                0x48 => Some(Event::Char(b'w')),
                0x50 => Some(Event::Char(b's')),
                0x4B => Some(Event::Char(b'a')),
                0x4D => Some(Event::Char(b'd')),
                _ => None,
            };
        }
        if data == 0x2A || data == 0x36 {
            SHIFT_DOWN = true;
            return None;
        }
        if data == 0xAA || data == 0xB6 {
            SHIFT_DOWN = false;
            return None;
        }
        if (data & 0x80) != 0 {
            return None;
        }
        scancode_to_ascii(data, SHIFT_DOWN).map(Event::Char)
    }
}

#[inline(always)]
const fn pack_rgb(rgb: (u8, u8, u8)) -> u32 {
    ((rgb.0 as u32) << 16) | ((rgb.1 as u32) << 8) | (rgb.2 as u32)
}

unsafe fn bb_pixel(x: isize, y: isize, rgb: (u8, u8, u8)) {
    let w = (FB_WIDTH as usize).min(MAX_W) as isize;
    let h = (FB_HEIGHT as usize).min(MAX_H) as isize;
    if x < 0 || y < 0 || x >= w || y >= h {
        return;
    }
    BACKBUF[(y as usize) * MAX_W + (x as usize)] = pack_rgb(rgb);
}

unsafe fn bb_rect(x0: isize, y0: isize, rw: usize, rh: usize, rgb: (u8, u8, u8)) {
    let w = (FB_WIDTH as usize).min(MAX_W) as isize;
    let h = (FB_HEIGHT as usize).min(MAX_H) as isize;
    let sx0 = x0.max(0);
    let sy0 = y0.max(0);
    let sx1 = (x0 + rw as isize).min(w);
    let sy1 = (y0 + rh as isize).min(h);
    if sx0 >= sx1 || sy0 >= sy1 {
        return;
    }
    let val = pack_rgb(rgb);
    for y in sy0 as usize..sy1 as usize {
        let row = &mut BACKBUF[y * MAX_W + sx0 as usize..y * MAX_W + sx1 as usize];
        row.fill(val);
    }
}

unsafe fn bb_border(x0: isize, y0: isize, rw: usize, rh: usize, rgb: (u8, u8, u8)) {
    let w = rw as isize;
    let h = rh as isize;
    for dx in 0..w {
        bb_pixel(x0 + dx, y0, rgb);
        bb_pixel(x0 + dx, y0 + h - 1, rgb);
    }
    for dy in 0..h {
        bb_pixel(x0, y0 + dy, rgb);
        bb_pixel(x0 + w - 1, y0 + dy, rgb);
    }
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

unsafe fn bb_text(x: isize, y: isize, s: &str, fg: (u8, u8, u8)) {
    let mut cx = x;
    for &b in s.as_bytes() {
        let g = glyph_8x8(b);
        for r in 0..8isize {
            for c in 0..8isize {
                if (g[r as usize] & (1 << (7 - c))) != 0 {
                    bb_pixel(cx + c, y + r, fg);
                }
            }
        }
        cx += 8;
    }
}

unsafe fn vram_write_pixel(x: usize, y: usize, rgb_packed: u32) {
    let w = FB_WIDTH as usize;
    let h = FB_HEIGHT as usize;
    let s = FB_STRIDE as usize;
    let bpp = FB_BPP as usize;
    if FB_ADDR == 0 || x >= w || y >= h || bpp < 3 {
        return;
    }
    let ptr = (FB_ADDR as *mut u8).add(y.saturating_mul(s).saturating_add(x).saturating_mul(bpp));
    let r = ((rgb_packed >> 16) & 0xFF) as u8;
    let g = ((rgb_packed >> 8) & 0xFF) as u8;
    let b = (rgb_packed & 0xFF) as u8;
    if FB_IS_BGR != 0 {
        *ptr = b;
        *ptr.add(1) = g;
        *ptr.add(2) = r;
    } else {
        *ptr = r;
        *ptr.add(1) = g;
        *ptr.add(2) = b;
    }
}

unsafe fn vram_blit_rect(x0: isize, y0: isize, rw: isize, rh: isize, with_cursor: bool) {
    let w = (FB_WIDTH as usize).min(MAX_W) as isize;
    let h = (FB_HEIGHT as usize).min(MAX_H) as isize;
    if FB_ADDR == 0 || w == 0 || h == 0 {
        return;
    }
    let sx0 = x0.max(0);
    let sy0 = y0.max(0);
    let sx1 = (x0 + rw).min(w);
    let sy1 = (y0 + rh).min(h);
    if sx0 >= sx1 || sy0 >= sy1 {
        return;
    }

    for y in sy0 as usize..sy1 as usize {
        for x in sx0 as usize..sx1 as usize {
            let mut col = BACKBUF[y * MAX_W + x];
            if with_cursor {
                let dx = x as isize - MOUSE_X;
                let dy = y as isize - MOUSE_Y;
                if dx >= 0 && dy >= 0 && dx < CUR_W && dy < CUR_H {
                    if dx == dy || (dy == 0 && dx < 9) || (dx == 0 && dy < 9) {
                        col = 0x00FF_FFFF;
                    } else if dx > 0 && dx == dy + 1 && dx < 9 {
                        col = 0x0010_141C;
                    }
                }
            }
            vram_write_pixel(x, y, col);
        }
    }
}

unsafe fn render_scene_to_backbuf() {
    let w = (FB_WIDTH as usize).min(MAX_W);
    let h = (FB_HEIGHT as usize).min(MAX_H);
    if w == 0 || h == 0 {
        return;
    }

    bb_rect(0, 0, w, h, (16, 20, 28));
    bb_rect(0, 0, w, TOPBAR_H, (26, 30, 40));
    bb_text(10, 6, "SatsumaOS", (120, 205, 255));

    let labels: [&str; 4] = ["Term", "SysMon", "Paint", "Snake"];
    for (i, &lbl) in labels.iter().enumerate() {
        let bx = (112 + i * 74) as isize;
        let bw = lbl.len() * 8 + 12;
        let is_top = Z_ORDER[3] == i && WINDOWS[i].open && !WINDOWS[i].minimized;
        let bg = if is_top {
            (55, 110, 175)
        } else if WINDOWS[i].open {
            (40, 46, 58)
        } else {
            (30, 34, 42)
        };
        bb_rect(bx, 3, bw, 16, bg);
        bb_text(bx + 6, 7, lbl, (235, 240, 248));
    }

    for zi in 0..4 {
        draw_window_to_backbuf(Z_ORDER[zi], zi == 3);
    }
}

unsafe fn draw_window_to_backbuf(idx: usize, active: bool) {
    let win = WINDOWS[idx];
    if !win.open || win.minimized {
        return;
    }

    let border_col = if active { (90, 175, 255) } else { (65, 72, 86) };
    let title_col = if active { (35, 65, 110) } else { (32, 36, 44) };

    bb_rect(win.x, win.y, win.w, win.h, (18, 21, 28));
    bb_rect(win.x, win.y, win.w, TITLE_H, title_col);
    bb_border(win.x, win.y, win.w, win.h, border_col);

    let title = match win.app {
        AppKind::Terminal => "Terminal",
        AppKind::SysMon => "SysMon",
        AppKind::Paint => "Paint (1-5 col, C clr)",
        AppKind::Snake => "Snake (WASD, R rst)",
    };
    bb_text(win.x + 8, win.y + 4, title, (240, 245, 255));

    bb_rect(win.x + win.w as isize - 34, win.y + 3, 14, 11, (55, 62, 75));
    bb_text(win.x + win.w as isize - 31, win.y + 4, "_", (220, 225, 235));
    bb_rect(win.x + win.w as isize - 18, win.y + 3, 14, 11, (170, 50, 55));
    bb_text(win.x + win.w as isize - 15, win.y + 4, "X", (255, 255, 255));

    let bx = win.x + 8;
    let by = win.y + TITLE_H as isize + 6;

    match win.app {
        AppKind::Terminal => {
            for i in 0..TERM_COUNT {
                let ly = by + (i * LINE_H) as isize;
                if ly + 8 >= win.y + win.h as isize - 16 {
                    break;
                }
                if let Ok(s) = core::str::from_utf8(&TERM_BUF[i][..TERM_LENS[i]]) {
                    bb_text(bx, ly, s, (215, 230, 245));
                }
            }
            let py = win.y + win.h as isize - 16;
            bb_text(bx, py, "> ", (110, 230, 140));
            if let Ok(s) = core::str::from_utf8(&TERM_INPUT[..TERM_IN_LEN]) {
                bb_text(bx + 16, py, s, (255, 255, 255));
                bb_rect(bx + 16 + (TERM_IN_LEN * 8) as isize, py, 8, 8, (110, 220, 255));
            }
        }
        AppKind::SysMon => {
            bb_text(bx, by, "OS: SatsumaOS x86_64", (130, 225, 150));
            bb_text(bx, by + 14, "WM: backbuf + dirty rect", (210, 220, 235));
            bb_text(bx, by + 28, "INPUT: COM1 + PS/2 KB/MS", (180, 200, 240));
            bb_rect(bx, by + 54, 220, 10, (40, 46, 58));
            bb_rect(bx, by + 54, 156, 10, (85, 185, 250));
            bb_text(bx, by + 74, "Drag titlebars smoothly", (140, 155, 180));
        }
        AppKind::Paint => {
            for c in 1..=5u8 {
                let px = bx + ((c - 1) as isize) * 20;
                bb_rect(px, by, 16, 12, paint_color_rgb(c));
                if PAINT_COLOR == c {
                    bb_border(px - 1, by - 1, 18, 14, (255, 255, 255));
                }
            }
            let cy0 = by + 18;
            for py in 0..PAINT_H {
                for px in 0..PAINT_W {
                    let v = PAINT_CANVAS[py * PAINT_W + px];
                    if v != 0 {
                        bb_pixel(bx + px as isize, cy0 + py as isize, paint_color_rgb(v));
                    }
                }
            }
            bb_border(bx, cy0, PAINT_W, PAINT_H, (85, 95, 115));
        }
        AppKind::Snake => {
            let cell = 12isize;
            let aw = 18 * cell;
            let ah = 12 * cell;
            bb_rect(bx, by, aw as usize, ah as usize, (12, 16, 22));
            bb_border(bx, by, aw as usize, ah as usize, (70, 90, 120));
            bb_rect(
                bx + SNAKE_FX * cell + 2,
                by + SNAKE_FY * cell + 2,
                (cell - 4) as usize,
                (cell - 4) as usize,
                (235, 75, 85),
            );
            bb_rect(
                bx + SNAKE_SX * cell + 1,
                by + SNAKE_SY * cell + 1,
                (cell - 2) as usize,
                (cell - 2) as usize,
                (90, 235, 130),
            );
            bb_text(bx, by + ah + 6, "SCORE: ", (200, 215, 235));
            let mut sc = SNAKE_SCORE;
            let mut digits = [b'0'; 8];
            let mut idx_d = 8usize;
            if sc == 0 {
                idx_d -= 1;
            } else {
                while sc > 0 && idx_d > 0 {
                    idx_d -= 1;
                    digits[idx_d] = b'0' + (sc % 10) as u8;
                    sc /= 10;
                }
            }
            let s = core::str::from_utf8_unchecked(&digits[idx_d..]);
            bb_text(bx + 56, by + ah + 6, s, (250, 220, 90));
        }
    }
}

fn term_push_line(line: &[u8]) {
    unsafe {
        let n = line.len().min(LINE_CAP);
        if TERM_COUNT < TERM_LINES {
            TERM_BUF[TERM_COUNT][..n].copy_from_slice(&line[..n]);
            TERM_LENS[TERM_COUNT] = n;
            TERM_COUNT += 1;
        } else {
            for i in 1..TERM_LINES {
                TERM_BUF[i - 1] = TERM_BUF[i];
                TERM_LENS[i - 1] = TERM_LENS[i];
            }
            TERM_BUF[TERM_LINES - 1][..n].copy_from_slice(&line[..n]);
            TERM_LENS[TERM_LINES - 1] = n;
        }
        SCENE_DIRTY = true;
    }
    com1_puts(core::str::from_utf8(line).unwrap_or(""));
    com1_puts("\n");
}

fn term_push_str(s: &str) {
    term_push_line(s.as_bytes());
}

fn term_init_once() {
    unsafe {
        if !TERM_INITED {
            TERM_INITED = true;
            term_push_str("SatsumaOS term v0.3");
            term_push_str("Type 'help' for commands.");
        }
    }
}

fn eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

unsafe fn bring_to_front(win_idx: usize) {
    let mut pos = None;
    for (i, &w) in Z_ORDER.iter().enumerate() {
        if w == win_idx {
            pos = Some(i);
            break;
        }
    }
    if let Some(p) = pos {
        for i in p..3 {
            Z_ORDER[i] = Z_ORDER[i + 1];
        }
        Z_ORDER[3] = win_idx;
    }
}

fn open_app(kind: AppKind) {
    unsafe {
        let idx = kind as usize;
        WINDOWS[idx].open = true;
        WINDOWS[idx].minimized = false;
        bring_to_front(idx);
        SCENE_DIRTY = true;
    }
}

fn term_run_cmd(line: &[u8]) {
    let mut start = 0;
    while start < line.len() && (line[start] == b' ' || line[start] == b'\t') {
        start += 1;
    }
    let mut end = line.len();
    while end > start && (line[end - 1] == b' ' || line[end - 1] == b'\t') {
        end -= 1;
    }
    let cmd = &line[start..end];
    if cmd.is_empty() {
        return;
    }

    if eq_bytes(cmd, b"help") {
        term_push_str("help clear echo <x> open <sysmon|paint|snake> reboot");
    } else if eq_bytes(cmd, b"clear") {
        unsafe {
            TERM_COUNT = 0;
            SCENE_DIRTY = true;
        }
    } else if cmd.len() > 5 && &cmd[..5] == b"echo " {
        if let Ok(s) = core::str::from_utf8(&cmd[5..]) {
            term_push_str(s);
        }
    } else if cmd.len() > 5 && &cmd[..5] == b"open " {
        let arg = &cmd[5..];
        if eq_bytes(arg, b"sysmon") {
            open_app(AppKind::SysMon);
            term_push_str("opened sysmon");
        } else if eq_bytes(arg, b"paint") {
            open_app(AppKind::Paint);
            term_push_str("opened paint");
        } else if eq_bytes(arg, b"snake") {
            open_app(AppKind::Snake);
            term_push_str("opened snake");
        } else {
            term_push_str("apps: sysmon, paint, snake");
        }
    } else if eq_bytes(cmd, b"reboot") {
        term_push_str("rebooting...");
        unsafe { outb(0x64, 0xFE); }
        loop {
            unsafe { asm!("cli", "hlt", options(nomem, nostack)); }
        }
    } else {
        term_push_str("unknown cmd (try 'help')");
    }
}

fn term_key(ch: u8) {
    unsafe {
        if ch == b'\n' || ch == b'\r' {
            let mut line = [0u8; LINE_CAP + 3];
            line[0] = b'>';
            line[1] = b' ';
            let n = TERM_IN_LEN.min(LINE_CAP);
            line[2..2 + n].copy_from_slice(&TERM_INPUT[..n]);
            term_push_line(&line[..2 + n]);
            term_run_cmd(&TERM_INPUT[..n]);
            TERM_IN_LEN = 0;
            SCENE_DIRTY = true;
        } else if ch == 0x08 || ch == 0x7F {
            if TERM_IN_LEN > 0 {
                TERM_IN_LEN -= 1;
                SCENE_DIRTY = true;
            }
        } else if TERM_IN_LEN < LINE_CAP && (ch.is_ascii_graphic() || ch == b' ') {
            TERM_INPUT[TERM_IN_LEN] = ch;
            TERM_IN_LEN += 1;
            SCENE_DIRTY = true;
        }
    }
}

fn snake_step() {
    unsafe {
        SNAKE_TICK = SNAKE_TICK.wrapping_add(1);
        if (SNAKE_TICK % 24) != 0 {
            return;
        }
        let cols = 18isize;
        let rows = 12isize;
        SNAKE_SX += SNAKE_DX;
        SNAKE_SY += SNAKE_DY;
        if SNAKE_SX < 0 { SNAKE_SX = cols - 1; }
        if SNAKE_SX >= cols { SNAKE_SX = 0; }
        if SNAKE_SY < 0 { SNAKE_SY = rows - 1; }
        if SNAKE_SY >= rows { SNAKE_SY = 0; }

        if SNAKE_SX == SNAKE_FX && SNAKE_SY == SNAKE_FY {
            SNAKE_SCORE += 1;
            SNAKE_RNG = SNAKE_RNG.wrapping_mul(6364136223846793005).wrapping_add(1);
            SNAKE_FX = ((SNAKE_RNG >> 16) % (cols as u64)) as isize;
            SNAKE_RNG = SNAKE_RNG.wrapping_mul(6364136223846793005).wrapping_add(1);
            SNAKE_FY = ((SNAKE_RNG >> 16) % (rows as u64)) as isize;
        }
        SCENE_DIRTY = true;
    }
}

fn handle_key(ch: u8) {
    unsafe {
        let top_idx = Z_ORDER[3];
        if !WINDOWS[top_idx].open || WINDOWS[top_idx].minimized {
            return;
        }
        match WINDOWS[top_idx].app {
            AppKind::Terminal => term_key(ch),
            AppKind::Snake => match ch {
                b'w' | b'W' => if SNAKE_DY != 1 { SNAKE_DX = 0; SNAKE_DY = -1; },
                b's' | b'S' => if SNAKE_DY != -1 { SNAKE_DX = 0; SNAKE_DY = 1; },
                b'a' | b'A' => if SNAKE_DX != 1 { SNAKE_DX = -1; SNAKE_DY = 0; },
                b'd' | b'D' => if SNAKE_DX != -1 { SNAKE_DX = 1; SNAKE_DY = 0; },
                b'r' | b'R' => {
                    SNAKE_SX = 8; SNAKE_SY = 6; SNAKE_DX = 1; SNAKE_DY = 0; SNAKE_SCORE = 0;
                    SCENE_DIRTY = true;
                }
                _ => {}
            },
            AppKind::Paint => match ch {
                b'c' | b'C' => {
                    PAINT_CANVAS = [0; PAINT_W * PAINT_H];
                    SCENE_DIRTY = true;
                }
                b'1'..=b'5' => {
                    PAINT_COLOR = ch - b'0';
                    SCENE_DIRTY = true;
                }
                _ => {}
            },
            AppKind::SysMon => {}
        }
    }
}

fn paint_color_rgb(idx: u8) -> (u8, u8, u8) {
    match idx {
        1 => (235, 70, 70),
        2 => (70, 225, 110),
        3 => (80, 150, 250),
        4 => (240, 210, 60),
        5 => (235, 240, 248),
        _ => (22, 26, 34),
    }
}

fn handle_mouse_down(mx: isize, my: isize) {
    unsafe {
        if my < TOPBAR_H as isize {
            let labels: [&str; 4] = ["Term", "SysMon", "Paint", "Snake"];
            for (i, &lbl) in labels.iter().enumerate() {
                let bx = (112 + i * 74) as isize;
                let bw = (lbl.len() * 8 + 12) as isize;
                if mx >= bx && mx < bx + bw && my >= 3 && my < 19 {
                    let w = &mut WINDOWS[i];
                    if !w.open {
                        w.open = true;
                        w.minimized = false;
                    } else if w.minimized {
                        w.minimized = false;
                    } else if Z_ORDER[3] == i {
                        w.minimized = true;
                    }
                    bring_to_front(i);
                    SCENE_DIRTY = true;
                    return;
                }
            }
            return;
        }

        for zi in (0..4).rev() {
            let idx = Z_ORDER[zi];
            let w = WINDOWS[idx];
            if !w.open || w.minimized {
                continue;
            }
            let x1 = w.x + w.w as isize;
            let y1 = w.y + w.h as isize;
            if mx >= w.x && mx < x1 && my >= w.y && my < y1 {
                bring_to_front(idx);
                SCENE_DIRTY = true;

                let close_x = x1 - 18;
                let min_x = x1 - 34;
                if my >= w.y + 3 && my < w.y + 14 {
                    if mx >= close_x && mx < close_x + 14 {
                        WINDOWS[idx].open = false;
                        return;
                    }
                    if mx >= min_x && mx < min_x + 14 {
                        WINDOWS[idx].minimized = true;
                        return;
                    }
                    DRAG_WIN = Some(idx);
                    DRAG_OFF_X = mx - w.x;
                    DRAG_OFF_Y = my - w.y;
                    return;
                }

                if w.app == AppKind::Paint {
                    let cx = mx - (w.x + 8);
                    let cy = my - (w.y + TITLE_H as isize + 24);
                    if cx >= 0 && cy >= 0 && (cx as usize) < PAINT_W && (cy as usize) < PAINT_H {
                        for dy in -1..=1 {
                            for dx in -1..=1 {
                                let px = cx + dx;
                                let py = cy + dy;
                                if px >= 0 && py >= 0 && (px as usize) < PAINT_W && (py as usize) < PAINT_H {
                                    PAINT_CANVAS[(py as usize) * PAINT_W + (px as usize)] = PAINT_COLOR;
                                }
                            }
                        }
                    }
                }
                return;
            }
        }
    }
}

#[no_mangle]
pub extern "C" fn comp_main() -> ! {
    term_init_once();
    unsafe {
        mouse_init();
        render_scene_to_backbuf();
        let w = (FB_WIDTH as usize).min(MAX_W) as isize;
        let h = (FB_HEIGHT as usize).min(MAX_H) as isize;
        vram_blit_rect(0, 0, w, h, true);
        PREV_MOUSE_X = MOUSE_X;
        PREV_MOUSE_Y = MOUSE_Y;
        SCENE_DIRTY = false;
    }

    loop {
        let mut mouse_moved = false;

        while let Some(ev) = poll_event() {
            unsafe {
                match ev {
                    Event::Char(b) => handle_key(b),
                    Event::MouseMove => {
                        mouse_moved = true;
                        if let Some(d_idx) = DRAG_WIN {
                            let old_x = WINDOWS[d_idx].x;
                            let old_y = WINDOWS[d_idx].y;
                            let ow = WINDOWS[d_idx].w as isize;
                            let oh = WINDOWS[d_idx].h as isize;
                            let nx = (MOUSE_X - DRAG_OFF_X).max(0);
                            let ny = (MOUSE_Y - DRAG_OFF_Y).max(TOPBAR_H as isize);
                            if nx != old_x || ny != old_y {
                                WINDOWS[d_idx].x = nx;
                                WINDOWS[d_idx].y = ny;
                                render_scene_to_backbuf();
                                let ux0 = old_x.min(nx);
                                let uy0 = old_y.min(ny);
                                let ux1 = (old_x + ow).max(nx + ow);
                                let uy1 = (old_y + oh).max(ny + oh);
                                vram_blit_rect(ux0, uy0, ux1 - ux0, uy1 - uy0, true);
                                PREV_MOUSE_X = MOUSE_X;
                                PREV_MOUSE_Y = MOUSE_Y;
                                SCENE_DIRTY = false;
                            }
                        } else if (MOUSE_BTN & 0x01) != 0 {
                            let top_idx = Z_ORDER[3];
                            let w = WINDOWS[top_idx];
                            if w.open && !w.minimized && w.app == AppKind::Paint {
                                let cx = MOUSE_X - (w.x + 8);
                                let cy = MOUSE_Y - (w.y + TITLE_H as isize + 24);
                                if cx >= 0 && cy >= 0 && (cx as usize) < PAINT_W && (cy as usize) < PAINT_H {
                                    PAINT_CANVAS[(cy as usize) * PAINT_W + (cx as usize)] = PAINT_COLOR;
                                    SCENE_DIRTY = true;
                                }
                            }
                        }
                    }
                    Event::MouseDown(btn) => {
                        if (btn & 0x01) != 0 {
                            handle_mouse_down(MOUSE_X, MOUSE_Y);
                        }
                    }
                    Event::MouseUp(btn) => {
                        if (btn & 0x01) == 0 {
                            DRAG_WIN = None;
                        }
                    }
                }
            }
        }

        unsafe {
            let snake_active = WINDOWS[AppKind::Snake as usize].open
                && !WINDOWS[AppKind::Snake as usize].minimized;
            if snake_active {
                snake_step();
            }

            if SCENE_DIRTY {
                render_scene_to_backbuf();
                let w = (FB_WIDTH as usize).min(MAX_W) as isize;
                let h = (FB_HEIGHT as usize).min(MAX_H) as isize;
                vram_blit_rect(0, 0, w, h, true);
                PREV_MOUSE_X = MOUSE_X;
                PREV_MOUSE_Y = MOUSE_Y;
                SCENE_DIRTY = false;
            } else if mouse_moved && (MOUSE_X != PREV_MOUSE_X || MOUSE_Y != PREV_MOUSE_Y) {
                vram_blit_rect(PREV_MOUSE_X, PREV_MOUSE_Y, CUR_W, CUR_H, false);
                vram_blit_rect(MOUSE_X, MOUSE_Y, CUR_W, CUR_H, true);
                PREV_MOUSE_X = MOUSE_X;
                PREV_MOUSE_Y = MOUSE_Y;
            }
        }

        core::hint::spin_loop();
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    com1_puts("\n[SatsumaOS COMP PANIC] ");
    if let Some(m) = info.message().as_str() {
        com1_puts(m);
    }
    com1_puts("\n");
    loop {
        unsafe { asm!("cli", "hlt", options(nomem, nostack)); }
    }
}
