//! Trackball behaviour per layer: the ball scrolls while the scroll layer is
//! held and moves the cursor otherwise. Carried over from the Aerogu34
//! (~/workspace/aerogu34/rmk-keyboard-aerogu34/src/pointing_mode.rs).
//!
//! | layer | mode |
//! | --- | --- |
//! | the scroll layer (3 at first) | `Scroll`, the screen's scroll speed |
//! | the mouse layer (4 at first) | whatever was already active |
//! | anything else | `Cursor`, 1:1 (1/4 while a Precise key is held) |
//!
//! Which layers those are: the screen's Display sheet, Layers tab (there
//! may be no scroll layer at all); without that screen, the keymap's.
//!
//! The scroll speed (1/24 .. 1/6, 1/12 at first), sideways scrolling and
//! "Scroll" on every layer come from the screen's Trackball sheet. A
//! Scroll hold key from Vial's User tab scrolls on any layer (`user_key`).
//!
//! `LayerChangeEvent` reports only the top active layer, so the auto mouse
//! layer, when above the scroll layer, says nothing about whether the
//! scroll layer is held underneath. Two measures keep the mode right, and
//! both matter: the mouse layer leaves the mode alone, and the auto mouse
//! layer is excluded while the scroll layer is active (main.rs,
//! `configure_behavior`; the screen moves the exclusion with the scroll
//! layer), so a definitive `LayerChangeEvent` of the scroll layer always
//! follows.
//!
//! The axes arrive here already turned for this board's sensor mounting
//! (main.rs, `PointingProcessorConfig`). Wheel direction: reported the
//! wrong way round on the board 2026-12-07 and turned round then; the pan
//! direction has not been reported either way.

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, Ordering};

use rmk::event::{ActionEvent, LayerChangeEvent, PointingProcessorEvent, PointingSetCpiEvent, publish_event};
use rmk::input_device::pointing::{CursorConfig, PointingMode, ScrollAxis, ScrollConfig};
use rmk::macros::processor;
use rmk::types::action::Action;

use crate::keymap::{LAYER_MOUSE, LAYER_SCROLL};

/// The trackball's device id (main.rs, `PointingDevice::with_report_hz(0, ..)`).
const TRACKBALL_ID: u8 = 0;

// What the screen's Trackball sheet is set to: written by the screen (core
// 1), read here. Without that screen these stay at its defaults, which are
// also what the sensor is started with (main.rs: 800 CPI, no inversion).
static CPI: AtomicU16 = AtomicU16::new(800);
static BALL_SCROLLS: AtomicBool = AtomicBool::new(false);
static INVERT_Y: AtomicBool = AtomicBool::new(false);
/// Sensor counts per scroll step: the screen's scroll speed (12 = speed 3).
static SCROLL_DIVISOR: AtomicU8 = AtomicU8::new(12);
/// The ball scrolls sideways as well.
static PAN: AtomicBool = AtomicBool::new(true);
/// The scroll layer ([`NO_LAYER`]: none) and the mouse layer: the screen's
/// Layers tab.
static SCROLL_LAYER: AtomicU8 = AtomicU8::new(LAYER_SCROLL);
static MOUSE_LAYER: AtomicU8 = AtomicU8::new(LAYER_MOUSE);
const NO_LAYER: u8 = u8::MAX;

#[allow(dead_code)] // only the ui-lab screen sets them
pub fn set_preferences(cpi: u16, ball_scrolls: bool, invert_y: bool, scroll_divisor: u8, pan: bool) {
    CPI.store(cpi, Ordering::Relaxed);
    BALL_SCROLLS.store(ball_scrolls, Ordering::Relaxed);
    INVERT_Y.store(invert_y, Ordering::Relaxed);
    SCROLL_DIVISOR.store(scroll_divisor.max(1), Ordering::Relaxed);
    PAN.store(pan, Ordering::Relaxed);
}

/// The scroll layer (`None`: the ball scrolls on no layer of its own) and
/// the mouse layer. Taken within 200 ms, also while a layer is up.
#[allow(dead_code)] // only the ui-lab screen sets them
pub fn set_layers(scroll: Option<u8>, mouse: u8) {
    SCROLL_LAYER.store(scroll.unwrap_or(NO_LAYER), Ordering::Relaxed);
    MOUSE_LAYER.store(mouse, Ordering::Relaxed);
}

/// Vial's User keys for the trackball, by number (User 0 = 0x7E00). Their
/// names are in vial.json, `customKeycodes`, in this order.
pub mod user_key {
    /// The ball scrolls while this key is held.
    pub const SCROLL_HOLD: u8 = 0;
    /// The screen's Pointer / Scroll.
    pub const SCROLL_TOGGLE: u8 = 1;
    /// The next CPI preset down / up (`agar_mini_ui_lab::cpi_step`).
    pub const CPI_DOWN: u8 = 2;
    pub const CPI_UP: u8 = 3;
    /// The cursor moves at a quarter of its speed while this key is held.
    pub const PRECISION_HOLD: u8 = 4;
    /// The screen's mouse layer switch.
    pub const AUTO_MOUSE_TOGGLE: u8 = 5;
}

