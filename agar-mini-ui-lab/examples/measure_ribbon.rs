//! own-ribbon on the PC: the screen without Slint's ribbon, plus the ribbon
//! of src/ribbon.rs mixed in on the way out, as the firmware does it.
//!
//!   cargo run --release --features own-ribbon --example measure_ribbon -- <output directory>
//!   python3 ../agar-mini-ui/tools/raw_to_png.py <output directory>
//!
//! PC times; they scale to the RP2350 only roughly (see README.md).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use agar_mini_ui_lab::ribbon::{COVERAGE_LEN, Ribbon, windows};
use agar_mini_ui_lab::{Dirty, HEIGHT, KeyboardState, PIXELS, Rgb565Pixel, Touch, Ui, WIDTH};

static NOW_MS: AtomicU64 = AtomicU64::new(0);

/// What the panel would show: every sent row lands here.
struct PanelImage(Vec<u8>);

impl PanelImage {
    fn save(&self, dir: &str, name: &str) {
        let mut rgb = Vec::with_capacity(PIXELS * 3);
        for px in self.0.chunks_exact(2) {
            let v = u16::from_be_bytes([px[0], px[1]]);
            let (r, g, b) = ((v >> 11) & 0x1F, (v >> 5) & 0x3F, v & 0x1F);
            rgb.extend_from_slice(&[(r << 3 | r >> 2) as u8, (g << 2 | g >> 4) as u8, (b << 3 | b >> 2) as u8]);
        }
        std::fs::write(format!("{dir}/{name}.rgb"), rgb).unwrap();
    }
}

struct Bench<'a> {
    ui: Ui,
    ribbon: Ribbon<'a>,
    frame: Vec<Rgb565Pixel>,
    panel: PanelImage,
    strands: u8,
}

impl Bench<'_> {
    /// `frames` frames `step_ms` apart, each one exactly as the firmware's loop.
    fn run(&mut self, label: &str, frames: u32, step_ms: u64) {
        let (mut sent, mut area) = (0u32, 0u64);
        let (mut t_slint, mut t_lines, mut t_rows) = (0f64, 0f64, 0f64);
        let (mut worst, mut slint_frames) = (0f64, 0u32);
        let mut last = None;
        let mut row = [0u8; WIDTH * 2];
        for _ in 0..frames {
            let now = NOW_MS.fetch_add(step_ms, Ordering::Relaxed) + step_ms;

            let t0 = Instant::now();
            let from_slint = self.ui.draw(&mut self.frame);
            let t1 = Instant::now();
            let look = self.ui.ribbon_look(now, self.strands);
            let from_ribbon = self.ribbon.update(&look);
            let t2 = Instant::now();
            let dirty = from_slint.or(from_ribbon);
            for d in windows(from_slint, from_ribbon).into_iter().flatten() {
                let (x0, x1) = (d.x as usize & !1, ((d.x + d.width - 1) as usize | 1).min(WIDTH - 1));
                let (y0, y1) = (d.y as usize & !1, ((d.y + d.height - 1) as usize | 1).min(HEIGHT - 1));
                for y in y0..=y1 {
                    let src = &self.frame[y * WIDTH + x0..=y * WIDTH + x1];
                    let out = &mut row[..src.len() * 2];
                    self.ribbon.compose_row(y, x0, src, out);
                    self.panel.0[(y * WIDTH + x0) * 2..(y * WIDTH + x1 + 1) * 2].copy_from_slice(out);
                }
                area += ((x1 - x0 + 1) * (y1 - y0 + 1)) as u64;
                last = Some(Dirty { x: x0 as u16, y: y0 as u16, width: (x1 - x0 + 1) as u16, height: (y1 - y0 + 1) as u16 });
            }
            sent += dirty.is_some() as u32;
            let t3 = Instant::now();
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
            if dirty.is_some() {
                t_slint += ms(t0, t1);
                t_lines += ms(t1, t2);
                t_rows += ms(t2, t3);
                worst = worst.max(ms(t0, t3));
                slint_frames += from_slint.is_some() as u32;
            }
        }
        let n = sent.max(1) as f64;
        println!(
            "{label:<30} sent {sent:>3}/{frames:<3} avg {:>6.3} ms (Slint {:>6.3} in {slint_frames} fr., lines {:>6.3}, rows {:>6.3})  worst {:>6.3} ms  area {:>3.0}%  last {:?}",
            (t_slint + t_lines + t_rows) / n,
            t_slint / n,
            t_lines / n,
            t_rows / n,
            worst,
            area as f64 / n / PIXELS as f64 * 100.0,
            last.map(|d| (d.x, d.y, d.width, d.height)),
        );
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("output directory");
    let strands: u8 = std::env::args().nth(2).map_or(22, |s| s.parse().expect("11 or 22"));
    let step: u64 = std::env::args().nth(3).map_or(67, |s| s.parse().expect("milliseconds per frame"));
    std::fs::create_dir_all(&dir).unwrap();

    let mut coverage = vec![0u8; COVERAGE_LEN];
    let mut bench = Bench {
        ui: Ui::new(|| NOW_MS.load(Ordering::Relaxed)),
        ribbon: Ribbon::new(&mut coverage),
        frame: vec![Rgb565Pixel(0); PIXELS],
        panel: PanelImage(vec![0; PIXELS * 2]),
        strands,
    };
    let mut state = KeyboardState { layer: 2, ..Default::default() };
    bench.ui.set_state(state);
    bench.ui.set_clock("10:24");
    println!("{strands} strands, one frame per {step} ms");

    bench.run("first frame", 1, step);
    bench.run("home, ribbon moving", 60, step);
    bench.panel.save(&dir, "1_home");

    state.layer = 3;
    bench.ui.set_state(state);
    bench.run("home, layer change", 8, step);
    bench.panel.save(&dir, "2_layer_change");

    bench.ui.set_led_effect(3);
    bench.run("home, wave effect", 30, step);
    bench.panel.save(&dir, "3_wave");
    bench.ui.set_led_effect(0);

    // LED card: (301..466, 361..427).
    bench.ui.touch(Touch::Down { x: 380, y: 390 });
    bench.ui.touch(Touch::Up { x: 380, y: 390 });
    bench.run("LED sheet sliding in", 3, 33);
    bench.panel.save(&dir, "4_led_sheet_sliding");
    bench.run("LED sheet open", 30, 33);
    bench.panel.save(&dir, "5_led_sheet");
    bench.ui.set_panel(0);
    bench.run("back home", 30, step);
    bench.panel.save(&dir, "6_back_home");
}
