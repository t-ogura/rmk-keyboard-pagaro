//! own-strip on the PC: does the LED strip drawn by src/strip.rs come out as
//! the screen itself draws it?
//!
//!   cargo run --release --features own-ribbon --example strip_check -- /tmp/strip_screen.bin
//!   cargo run --release --features own-ribbon,own-strip --example strip_check -- /tmp/strip_own.bin
//!   cmp /tmp/strip_screen.bin /tmp/strip_own.bin
//!
//! Both runs go through the same frames (every LED effect, both cases, a
//! layer and a palette change, 33 ms apart; then every effect again at three
//! strengths, with each of the four sources of its colour, faster) and write
//! what the panel would be sent for the strip's box after each. The files
//! must be equal.

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

use agar_mini_ui_lab::{KeyboardState, PIXELS, Rgb565Pixel, Ui, WIDTH};

static NOW_MS: AtomicU64 = AtomicU64::new(0);

/// The strip's box (`STRIP` of the library, which exists only with own-strip).
const BOX: (usize, usize, usize, usize) = (324, 408, 122, 14);

fn frames(ui: &mut Ui, frame: &mut [Rgb565Pixel], out: &mut Vec<u8>, count: u32) {
    let (left, top, width, height) = BOX;
    for _ in 0..count {
        NOW_MS.fetch_add(33, Ordering::Relaxed);
        ui.draw(frame);
        #[cfg(feature = "own-strip")]
        ui.update_strip();
        for y in top..top + height {
            let mut row = Vec::with_capacity(width * 2);
            for px in &frame[y * WIDTH + left..y * WIDTH + left + width] {
                row.extend_from_slice(&px.0.to_be_bytes());
            }
            #[cfg(feature = "own-strip")]
            ui.strip_over_row(y, left, &mut row);
            out.extend_from_slice(&row);
        }
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("output file");
    let mut ui = Ui::new(|| NOW_MS.load(Ordering::Relaxed));
    let mut frame = vec![Rgb565Pixel(0); PIXELS];
    let mut out = Vec::new();
    let mut state = KeyboardState { layer: 2, ..Default::default() };
    ui.set_state(state);

    for theme in 0..2 {
        ui.set_theme(theme);
        for effect in 0..=7 {
            ui.set_led_effect(effect);
            frames(&mut ui, &mut frame, &mut out, 40);
        }
        ui.set_led_effect(0);
        for palette in 0..6 {
            ui.set_palette(palette);
            frames(&mut ui, &mut frame, &mut out, 12);
        }
        state.layer = (state.layer + 1) % 4;
        ui.set_state(state);
        frames(&mut ui, &mut frame, &mut out, 20);
    }
    // Weaker light (the pieces' opacity), another speed (other phases: where
    // the pieces stand, how strong each is), and the colour from elsewhere:
    // the layer's, the rainbow's whatever the effect, the typing speed's.
    state.wpm = 70;
    ui.set_state(state);
    let mut settings = ui.settings();
    settings.led_rgb = (0x3c, 0xd8, 0x7f);
    settings.led_speed = 85;
    for brightness in [100, 63, 9] {
        for tint_from in 0..4 {
            for effect in 0..=7 {
                settings.led_brightness = brightness;
                settings.led_tint_from = tint_from;
                settings.led_effect = effect;
                ui.apply(&settings);
                frames(&mut ui, &mut frame, &mut out, 40);
            }
        }
    }
    std::fs::File::create(&path).unwrap().write_all(&out).unwrap();
    let lit = out.chunks_exact(2).filter(|px| px[0] != 0 || px[1] != 0).count();
    println!("{} frames of the strip's box written to {path} ({} bytes, {lit} pixels not black)", out.len() / (BOX.2 * BOX.3 * 2), out.len());
}
