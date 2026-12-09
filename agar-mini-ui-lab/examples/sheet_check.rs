//! quick-sheet on the PC: with what a sheet hides left undrawn, does the
//! screen come out as the screen that draws everything?
//!
//!   cargo run --release --features own-ribbon,own-backdrop --example sheet_check -- /tmp/sheet_screen.bin
//!   cargo run --release --features own-ribbon,own-backdrop,quick-sheet --example sheet_check -- /tmp/sheet_quick.bin
//!   cmp /tmp/sheet_screen.bin /tmp/sheet_quick.bin
//!
//! Both runs go through the same touches and changes, 33 ms a frame: every
//! sheet opened from its card and closed in every way there is, things
//! pressed and pulled on it, the sheet pulled down a little and let go, layer
//! and lock keys changing behind it, in both cases. The whole frame buffer is
//! written wherever the two must agree: once the screen has come to rest
//! (not while a sheet slides or is pulled by its head: with quick-sheet it
//! does not move then). Next to it a file `<output>.open` says for each
//! frame whether a sheet is open in it.
//!
//! The frames must be equal, with one exception that is meant: with
//! quick-sheet the lights behind an open sheet stay as they were when the
//! look of the lights is changed on the sheet (the picture of the ground is
//! not redrawn under a sheet), until a second after the sheet has gone. So
//! in frames with a sheet open only the sheet itself is compared (its box
//! without the four corners, which lie on the ground), and after every
//! closing the run waits for that second before it keeps a frame.

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

use agar_mini_ui_lab::{KeyboardState, PIXELS, Rgb565Pixel, Touch, Ui, WIDTH};

static NOW_MS: AtomicU64 = AtomicU64::new(0);

struct Run {
    ui: Ui,
    frame: Vec<Rgb565Pixel>,
    out: Vec<u8>,
    /// For each frame kept: a sheet is open in it (1) or not (0).
    open: Vec<u8>,
    /// Frames kept in which the LED sheet's strip was laid over the frame
    /// buffer's rows (own-strip with quick-sheet; none otherwise).
    laid_over: u32,
}

impl Run {
    /// Draw `count` frames; keep them all.
    fn keep(&mut self, count: u32) {
        for _ in 0..count {
            NOW_MS.fetch_add(33, Ordering::Relaxed);
            // As the firmware does every pass; until then the panel counts as
            // dark, and a touch on a dark panel only wakes it.
            self.ui.panel_level();
            self.ui.draw(&mut self.frame);
            // With own-strip and quick-sheet the LED sheet's preview strip is
            // not in the frame buffer: it is laid over the rows as they go
            // out to the panel. Here too, so that the frames are what the
            // panel shows.
            #[cfg(feature = "own-strip")]
            self.ui.update_sheet_strip();
            #[cfg_attr(not(feature = "own-strip"), allow(unused_mut))]
            let mut laid_over = false;
            for (y, row) in self.frame.chunks_exact(WIDTH).enumerate() {
                let from = self.out.len();
                for px in row {
                    self.out.extend_from_slice(&px.0.to_be_bytes());
                }
                #[cfg(feature = "own-strip")]
                {
                    self.ui.sheet_strip_over_row(y, 0, &mut self.out[from..]);
                    laid_over |= row.iter().zip(self.out[from..].chunks_exact(2)).any(|(px, bytes)| px.0.to_be_bytes() != *bytes);
                }
                #[cfg(not(feature = "own-strip"))]
                let _ = (y, from);
            }
            self.laid_over += laid_over as u32;
            self.open.push((self.ui.panel() != 0) as u8);
        }
    }

    /// Let a slide finish (360 ms; the pictures of own-backdrop take their
    /// second, too, where `frames` is large), then keep two frames.
    fn rest(&mut self, frames: u32) {
        for _ in 0..frames {
            NOW_MS.fetch_add(33, Ordering::Relaxed);
            // As the firmware does every pass; until then the panel counts as
            // dark, and a touch on a dark panel only wakes it.
            self.ui.panel_level();
            self.ui.draw(&mut self.frame);
        }
        self.keep(2);
    }

    fn tap(&mut self, x: u16, y: u16) {
        self.ui.touch(Touch::Down { x, y });
        // The pressed look is the same in both; the slide has not begun.
        self.keep(1);
        self.ui.touch(Touch::Up { x, y });
        self.rest(14);
    }

    /// A tap that closes the sheet. Frames are kept again only when the
    /// picture of the ground has caught up with the lights (a second after
    /// the sheet has gone, with quick-sheet: see the top of this file).
    fn close(&mut self, x: u16, y: u16) {
        self.ui.touch(Touch::Down { x, y });
        self.keep(1);
        self.ui.touch(Touch::Up { x, y });
        self.rest(45);
    }

