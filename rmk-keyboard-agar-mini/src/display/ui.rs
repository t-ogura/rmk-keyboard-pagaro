//! The Slint status screen on core 1: heap, pixel output, touch, pacing.
//! The screen itself is the `agar-mini-ui` crate (`ui/main.slint` there).
//!
//! NOT RUN ON HARDWARE. Unknowns that only the board can answer: the frame
//! time, how much heap and stack Slint really uses, and how the CST9220
//! reports a lifted finger.

use core::mem::MaybeUninit;
use core::sync::atomic::Ordering;

use agar_mini_ui::{FrameSink, Touch, Ui};
use embassy_futures::block_on;
use embassy_futures::select::{Either3, select3};
use embassy_time::{Duration, Instant, Timer};
use embedded_alloc::LlffHeap;

use super::{Panel, TouchPanel, co5300, cst9220};
use crate::screen_state;

/// Slint allocates its element tree, property bindings and text here. RMK
/// itself does not allocate. 256 KiB of the 520 KiB internal RAM is a first
/// value (Slint's own Pico 2 example reserves 400 KiB for a larger demo).
const HEAP_SIZE: usize = 256 * 1024;

#[global_allocator]
static HEAP: LlffHeap = LlffHeap::empty();

fn init_heap() {
    static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];
    // SAFETY: called once, before the first allocation; HEAP_MEM is used by
    // nothing else.
    unsafe { HEAP.init(&raw mut HEAP_MEM as usize, HEAP_SIZE) }
}

/// Slint renders one line at a time and hands it over synchronously, so each
/// line is pushed out by DMA and waited for on the spot. Core 1 does nothing
/// else during a frame; the keyboard is on core 0 and is not affected.
struct PanelSink<'a>(&'a mut Panel);

impl FrameSink for PanelSink<'_> {
    fn begin_frame(&mut self) {
        block_on(async {
            self.0.set_window(0, 0, co5300::WIDTH - 1, co5300::HEIGHT - 1).await;
            self.0.begin_pixels().await;
        });
    }

    fn line(&mut self, rgb565_be: &[u8]) {
        block_on(self.0.pixels(rgb565_be));
    }

    fn end_frame(&mut self) {
        block_on(self.0.end_pixels());
    }
}

/// While an animation runs: at most one frame per 16 ms (the frame itself
/// takes longer than that until the bus clock is raised).
const ANIMATION_TICK: Duration = Duration::from_millis(16);
/// While a finger is down the controller is polled, in case it does not
/// raise INT again for a release.
const TOUCH_POLL: Duration = Duration::from_millis(20);
/// Upper bound on sleeping with nothing to do.
const IDLE_MAX: Duration = Duration::from_secs(1);

pub async fn run(mut panel: Panel, mut touch: TouchPanel) -> ! {
    init_heap();
    // Marks in the log, each given time to leave over USB: the first run on
    // the board (2026-12-06) stopped somewhere here without a word.
    info!("ui: heap ready; core 1 stack used so far {:?} (used, size)", super::core1_stack_used());
    Timer::after_millis(300).await;
    let mut ui = Ui::new(
        || Instant::now().as_millis(),
        |on| crate::led::KEY_LEDS_ON.store(on, Ordering::Relaxed),
    );
    ui.set_leds_on(crate::led::KEY_LEDS_ON.load(Ordering::Relaxed));
    info!(
        "ui: started, heap used {} of {} bytes, core 1 stack {:?}",
        HEAP.used(),
        HEAP_SIZE,
        super::core1_stack_used()
    );
    Timer::after_millis(300).await;
    let mut first_frame = true;

    let mut finger: Option<(u16, u16)> = None;
    loop {
        ui.set_state(screen_state::snapshot());
        let started = Instant::now();
        if ui.draw(&mut PanelSink(&mut panel)) {
            debug!("ui: frame in {} ms, heap used {}", started.elapsed().as_millis(), HEAP.used());
            if first_frame {
                first_frame = false;
                info!(
                    "ui: first frame drawn in {} ms, heap used {}, core 1 stack {:?}",
                    started.elapsed().as_millis(),
                    HEAP.used(),
                    super::core1_stack_used()
                );
            }
        }

        let mut sleep = match ui.idle_time() {
            Some(d) if d.is_zero() => ANIMATION_TICK,
            Some(d) => Duration::from_millis(d.as_millis() as u64).min(IDLE_MAX),
            None => IDLE_MAX,
        };
        if finger.is_some() {
            sleep = sleep.min(TOUCH_POLL);
        }

        let touched = matches!(
            select3(Timer::after(sleep), screen_state::CHANGED.wait(), touch.wait_for_touch()).await,
            Either3::Third(())
        );
        if touched || finger.is_some() {
            // (A read that fails is logged and dealt with by the driver.)
            let point = touch.read_raw().await.as_ref().and_then(cst9220::parse);
            match (point, finger) {
                (Some(p), None) => ui.touch(Touch::Down { x: p.x, y: p.y }),
                (Some(p), Some(_)) => ui.touch(Touch::Move { x: p.x, y: p.y }),
                (None, Some((x, y))) => ui.touch(Touch::Up { x, y }),
                (None, None) => {}
            }
            finger = point.map(|p| (p.x, p.y));
            // If INT stays low without a report, do not spin on the bus.
            Timer::after_millis(5).await;
        }
    }
}
