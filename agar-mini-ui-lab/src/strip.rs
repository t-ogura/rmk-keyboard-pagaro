//! own-strip: the LED strips (the home screen's and the LED sheet's preview)
//! drawn by this crate's own code while the panel's rows go out.
//!
//! Why not by Slint: a strip moves every 33 ms. Left in the screen it cost 34
//! to 36 ms of every pass on the RP2350 (the renderer walks the whole screen
//! for its 16 small pieces). Drawn by Slint in a window of its own it still
//! cost 12 to 16 ms (measured 2026-12-07) — not for the pixels, a few
//! hundred, but for drawing a window at all. Here it is a few sines and one
//! short loop per row.
//!
//! It has to come out as the screen draws it, pixel for pixel
//! (examples/strip_check.rs, examples/sheet_check.rs). So nothing is worked
//! out anew:
//! - where a piece is, what colour and how strong: the expressions of
//!   `LedStrip` in display.slint, written as the Rust that Slint makes of
//!   them (all arithmetic in `f64`, cut to `f32` where a function is called
//!   or a property set), with Slint's own `sin`, `pow`, `mod`, `hsv` and
//!   colour mixing. **If `LedStrip` in display.slint changes, this file has
//!   to follow**; the two checks say so when it does not.
//! - which pixels a piece covers, and how much of each at its round corners:
//!   taken once, at start-up, from a strip that Slint draws in white
//!   (`Strip::taken_from`).
//! - how a colour goes onto a pixel: the renderer's own steps (the opacity
//!   to 8 bits by cutting off, the colour times it, times the corner's
//!   share, then its `blend`).

use alloc::boxed::Box;

use slint::Color;
use slint::platform::software_renderer::{PremultipliedRgbaColor, Rgb565Pixel, TargetPixel};
// What the code that Slint makes of a .slint file calls for `sin()` etc.
use slint::private_unstable_api::re_exports::builtin_functions as screen;

/// The pieces of a strip (`for n in 16` in display.slint).
const PIECES: usize = 16;
/// A piece's height in rows (`height: 5px`).
const PIECE_ROWS: usize = 5;

/// What a strip is to show: the properties of `LedStrip`.
pub struct Look {
    pub effect: i32,
    pub phase: f32,
    pub tint: Color,
    pub intensity: f32,
    pub a: Color,
    pub b: Color,
    pub c: Color,
    pub mixed: bool,
}

/// One piece as the panel gets it: its top row and its colour, as the
/// renderer has it (red, green, blue, each already times the opacity, and
/// the opacity). Opacity 0: not drawn.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Piece {
    y: i32,
    colour: [u8; 4],
}

/// What does not change about a piece: its first column on the screen, how
/// many it is wide (the renderer brings its left and its right edge to whole
/// pixels each by itself: every other piece is a pixel narrower), and how
/// much of each pixel it covers (0..=255), `width` a row, `PIECE_ROWS` rows.
#[derive(Default)]
struct Shape {
    x: i32,
    width: usize,
    cover: Box<[u8]>,
}

pub struct Strip {
    /// Where the `LedStrip` is on the screen and how large, in display.slint's
    /// own numbers.
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    shapes: [Shape; PIECES],
    pieces: [Piece; PIECES],
    /// It is on the screen right now.
    pub shown: bool,
}

/// As the renderer brings a place to whole pixels (euclid's `round`).
fn whole(v: f32) -> i32 {
    libm::floorf(v + 0.5) as i32
}

impl Strip {
    /// A strip that is at `on_screen` (x, y) on the screen and `size` (width,
    /// height) large, with the shape of its pieces taken from `drawn`: what
    /// Slint drew, `stride` pixels a row, of the same `LedStrip` at
    /// `in_window` (x, y), solid white at full strength and phase 0.
    pub fn taken_from(
        drawn: &[PremultipliedRgbaColor],
        stride: usize,
        in_window: (f32, f32),
        on_screen: (f32, f32),
        size: (f32, f32),
    ) -> Self {
        let mut strip = Strip {
            left: in_window.0,
            top: in_window.1,
            width: size.0,
            height: size.1,
            shapes: Default::default(),
            pieces: [Piece::default(); PIECES],
            shown: false,
        };
        let mut shapes: [Shape; PIECES] = Default::default();
        for (n, shape) in shapes.iter_mut().enumerate() {
            // The piece, where it is in what Slint drew.
            let (first, end) = strip.columns(n);
            let y = strip.row(n, 0.0);
            let width = (end - first).max(1) as usize;
            let cover: Box<[u8]> = (0..PIECE_ROWS * width)
                .map(|at| {
                    let pixel = (y as usize + at / width) * stride + first as usize + at % width;
                    // White at full strength: a pixel's opacity is the share
                    // of it that the piece covers. (Outside what was drawn,
                    // against all expectation: all of it.)
                    drawn.get(pixel).map_or(255, |px| px.alpha)
                })
                .collect();
            // Nothing drawn there, against all expectation: a plain block,
            // rather than no strip at all.
            let drawn_at_all = cover[(PIECE_ROWS / 2) * width + width / 2] == 255;
            *shape = Shape {
                x: 0,
                width,
                cover: if drawn_at_all { cover } else { alloc::vec![255; PIECE_ROWS * width].into_boxed_slice() },
            };
        }
        (strip.left, strip.top) = on_screen;
        for (n, shape) in shapes.iter_mut().enumerate() {
            shape.x = strip.columns(n).0;
        }
        strip.shapes = shapes;
        strip
    }

