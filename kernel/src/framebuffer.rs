use bootloader_api::info::{FrameBuffer, PixelFormat};

pub struct Screen<'a> {
    fb: &'a mut FrameBuffer,
}

impl<'a> Screen<'a> {
    pub fn new(fb: &'a mut FrameBuffer) -> Self {
        Self { fb }
    }

    pub fn clear(&mut self, rgb: (u8, u8, u8)) {
        let info = self.fb.info();
        let bpp = info.bytes_per_pixel;
        let stride = info.stride;
        let width = info.width;
        let height = info.height;
        let pixel = self.encode_color(rgb);
        let buffer = self.fb.buffer_mut();

        if bpp == 0 {
            return;
        }

        for y in 0..height {
            for x in 0..width {
                let offset = match y
                    .checked_mul(stride)
                    .and_then(|v| v.checked_add(x))
                    .and_then(|v| v.checked_mul(bpp))
                {
                    Some(o) => o,
                    None => continue,
                };

                if let Some(dst) = buffer.get_mut(offset..offset + bpp) {
                    dst.copy_from_slice(&pixel[..bpp]);
                }
            }
        }
    }

    pub fn draw_str(&mut self, mut x: usize, mut y: usize, text: &str, rgb: (u8, u8, u8)) {
        let start_x = x;
        for ch in text.chars() {
            if ch == '\n' {
                x = start_x;
                y += 12;
                continue;
            }
            self.draw_char(x, y, ch, rgb);
            x += 9;
        }
    }

    fn draw_char(&mut self, x: usize, y: usize, ch: char, rgb: (u8, u8, u8)) {
        let glyph = glyph_8x8(ch);
        let info = self.fb.info();
        let bpp = info.bytes_per_pixel;
        let stride = info.stride;
        let pixel = self.encode_color(rgb);
        let buffer = self.fb.buffer_mut();

        if bpp == 0 {
            return;
        }

        for (row_idx, row_bits) in glyph.iter().enumerate() {
            let py = y + row_idx;
            if py >= info.height {
                break;
            }
            for col_idx in 0..8 {
                if (row_bits >> (7 - col_idx)) & 1 == 1 {
                    let px = x + col_idx;
                    if px < info.width {
                        if let Some(offset) = py
                            .checked_mul(stride)
                            .and_then(|v| v.checked_add(px))
                            .and_then(|v| v.checked_mul(bpp))
                        {
                            if let Some(dst) = buffer.get_mut(offset..offset + bpp) {
                                dst.copy_from_slice(&pixel[..bpp]);
                            }
                        }
                    }
                }
            }
        }
    }

    fn encode_color(&self, (r, g, b): (u8, u8, u8)) -> [u8; 4] {
        match self.fb.info().pixel_format {
            PixelFormat::Rgb => [r, g, b, 0],
            PixelFormat::Bgr => [b, g, r, 0],
            PixelFormat::U8 => [((r as u16 + g as u16 + b as u16) / 3) as u8, 0, 0, 0],
            _ => [r, g, b, 0],
        }
    }
}

fn glyph_8x8(ch: char) -> [u8; 8] {
    match ch.to_ascii_uppercase() {
        'A' => [0x18, 0x3C, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x00],
        'B' => [0x7C, 0x66, 0x66, 0x7C, 0x66, 0x66, 0x7C, 0x00],
        'C' => [0x3C, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3C, 0x00],
        'D' => [0x78, 0x6C, 0x66, 0x66, 0x66, 0x6C, 0x78, 0x00],
        'E' => [0x7E, 0x60, 0x60, 0x78, 0x60, 0x60, 0x7E, 0x00],
        'F' => [0x7E, 0x60, 0x60, 0x78, 0x60, 0x60, 0x60, 0x00],
        'G' => [0x3C, 0x66, 0x60, 0x6E, 0x66, 0x66, 0x3E, 0x00],
        'H' => [0x66, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x00],
        'I' => [0x3C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00],
        'K' => [0x66, 0x6C, 0x78, 0x70, 0x78, 0x6C, 0x66, 0x00],
        'L' => [0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7E, 0x00],
        'M' => [0x63, 0x77, 0x7F, 0x6B, 0x63, 0x63, 0x63, 0x00],
        'N' => [0x66, 0x76, 0x7E, 0x7E, 0x6E, 0x66, 0x66, 0x00],
        'O' => [0x3C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        'P' => [0x7C, 0x66, 0x66, 0x7C, 0x60, 0x60, 0x60, 0x00],
        'R' => [0x7C, 0x66, 0x66, 0x7C, 0x78, 0x6C, 0x66, 0x00],
        'S' => [0x3C, 0x66, 0x60, 0x3C, 0x06, 0x66, 0x3C, 0x00],
        'T' => [0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        'U' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        'V' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00],
        'W' => [0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00],
        'X' => [0x66, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x66, 0x00],
        'Y' => [0x66, 0x66, 0x66, 0x3C, 0x18, 0x18, 0x18, 0x00],
        ':' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00],
        '!' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x7E, 0x00, 0x00, 0x00, 0x00],
        '/' => [0x02, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x40, 0x00],
        '0' => [0x3C, 0x66, 0x6E, 0x76, 0x66, 0x66, 0x3C, 0x00],
        '1' => [0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00],
        ' ' => [0x00; 8],
		'6' => [0x3C, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x3C, 0x00],
        '8' => [0x3C, 0x66, 0x66, 0x3C, 0x66, 0x66, 0x3C, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF],
        _ => [0xFF, 0x81, 0x81, 0x81, 0x81, 0x81, 0xFF, 0x00],
		
    }
}
