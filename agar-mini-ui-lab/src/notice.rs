//! A few lines of text on the panel without Slint, without a heap and
//! without a frame buffer: for telling why the screen cannot start (no
//! PSRAM, for one). One panel row at a time, as RGB565 with the high byte
//! first, the way the panel takes it.
//!
//! Capital letters, digits and `. - :` only; anything else is a space.

use crate::{HEIGHT, WIDTH};

pub struct Line<'a> {
    pub text: &'a str,
    /// Size of one font dot in pixels. A character is 5 x 7 dots, 6 apart.
    pub scale: u8,
    /// RGB565.
    pub color: u16,
}

/// Pixels between lines.
const GAP: usize = 16;

/// Row `y` of the panel showing `lines`, centred, on black. `out`: at least
/// `WIDTH * 2` bytes.
pub fn row(lines: &[Line], y: usize, out: &mut [u8]) {
    let out = &mut out[..WIDTH * 2];
    out.fill(0);
    let height: usize = lines.iter().map(|l| 7 * l.scale as usize).sum::<usize>() + GAP * lines.len().saturating_sub(1);
    let mut top = HEIGHT.saturating_sub(height) / 2;
    for line in lines {
        let scale = line.scale.max(1) as usize;
        if y >= top && y < top + 7 * scale {
            let dots = (y - top) / scale;
            let width = line.text.len() * 6 * scale - scale;
            let mut x = WIDTH.saturating_sub(width) / 2;
            for c in line.text.bytes() {
                let bits = glyph(c)[dots];
                for column in 0..5 {
                    if bits & (0b10000 >> column) != 0 {
                        let from = x + column * scale;
                        for pixel in out[from * 2..].chunks_exact_mut(2).take(scale) {
                            pixel.copy_from_slice(&line.color.to_be_bytes());
                        }
                    }
                }
                x += 6 * scale;
                if x + 5 * scale > WIDTH {
                    break;
                }
            }
            return;
        }
        top += 7 * scale + GAP;
    }
}

/// 5 x 7 dots, one byte per row, the left dot in bit 4.
fn glyph(c: u8) -> [u8; 7] {
    match c {
        b'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        b'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        b'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        b'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        b'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        b'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        b'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
        b'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        b'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100],
        b'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        b'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        b'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        b'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        b'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        b'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        b'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        b'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        b'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        b'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        b'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        b'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        b'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        b'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        b'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        b'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        b'0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        b'1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        b'3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        b'4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        b'5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        b'6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        b'7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        b'8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        b'9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        b'.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        b'-' => [0, 0, 0, 0b01110, 0, 0, 0],
        b':' => [0, 0b01100, 0b01100, 0, 0b01100, 0b01100, 0],
        _ => [0; 7],
    }
}

/// The PGA2350's PSRAM did not answer: the screen has nowhere to live.
pub const NO_PSRAM: [Line<'static>; 4] = [
    Line { text: "NO PSRAM", scale: 6, color: 0xF9D5 },
    Line { text: "THE SCREEN CANNOT START", scale: 3, color: 0xFFFF },
    Line { text: "KEYS AND BALL STILL WORK", scale: 3, color: 0x9492 },
    Line { text: "LOG: PSRAM NOT FOUND", scale: 3, color: 0x9492 },
];
