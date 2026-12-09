//! What the screen redraws, frame by frame, when the layer changes: the box
//! around it all and the rectangles it is made of.
//!
//!   cargo run --release --features own-ribbon,own-strip,own-backdrop,quick-sheet,wide-touch --example layer_probe -- 100
//!
//! The argument is the time between two frames in ms (33 on the PC's own
//! pace; about 100 is what the board manages while the layer's number moves).
//! With a file name after it every frame is written there, whole, to compare
//! two builds (`cmp`): with and without steady-layer they must be equal.

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

use agar_mini_ui_lab::{KeyboardState, PIXELS, Rgb565Pixel, Ui};

static NOW_MS: AtomicU64 = AtomicU64::new(0);

fn main() {
    let step: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(33);
    let keep = std::env::args().nth(2);
    let mut kept = Vec::new();
    let mut ui = Ui::new(|| NOW_MS.load(Ordering::Relaxed));
    ui.watch_redrawn();
    let mut frame = vec![Rgb565Pixel(0); PIXELS];
    let mut state = KeyboardState { layer: 1, ..Default::default() };
    ui.set_state(state);
    // The home screen at rest, its ground's picture made.
    for _ in 0..90 {
        NOW_MS.fetch_add(33, Ordering::Relaxed);
        ui.panel_level();
        ui.draw(&mut frame);
    }
    for change in 0..3 {
        state.layer = (state.layer + 1) % 4;
        ui.set_state(state);
        println!("--- layer -> {} (change {change}), a frame every {step} ms", state.layer);
        for n in 0..(1200 / step) {
            NOW_MS.fetch_add(step, Ordering::Relaxed);
            ui.panel_level();
            let around = ui.draw(&mut frame);
            if keep.is_some() {
                for px in frame.iter() {
                    kept.extend_from_slice(&px.0.to_be_bytes());
                }
            }
            let Some(around) = around else {
                continue;
            };
            let parts = ui.redrawn();
            let area: u32 = parts.iter().map(|p| p.width as u32 * p.height as u32).sum();
            let (mut top, mut bottom) = (u16::MAX, 0);
            for part in parts {
                top = top.min(part.y);
                bottom = bottom.max(part.y + part.height);
            }
            println!(
                "frame {n:2} at {:4} ms: around {}x{}+{}+{} = {} px; redrawn {} px in {} rectangles, rows {}..{}",
                (n + 1) * step,
                around.width,
                around.height,
                around.x,
                around.y,
                around.width as u32 * around.height as u32,
                area,
                parts.len(),
                top,
                bottom
            );
            // The rectangles, joined where they stand side by side on the same rows.
            let mut bands: Vec<(u16, u16, Vec<(u16, u16)>)> = Vec::new();
            for part in parts {
                match bands.iter_mut().find(|b| b.0 == part.y && b.1 == part.height) {
                    Some(band) => band.2.push((part.x, part.width)),
                    None => bands.push((part.y, part.height, vec![(part.x, part.width)])),
                }
            }
            bands.sort();
            for (y, height, mut spans) in bands {
                spans.sort();
                let spans: Vec<String> = spans.iter().map(|(x, w)| format!("{}..{}", x, x + w)).collect();
                println!("      rows {y}..{}: columns {}", y + height, spans.join(", "));
            }
        }
    }
    if let Some(path) = keep {
        std::fs::File::create(&path).unwrap().write_all(&kept).unwrap();
        println!("{} whole frames written to {path}", kept.len() / (PIXELS * 2));
    }
}
