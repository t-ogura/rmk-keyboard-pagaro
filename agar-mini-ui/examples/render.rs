//! Render the UI on the PC, through the same `FrameSink` path the firmware
//! uses, and write each frame as raw RGB888 (480 x 480 x 3 bytes).
//!
//!   cargo run --release --example render -- <output directory>
//!   python3 tools/raw_to_png.py <output directory>
//!
//! This checks the screen's look and the line-by-line plumbing; it says
//! nothing about the panel, the PIO bus or speed on the RP2350.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use agar_mini_ui::{FrameSink, HEIGHT, KeyboardState, Touch, Ui, WIDTH};

static NOW_MS: AtomicU64 = AtomicU64::new(0);
static LEDS_ON: AtomicBool = AtomicBool::new(true);

#[derive(Default)]
struct Capture {
    rgb: Vec<u8>,
    lines: usize,
    frames: usize,
}

impl FrameSink for Capture {
    fn begin_frame(&mut self) {
        self.rgb.clear();
        self.lines = 0;
    }

    fn line(&mut self, rgb565_be: &[u8]) {
        assert_eq!(rgb565_be.len(), WIDTH * 2);
        for px in rgb565_be.chunks_exact(2) {
            let v = u16::from_be_bytes([px[0], px[1]]);
            let (r, g, b) = ((v >> 11) & 0x1F, (v >> 5) & 0x3F, v & 0x1F);
            self.rgb
                .extend_from_slice(&[(r << 3 | r >> 2) as u8, (g << 2 | g >> 4) as u8, (b << 3 | b >> 2) as u8]);
        }
        self.lines += 1;
    }

    fn end_frame(&mut self) {
        assert_eq!(self.lines, HEIGHT, "a frame must be exactly HEIGHT lines");
        self.frames += 1;
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("output directory");
    std::fs::create_dir_all(&dir).unwrap();

    let mut ui = Ui::new(|| NOW_MS.load(Ordering::Relaxed), |on| LEDS_ON.store(on, Ordering::Relaxed));
    let mut sink = Capture::default();
    let save = |ui: &mut Ui, sink: &mut Capture, name: &str| {
        let drew = ui.draw(sink);
        std::fs::write(format!("{dir}/{name}.rgb"), &sink.rgb).unwrap();
        println!("{name}: drew={drew} frames so far={} idle={:?}", sink.frames, ui.idle_time());
    };
    // Let running animations finish: draw every 16 ms for a second.
    let settle = |ui: &mut Ui, sink: &mut Capture| {
        for _ in 0..60 {
            NOW_MS.fetch_add(16, Ordering::Relaxed);
            ui.draw(sink);
        }
    };

    let mut state = KeyboardState { layer: 0, layer_count: 4, caps_lock: false, num_lock: false, wpm: 0 };
    ui.set_state(state);
    settle(&mut ui, &mut sink);
    save(&mut ui, &mut sink, "1_base");

    // Layer change: one frame in the middle of the 250 ms animation, then settled.
    state.layer = 1;
    state.caps_lock = true;
    state.wpm = 72;
    ui.set_state(state);
    ui.draw(&mut sink);
    NOW_MS.fetch_add(120, Ordering::Relaxed);
    save(&mut ui, &mut sink, "2_layer1_mid_animation");
    settle(&mut ui, &mut sink);
    save(&mut ui, &mut sink, "3_layer1_caps");

    // Touch the LED switch: third chip, centre about (384, 364).
    let before = sink.frames;
    ui.touch(Touch::Down { x: 384, y: 364 });
    ui.touch(Touch::Up { x: 384, y: 364 });
    settle(&mut ui, &mut sink);
    save(&mut ui, &mut sink, "4_after_led_touch");
    println!("LED callback says leds_on = {}", LEDS_ON.load(Ordering::Relaxed));
    println!("frames drawn for the touch: {}", sink.frames - before);

    // Nothing changes: no frame may be sent.
    let before = sink.frames;
    settle(&mut ui, &mut sink);
    println!("frames drawn while idle: {}", sink.frames - before);
}
