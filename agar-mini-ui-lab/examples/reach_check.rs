//! wide-touch on the PC: does a button answer a finger a little outside it,
//! and only there?
//!
//!   cargo run --release --features own-ribbon,wide-touch --example reach_check
//!   cargo run --release --features own-ribbon --example reach_check
//!
//! With the feature every line must say "as expected" (the run fails
//! otherwise). Without it the same touches are shown for comparison: those
//! outside a button then do nothing.

use std::sync::atomic::{AtomicU64, Ordering};

use agar_mini_ui_lab::{PIXELS, Rgb565Pixel, Touch, Ui};

static NOW_MS: AtomicU64 = AtomicU64::new(0);

fn frames(ui: &mut Ui, frame: &mut [Rgb565Pixel], count: u32) {
    for _ in 0..count {
        NOW_MS.fetch_add(33, Ordering::Relaxed);
        // Until this has been asked the panel counts as dark, and a touch on
        // a dark panel only wakes it.
        ui.panel_level();
        ui.draw(frame);
    }
}

fn tap(ui: &mut Ui, frame: &mut [Rgb565Pixel], x: u16, y: u16) {
    ui.touch(Touch::Down { x, y });
    frames(ui, frame, 2);
    ui.touch(Touch::Up { x, y });
    frames(ui, frame, 16);
}

fn main() {
    let mut ui = Ui::new(|| NOW_MS.load(Ordering::Relaxed));
    let mut frame = vec![Rgb565Pixel(0); PIXELS];
    frames(&mut ui, &mut frame, 10);
    let wide = cfg!(feature = "wide-touch");
    let mut wrong = 0;
    let mut say = |what: &str, got: String, with: &str, without: &str| {
        let expected = if wide { with } else { without };
        let verdict = if got == expected { "as expected" } else { "NOT as expected" };
        if got != expected {
            wrong += 1;
        }
        println!("{what}: {got} ({verdict}: {expected})");
    };

    // The BALL card is at 14..148, 361..427.
    tap(&mut ui, &mut frame, 80, 356);
    say("5 px above the BALL card -> sheet", ui.panel().to_string(), "1", "0");
    ui.set_panel(1);
    frames(&mut ui, &mut frame, 16);

    // On the trackball sheet (at 8,93): CPI presets 400, 800, 1200, 1600 at
    // 32 + i * 105, 101 wide, 285..325.
    let cpi = |ui: &Ui| ui.settings().cpi.to_string();
    tap(&mut ui, &mut frame, 290, 305);
    say("on 1200", cpi(&ui), "1200", "1200");
    tap(&mut ui, &mut frame, 131, 305);
    say("on 400, 2 px from its right edge", cpi(&ui), "400", "400");
    tap(&mut ui, &mut frame, 135, 305);
    say("in the gap between 400 and 800 -> the later one", cpi(&ui), "800", "400");
    tap(&mut ui, &mut frame, 290, 330);
    say("5 px below 1200", cpi(&ui), "1200", "400");
    tap(&mut ui, &mut frame, 400, 281);
    say("4 px above 1600", cpi(&ui), "1600", "400");
    tap(&mut ui, &mut frame, 60, 200);
    say("on the sheet where no button is", cpi(&ui), "1600", "400");

    // The close button is at 404..448, 113..157.
    tap(&mut ui, &mut frame, 426, 101);
    say("12 px above the close button -> sheet", ui.panel().to_string(), "0", "1");
    ui.set_panel(1);
    frames(&mut ui, &mut frame, 16);
    tap(&mut ui, &mut frame, 398, 170);
    say("6 px left of and 13 px below the close button -> sheet", ui.panel().to_string(), "0", "1");
    ui.set_panel(1);
    frames(&mut ui, &mut frame, 16);
    tap(&mut ui, &mut frame, 390, 135);
    say("14 px left of the close button: the sheet's head -> sheet", ui.panel().to_string(), "1", "1");

    if wrong > 0 {
        eprintln!("{wrong} not as expected");
        std::process::exit(1);
    }
}
