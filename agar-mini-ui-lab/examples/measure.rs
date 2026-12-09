//! Draw the ui-lab screen on the PC through the same `Ui::draw` the firmware
//! uses; save pictures and measure what a frame costs.
//!
//!   cargo run --release --example measure -- <output directory>
//!   python3 ../agar-mini-ui/tools/raw_to_png.py <output directory>
//!
//! The times are PC times. They compare the scenes with each other and give
//! the order of magnitude after scaling; they are not RP2350 measurements.
//! The heap figures come from a 64-bit build (pointers twice as large).

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use agar_mini_ui_lab::{Dirty, HEIGHT, KeyboardState, PIXELS, Rgb565Pixel, Touch, Ui, WIDTH};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static ALLOCATED: AtomicUsize = AtomicUsize::new(0);
static LARGEST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(live, Ordering::Relaxed);
        ALLOCATED.fetch_add(layout.size(), Ordering::Relaxed);
        LARGEST.fetch_max(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

static NOW_MS: AtomicU64 = AtomicU64::new(0);

fn save(dir: &str, name: &str, buffer: &[Rgb565Pixel]) {
    let mut rgb = Vec::with_capacity(PIXELS * 3);
    for px in buffer {
        let v = px.0;
        let (r, g, b) = ((v >> 11) & 0x1F, (v >> 5) & 0x3F, v & 0x1F);
        rgb.extend_from_slice(&[(r << 3 | r >> 2) as u8, (g << 2 | g >> 4) as u8, (b << 3 | b >> 2) as u8]);
    }
    std::fs::write(format!("{dir}/{name}.rgb"), rgb).unwrap();
}

/// Draw `frames` frames 33 ms apart (the screen's own timer period).
fn run(ui: &mut Ui, buffer: &mut [Rgb565Pixel], label: &str, frames: u32) {
    let (mut drawn, mut area, mut total, mut worst) = (0u32, 0u64, 0f64, 0f64);
    let mut last: Option<Dirty> = None;
    let (mut large, mut large_total, mut large_area) = (0u32, 0f64, 0u64);
    PEAK.store(LIVE.load(Ordering::Relaxed), Ordering::Relaxed);
    ALLOCATED.store(0, Ordering::Relaxed);
    LARGEST.store(0, Ordering::Relaxed);
    let live_before = LIVE.load(Ordering::Relaxed);
    for _ in 0..frames {
        NOW_MS.fetch_add(33, Ordering::Relaxed);
        let started = Instant::now();
        let dirty = ui.draw(buffer);
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        if let Some(d) = dirty {
            drawn += 1;
            area += d.width as u64 * d.height as u64;
            total += ms;
            worst = worst.max(ms);
            last = Some(d);
            // Frames that redraw a large part of the screen (the ribbon), apart
            // from the small ones (LED strip) that share the 33 ms steps.
            if d.width as usize * d.height as usize * 5 >= PIXELS * 2 {
                large += 1;
                large_total += ms;
                large_area += d.width as u64 * d.height as u64;
            }
        }
    }
    if large > 0 && large < drawn {
        println!(
            "    of which large (>= 40 % of the screen): {large} frames, avg {:.3} ms, area {:.0}%; the other {}: avg {:.3} ms, area {:.0}%",
            large_total / large as f64,
            large_area as f64 / large as f64 / PIXELS as f64 * 100.0,
            drawn - large,
            (total - large_total) / (drawn - large) as f64,
            (area - large_area) as f64 / (drawn - large) as f64 / PIXELS as f64 * 100.0,
        );
    }
    let n = drawn.max(1) as f64;
    println!(
        "{label:<34} drawn {drawn:>3}/{frames:<3} avg {:>7.3} ms  worst {:>7.3} ms  area {:>3.0}%  \
         heap +{:>4} KiB peak, {:>5} KiB allocated/frame, largest block {:>4} KiB  last {:?}",
        total / n,
        worst,
        area as f64 / n / PIXELS as f64 * 100.0,
        (PEAK.load(Ordering::Relaxed) - live_before) / 1024,
        ALLOCATED.load(Ordering::Relaxed) as f64 / n / 1024.0,
        LARGEST.load(Ordering::Relaxed) / 1024,
        last.map(|d| (d.x, d.y, d.width, d.height)),
    );
}

fn tap(ui: &mut Ui, x: u16, y: u16) {
    ui.touch(Touch::Down { x, y });
    ui.touch(Touch::Up { x, y });
}

fn main() {
    let dir = std::env::args().nth(1).expect("output directory");
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(WIDTH * HEIGHT, PIXELS);

    let before = LIVE.load(Ordering::Relaxed);
    let mut ui = Ui::new(|| NOW_MS.load(Ordering::Relaxed));
    let mut buffer = vec![Rgb565Pixel(0); PIXELS];
    let mut state = KeyboardState { layer: 2, ..Default::default() };
    ui.set_state(state);
    ui.set_clock("10:24");
    ui.draw(&mut buffer);
    println!(
        "heap after the first frame: {} KiB live (64-bit build, frame buffer of {} KiB included)",
        (LIVE.load(Ordering::Relaxed) - before) / 1024,
        PIXELS * 2 / 1024
    );

    run(&mut ui, &mut buffer, "home, ribbon moving", 60);
    save(&dir, "1_home", &buffer);

    state.layer = 3;
    state.caps_lock = true;
    state.shift = true;
    ui.set_state(state);
    run(&mut ui, &mut buffer, "home, layer change (first 8 fr.)", 8);
    save(&dir, "2_layer_change", &buffer);

    ui.set_led_effect(4);
    run(&mut ui, &mut buffer, "home, LED off (no ribbon, no halo)", 60);
    save(&dir, "3_led_off", &buffer);
    ui.set_led_effect(0);

    ui.set_motion(false);
    run(&mut ui, &mut buffer, "home, motion off", 60);
    state.layer = 1;
    ui.set_state(state);
    run(&mut ui, &mut buffer, "motion off, layer change", 8);
    ui.encoder_turned(1);
    run(&mut ui, &mut buffer, "motion off, encoder +1", 8);
    ui.set_motion(true);

    // LED card: (301..466, 361..427).
    tap(&mut ui, 380, 390);
    run(&mut ui, &mut buffer, "LED sheet sliding in + open", 60);
    save(&dir, "4_led_sheet", &buffer);
    println!("after tapping the LED card: {:?}", ui.settings());

    // "Solid" is the second of five buttons in the sheet (y about 93+83+20+5+16).
    tap(&mut ui, 8 + 20 + 424 * 3 / 10, 93 + 83 + 20 + 5 + 16);
    run(&mut ui, &mut buffer, "LED sheet, after tapping Solid", 30);
    save(&dir, "5_led_solid", &buffer);
    println!("after tapping Solid: {:?}", ui.settings());

    ui.set_panel(1);
    run(&mut ui, &mut buffer, "trackball sheet", 30);
    save(&dir, "6_ball_sheet", &buffer);
    ui.set_panel(2);
    run(&mut ui, &mut buffer, "encoder sheet", 30);
    save(&dir, "7_encoder_sheet", &buffer);
}
