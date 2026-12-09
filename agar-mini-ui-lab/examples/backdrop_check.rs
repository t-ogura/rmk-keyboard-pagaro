//! own-backdrop on the PC: does the screen with its ground baked into a
//! picture come out as the screen that draws its ground itself?
//!
//!   cargo run --release --features own-ribbon --example backdrop_check -- /tmp/ground_screen.bin
//!   cargo run --release --features own-ribbon,own-backdrop --example backdrop_check -- /tmp/ground_baked.bin
//!   cmp /tmp/ground_screen.bin /tmp/ground_baked.bin
//!
//! Both runs go through the same frames — both cases, LED effects with and
//! without the lights, the palettes, brightness steps, a colour that follows
//! the layer and the typing speed, layer changes, a sheet sliding in and out —
//! and write the whole frame buffer after each. The files must be equal.

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

use agar_mini_ui_lab::{KeyboardState, PIXELS, Rgb565Pixel, Touch, Ui};

static NOW_MS: AtomicU64 = AtomicU64::new(0);

fn frames(ui: &mut Ui, frame: &mut [Rgb565Pixel], out: &mut Vec<u8>, count: u32) {
    for _ in 0..count {
        NOW_MS.fetch_add(33, Ordering::Relaxed);
        // As the firmware does every pass; until then the panel counts as
        // dark, and a touch on a dark panel only wakes it.
        ui.panel_level();
        ui.draw(frame);
        for px in frame.iter() {
            out.extend_from_slice(&px.0.to_be_bytes());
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
        // Long enough (33 ms a frame) for own-backdrop to draw its picture,
        // here and wherever a look is left alone for a while below.
        frames(&mut ui, &mut frame, &mut out, 36);
        for effect in [0, 1, 4, 3, 7] {
            ui.set_led_effect(effect);
            frames(&mut ui, &mut frame, &mut out, 2);
        }
        ui.set_led_effect(0);
        for palette in 0..6 {
            ui.set_palette(palette);
            frames(&mut ui, &mut frame, &mut out, 1);
        }
        // Brightness, and a colour of its own instead of the rainbow's.
        ui.set_led_effect(1);
        for brightness in [100, 55, 5, 0, 70] {
            let mut settings = ui.settings();
            settings.led_brightness = brightness;
            settings.led_rgb = (40 + brightness, 200, 255 - brightness);
            ui.apply(&settings);
            frames(&mut ui, &mut frame, &mut out, 1);
        }
        // The colour follows the layer, then the typing speed.
        for tint_from in [1, 3, 0] {
            let mut settings = ui.settings();
            settings.led_tint_from = tint_from;
            ui.apply(&settings);
            // Twice round the layers: the second time their pictures exist.
            for step in 0..8 {
                state.layer = (state.layer + 1) % 4;
                state.wpm = 40 * (step % 3);
                ui.set_state(state);
                frames(&mut ui, &mut frame, &mut out, if tint_from == 1 { 34 } else { 3 });
            }
        }
        ui.set_led_effect(0);
        // The LED card (301..466, 361..427): its sheet slides in, and out again.
        ui.touch(Touch::Down { x: 380, y: 390 });
        ui.touch(Touch::Up { x: 380, y: 390 });
        frames(&mut ui, &mut frame, &mut out, 6);
        ui.set_panel(0);
        frames(&mut ui, &mut frame, &mut out, 40);
    }
    std::fs::File::create(&path).unwrap().write_all(&out).unwrap();
    println!("{} whole frames written to {path}", out.len() / (PIXELS * 2));
}