    /// The columns of piece `n`: its first, and the one after its last.
    fn columns(&self, n: usize) -> (i32, i32) {
        let n = n as i32;
        // `x: n * parent.width / 16;`
        let x = (((n as f64) * (self.width as f64)) / 16f64) as f32;
        // `width: parent.width / 16 - 1px;`
        let width = ((self.width as f64 / 16f64) - 1f64) as f32;
        // The renderer adds the places of the things a piece is in (whole
        // numbers, all of them) and then its own; the right edge is the left
        // one plus the width; each goes to whole pixels by itself.
        let left = self.left + x;
        (whole(left), whole(left + width))
    }

    /// The top row of piece `n`.
    fn row(&self, n: usize, phase: f32) -> i32 {
        let n = n as i32;
        // `y: parent.height/2 + sin((n*28+root.phase)*1deg)*2px;`
        let y = ((self.height as f64 / 2f64)
            + (screen::sin((((n as f64 * 28f64) + phase as f64) * 1f64) as f32) as f64) * 2f64) as f32;
        whole(self.top + y)
    }

    /// The colour of piece `n` as the renderer puts it onto a pixel that the
    /// piece covers all of.
    fn colour(n: usize, look: &Look) -> [u8; 4] {
        let n = n as i32;
        let (effect, phase) = (look.effect, look.phase);
        // `opacity: root.effect == 4 ? 0 : root.intensity * (...)`
        let opacity: f32 = if effect == 4 {
            0f64 as f32
        } else {
            ((look.intensity as f64)
                * (match effect {
                    // 2 breathing
                    2 => 0.55f64 + (0.45f64 * (screen::sin((phase as f64 * 1f64) as f32) as f64)),
                    // 3 wave
                    3 => {
                        0.52f64
                            + (0.48f64
                                * (screen::sin((((phase as f64) + (n as f64 * 28f64)) * 1f64) as f32) as f64))
                    }
                    // 5 comet
                    5 => screen::pow(
                        (1f64
                            - (screen::modulo(((phase as f64 / 180f64) + (n as f64 * 0.05f64)) as f32, 1f64 as f32)
                                as f64)) as f32,
                        3f64 as f32,
                    ) as f64,
                    // 6 reactive
                    6 => screen::pow(
                        (0f64 as f32)
                            .max(screen::sin((((phase as f64 * 2f64) + (n as f64 * 137f64)) * 1f64) as f32)),
                        6f64 as f32,
                    ) as f64,
                    _ => 1f64,
                })) as f32
        };
        // `background: ...`
        let colour: Color = if effect == 7 {
            // 7 heatmap
            screen::hsv((240f64 - (n as f64 * 16f64)) as f32, 1f64 as f32, 1f64 as f32, 1f64 as f32)
        } else if effect == 0 || look.mixed {
            if (n as f64) < 8f64 {
                screen::color_mix(look.a, look.b, (n as f64 / 7f64) as f32)
            } else {
                screen::color_mix(look.b, look.c, ((n as f64 - 8f64) / 7f64) as f32)
            }
        } else {
            look.tint
        };
        // The renderer. Nothing at opacity 0; else the opacity to 8 bits (cut
        // off), the colour's own times it, and red, green and blue times that.
        if opacity == 0.0 || colour.alpha() == 0 {
            return [0; 4];
        }
        let strength = (opacity * 255.) as u8;
        let alpha = if strength < 255 {
            ((colour.alpha() as u32 * strength as u32) / 255) as u8
        } else {
            colour.alpha()
        };
        let times = |channel: u8| (channel as u16 * alpha as u16 / 255) as u8;
        [times(colour.red()), times(colour.green()), times(colour.blue()), alpha]
    }

    /// Bring the strip to `look`. True if anything it lays over the screen
    /// has changed.
    pub fn update(&mut self, look: &Look) -> bool {
        let mut pieces = [Piece::default(); PIECES];
        for (n, piece) in pieces.iter_mut().enumerate() {
            let colour = Self::colour(n, look);
            // A piece that is not drawn is the same wherever it is.
            if colour[3] != 0 {
                *piece = Piece { y: self.row(n, look.phase), colour };
            }
        }
        let changed = pieces != self.pieces;
        self.pieces = pieces;
        changed
    }

    /// Lay the strip over one row for the panel: `out` is what row `y` of the
    /// screen has from column `x0` on, RGB565 with the high byte first.
    pub fn lay_over(&self, y: usize, x0: usize, out: &mut [u8]) {
        let (y, first, end) = (y as i32, x0 as i32, (x0 + out.len() / 2) as i32);
        for (piece, shape) in self.pieces.iter().zip(&self.shapes) {
            let row = y - piece.y;
            if piece.colour[3] == 0 || row < 0 || row >= PIECE_ROWS as i32 {
                continue;
            }
            let [red, green, blue, alpha] = piece.colour.map(u32::from);
            let cover = &shape.cover[row as usize * shape.width..][..shape.width];
            for (x, &share) in (shape.x..).zip(cover) {
                if share == 0 || x < first || x >= end {
                    continue;
                }
                // As the renderer does at a round corner; where the piece
                // covers all of a pixel this is the colour itself.
                let share = share as u32;
                let colour = PremultipliedRgbaColor {
                    alpha: ((alpha * share) / 255) as u8,
                    red: ((red * share) / 255) as u8,
                    green: ((green * share) / 255) as u8,
                    blue: ((blue * share) / 255) as u8,
                };
                let at = (x - first) as usize * 2;
                let mut pixel = Rgb565Pixel(u16::from_be_bytes([out[at], out[at + 1]]));
                TargetPixel::blend(&mut pixel, colour);
                out[at..at + 2].copy_from_slice(&pixel.0.to_be_bytes());
            }
        }
    }
}