/// The cursor's speed while a Precise key is held, as a divisor.
const PRECISION_DIVISOR: u8 = 4;

fn cursor_mode(invert_y: bool, precise: bool) -> PointingMode {
    let divisor = if precise { PRECISION_DIVISOR } else { 1 };
    PointingMode::Cursor(CursorConfig {
        multiplier_x: 1,
        multiplier_y: 1,
        divisor_x: divisor,
        divisor_y: divisor,
        invert_x: false,
        invert_y,
    })
}

/// `divisor`: sensor counts per scroll step, from the screen's scroll speed
/// (12, speed 3, is the Aerogu34 / Cornix TB setting). The remainder is
/// accumulated between samples, so slow movement still scrolls. Without
/// `pan` the ball scrolls up and down only.
fn scroll_mode(invert_y: bool, divisor: u8, pan: bool) -> PointingMode {
    PointingMode::Scroll(ScrollConfig {
        // Sensor X -> pan, sensor Y -> wheel. RMK sends cursor-down as
        // wheel-down unless `invert` is set; on the board that was the
        // wrong way round (2026-12-07), so the wheel is inverted unless
        // the screen's "Invert Y" asks for the opposite. Pan was the wrong
        // way round as well (2026-12-14, the user: "スクロールの左右が逆"),
        // so it is inverted too; nothing on the screen turns it back.
        pan: ScrollAxis {
            multiplier: 1,
            // 0 turns the axis off.
            divisor: if pan { divisor } else { 0 },
            invert: true,
        },
        wheel: ScrollAxis {
            multiplier: 1,
            divisor,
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
///
/// It also answers the trackball's User keys (`user_key`): the two hold keys
/// here at once, the others by way of the screen, which owns those settings.
#[processor(subscribe = [LayerChangeEvent, ActionEvent], poll_interval = 200)]
pub struct PointingModeController {
    /// The top layer, as last reported.
    top: u8,
    /// The scroll layer is held.
    scroll_layer: bool,
    /// A Scroll hold key is held.
    scroll_held: bool,
    /// A Precise hold key is held.
    precise: bool,
    mode: PointingMode,
    /// The CPI the sensor was last told; 0 = not yet.
    cpi: u16,
}

impl PointingModeController {
    pub fn new() -> Self {
        Self {
            top: 0,
            scroll_layer: false,
            scroll_held: false,
            precise: false,
            mode: cursor_mode(false, false),
            cpi: 0,
        }
    }

    fn wanted(&self) -> PointingMode {
        let invert_y = INVERT_Y.load(Ordering::Relaxed);
        if self.scroll_layer || self.scroll_held || BALL_SCROLLS.load(Ordering::Relaxed) {
            scroll_mode(invert_y, SCROLL_DIVISOR.load(Ordering::Relaxed), PAN.load(Ordering::Relaxed))
        } else {
            cursor_mode(invert_y, self.precise)
        }
    }

    fn publish(&self) {
        publish_event(PointingProcessorEvent {
            device_id: TRACKBALL_ID,
            mode: self.mode,
        });
    }

    /// Whether the scroll layer is up, from the top layer. The mouse layer on
    /// top says nothing about the scroll layer underneath (see above): then
    /// it stays as it was.
    fn follow_top(&mut self) {
        if self.top != MOUSE_LAYER.load(Ordering::Relaxed) {
            self.scroll_layer = self.top == SCROLL_LAYER.load(Ordering::Relaxed);
        }
    }

    async fn on_layer_change_event(&mut self, event: LayerChangeEvent) {
        self.top = event.0;
        if self.top == MOUSE_LAYER.load(Ordering::Relaxed) {
            return;
        }
        self.follow_top();
        let mode = self.wanted();
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.publish();
    }

    async fn on_action_event(&mut self, event: ActionEvent) {
        let Action::User(id) = event.action else {
            return;
        };
        let pressed = event.keyboard_event.pressed;
        match id {
            user_key::SCROLL_HOLD => self.scroll_held = pressed,
            user_key::PRECISION_HOLD => self.precise = pressed,
            user_key::SCROLL_TOGGLE | user_key::CPI_DOWN | user_key::CPI_UP | user_key::AUTO_MOUSE_TOGGLE => {
                if pressed {
                    setting_key(id);
                }
                return;
            }
            _ => return,
        }
        let mode = self.wanted();
        if mode != self.mode {
            self.mode = mode;
            self.publish();
        }
    }

    async fn poll(&mut self) {
        // The screen may have moved the scroll layer.
        self.follow_top();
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

/// A key that changes one of the screen's settings: the screen (core 1) owns
/// them, shows them and stores them, so the key goes to it, and the new value
/// comes back here through `set_preferences`.
#[cfg(feature = "display-ui-lab")]
fn setting_key(id: u8) {
    crate::screen_state::setting_key(id);
}

/// Without the ui-lab screen nothing keeps those settings: the keys do nothing.
#[cfg(not(feature = "display-ui-lab"))]
fn setting_key(_id: u8) {}