    /// Draw `count` frames and keep none.
    fn skip(&mut self, count: u32) {
        for _ in 0..count {
            NOW_MS.fetch_add(33, Ordering::Relaxed);
            self.ui.panel_level();
            self.ui.draw(&mut self.frame);
        }
    }

    /// A finger from one place to another, in steps. `keep`: every frame
    /// on the way is kept; not for a pull at the sheet's head, where the
    /// screen moves the sheet and quick-sheet does not.
    fn pull(&mut self, from: (u16, u16), to: (u16, u16), keep: bool) {
        self.ui.touch(Touch::Down { x: from.0, y: from.1 });
        self.keep(1);
        for step in 1..=6i32 {
            let at = |a: u16, b: u16| (a as i32 + (b as i32 - a as i32) * step / 6) as u16;
            self.ui.touch(Touch::Move { x: at(from.0, to.0), y: at(from.1, to.1) });
            if keep {
                self.keep(1);
            } else {
                self.skip(1);
            }
        }
        self.ui.touch(Touch::Up { x: to.0, y: to.1 });
        // (A pull at the sheet's head may have closed it: see `close`.)
        self.rest(if keep { 14 } else { 45 });
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("output file");
    let mut run = Run {
        ui: Ui::new(|| NOW_MS.load(Ordering::Relaxed)),
        frame: vec![Rgb565Pixel(0); PIXELS],
        out: Vec::new(),
        open: Vec::new(),
        laid_over: 0,
    };
    let mut state = KeyboardState { layer: 1, ..Default::default() };
    run.ui.set_state(state);

    // The cards: BALL 14..148, DISPLAY 156..293, LED 301..466, all 361..427.
    const CARDS: [(u16, u16); 3] = [(80, 395), (224, 395), (380, 390)];
    // The sheet's close button: 404..448, 113..157.
    const CLOSE: (u16, u16) = (426, 135);

    for theme in 0..2 {
        run.ui.set_theme(theme);
        run.rest(40);
        for (index, card) in CARDS.into_iter().enumerate() {
            // (The touches below reach "Clear pink" on the display sheet.)
            run.ui.set_theme(theme);
            run.rest(40);
            // Opened, closed with the button.
            run.tap(card.0, card.1);
            run.close(CLOSE.0, CLOSE.1);
            // Opened again; things pressed all over the sheet (chips, toggles,
            // the ends of sliders: whatever is there on this sheet).
            run.tap(card.0, card.1);
            for (x, y) in [(60, 300), (240, 255), (400, 300), (130, 370), (350, 420), (240, 215), (420, 200), (90, 180)] {
                run.tap(x, y);
            }
            // A slider or whatever lies there, pulled along.
            run.pull((60, 245), (380, 250), true);
            run.pull((380, 325), (120, 320), true);
            // Behind the sheet: another layer, lock and modifier keys.
            state.layer = (state.layer + 1) % 4;
            state.wpm = 30 + 25 * index as u16;
            state.caps_lock = index != 1;
            state.shift = index == 1;
            state.gui = index == 2;
            run.ui.set_state(state);
            run.rest(14);
            // The sheet pulled down a little by its head and let go: it stays.
            run.pull((150, 120), (150, 160), false);
            // A touch behind the sheet (the top bar) closes it.
            run.close(240, 40);
            // Opened once more and pulled down far: it closes.
            run.tap(card.0, card.1);
            run.pull((150, 120), (150, 300), false);
            // And the same again with the layer changing while it is open
            // and while it is being pulled.
            run.tap(card.0, card.1);
            run.ui.touch(Touch::Down { x: 150, y: 120 });
            run.keep(1);
            run.ui.touch(Touch::Move { x: 150, y: 150 });
            run.skip(1);
            state.layer = (state.layer + 1) % 4;
            run.ui.set_state(state);
            run.skip(16);
            run.ui.touch(Touch::Up { x: 150, y: 150 });
            run.rest(14);
            run.close(CLOSE.0, CLOSE.1);
        }
        // Home again, long enough for a picture of the ground.
        run.rest(40);
    }
    std::fs::File::create(&path).unwrap().write_all(&run.out).unwrap();
    std::fs::write(format!("{path}.open"), &run.open).unwrap();
    println!(
        "{} whole frames written to {path}; the LED sheet's strip laid over the frame buffer in {} of them",
        run.out.len() / (PIXELS * 2),
        run.laid_over
    );
}
