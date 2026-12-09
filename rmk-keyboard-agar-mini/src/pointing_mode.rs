//! Trackball behaviour per layer: the ball scrolls while the scroll layer is
//! held and moves the cursor otherwise. Carried over from the Aerogu34
//! (~/workspace/aerogu34/rmk-keyboard-aerogu34/src/pointing_mode.rs).
//!
//! | layer | mode |
//! | --- | --- |
//! | 3 (scroll) | `Scroll`, 1/12 per axis |
//! | 4 (mouse) | whatever was already active |
//! | anything else | `Cursor`, 1:1 |
//!
//! `LayerChangeEvent` reports only the top active layer, so the auto mouse
//! layer (4, above the scroll layer) says nothing about whether layer 3 is
//! held underneath. Two measures keep the mode right, and both matter:
//! layer 4 leaves the mode alone, and the auto mouse layer is excluded while
//! layer 3 is active (main.rs, `configure_behavior`), so a definitive
//! `LayerChangeEvent(3)` always follows.
//!
//! The axes arrive here already turned for this board's sensor mounting
//! (main.rs, `PointingProcessorConfig`). Wheel direction: reported the
//! wrong way round on the board 2026-12-07 and turned round then; the pan
//! direction has not been reported either way.

use core::sync::atomic::{AtomicBool, AtomicU16, Ordering};

use rmk::event::{LayerChangeEvent, PointingProcessorEvent, PointingSetCpiEvent, publish_event};
use rmk::input_device::pointing::{CursorConfig, PointingMode, ScrollAxis, ScrollConfig};
use rmk::macros::processor;

use crate::keymap::{LAYER_MOUSE, LAYER_SCROLL};

/// The trackball's device id (main.rs, `PointingDevice::with_report_hz(0, ..)`).
const TRACKBALL_ID: u8 = 0;

// What the screen's Trackball sheet is set to: written by the screen (core
// 1), read here. Without that screen these stay at its defaults, which are
// also what the sensor is started with (main.rs: 800 CPI, no inversion).
static CPI: AtomicU16 = AtomicU16::new(800);
static BALL_SCROLLS: AtomicBool = AtomicBool::new(false);
static INVERT_Y: AtomicBool = AtomicBool::new(false);

#[allow(dead_code)] // only the ui-lab screen sets them
pub fn set_preferences(cpi: u16, ball_scrolls: bool, invert_y: bool) {
    CPI.store(cpi, Ordering::Relaxed);
    BALL_SCROLLS.store(ball_scrolls, Ordering::Relaxed);
    INVERT_Y.store(invert_y, Ordering::Relaxed);
}

fn cursor_mode(invert_y: bool) -> PointingMode {
    PointingMode::Cursor(CursorConfig {
        multiplier_x: 1,
        multiplier_y: 1,
        divisor_x: 1,
        divisor_y: 1,
        invert_x: false,
        invert_y,
    })
}

/// 1/12 is the Aerogu34 / Cornix TB setting. The remainder is accumulated
/// between samples, so slow movement still scrolls.
fn scroll_mode(invert_y: bool) -> PointingMode {
    PointingMode::Scroll(ScrollConfig {
        // Sensor X -> pan, sensor Y -> wheel. RMK sends cursor-down as
        // wheel-down unless `invert` is set; on the board that was the
        // wrong way round (2026-12-07), so the wheel is inverted unless
        // the screen's "Invert Y" asks for the opposite. Pan: not checked.
        pan: ScrollAxis {
            multiplier: 1,
            divisor: 12,
            invert: false,
        },
        wheel: ScrollAxis {
            multiplier: 1,
            divisor: 12,
            invert: !invert_y,
        },
    })
}

/// Re-announces the active mode every 200 ms, as well as on layer changes.
///
/// The mode is state held by another task, reached only by a published event
/// that nothing acknowledges, and `PointingProcessor` serves motion before
/// mode events. Repeating it turns a wrong mode that persists into one that
/// corrects itself; setting the current mode again changes nothing.
///
/// The screen's settings are picked up on the same 200 ms: the ball scrolls
/// on every layer when the screen says "Scroll", "Invert Y" turns the
/// cursor's and the wheel's direction round, and a new CPI goes to the sensor.
#[processor(subscribe = [LayerChangeEvent], poll_interval = 200)]
pub struct PointingModeController {
    /// The scroll layer is held.
    scroll_layer: bool,
    mode: PointingMode,
    /// The CPI the sensor was last told; 0 = not yet.
    cpi: u16,
}

impl PointingModeController {
    pub fn new() -> Self {
        Self {
            scroll_layer: false,
            mode: cursor_mode(false),
            cpi: 0,
        }
    }

    fn wanted(&self) -> PointingMode {
        let invert_y = INVERT_Y.load(Ordering::Relaxed);
        if self.scroll_layer || BALL_SCROLLS.load(Ordering::Relaxed) {
            scroll_mode(invert_y)
        } else {
            cursor_mode(invert_y)
        }
    }

    fn publish(&self) {
        publish_event(PointingProcessorEvent {
            device_id: TRACKBALL_ID,
            mode: self.mode,
        });
    }

    async fn on_layer_change_event(&mut self, event: LayerChangeEvent) {
        match event.0 {
            LAYER_SCROLL => self.scroll_layer = true,
            // Says nothing about the scroll layer underneath: see above.
            LAYER_MOUSE => return,
            _ => self.scroll_layer = false,
        }
        let mode = self.wanted();
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.publish();
    }

    async fn poll(&mut self) {
        self.mode = self.wanted();
        self.publish();
        let cpi = CPI.load(Ordering::Relaxed);
        if cpi != self.cpi {
            self.cpi = cpi;
            publish_event(PointingSetCpiEvent {
                device_id: TRACKBALL_ID,
                cpi,
            });
        }
    }
}
