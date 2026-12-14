//! Keyboard state for the screen: written on core 0 by an RMK processor,
//! read on core 1 by the UI loop. Plain atomics plus one wake-up signal, so
//! neither side ever waits for the other.

use core::sync::atomic::{AtomicBool, AtomicI16, AtomicU8, Ordering};

#[cfg(feature = "display-ui")]
use agar_mini_ui::KeyboardState;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use rmk::event::{
    Axis, KeyboardEvent, KeyboardEventSource, LayerChangeEvent, LedIndicatorEvent, ModifierEvent, PointingEvent,
    WpmUpdateEvent,
};
use rmk::input_device::rotary_encoder::Direction;
use rmk::macros::processor;

static LAYER: AtomicU8 = AtomicU8::new(0);
static CAPS_LOCK: AtomicBool = AtomicBool::new(false);
static NUM_LOCK: AtomicBool = AtomicBool::new(false);
/// The kb_bridge host, 1..=4, or 0 = none. A kb_bridge with the host-info
/// patch (handoff docs/kb_bridge_host_keys_design.md, blockers N-116) puts it
/// in the top three bits of the LED output report: bit 7 = 1 "from kb_bridge",
/// bits 6..5 = host - 1. A PC always sends 0 there. RMK keeps those bits
/// (`LedIndicator::_reserved`), so they arrive here with the lock LEDs.
/// Back to 0 when a report without bit 7 comes; unplugging also clears it
/// (the keyboard is powered from the cable).
static BRIDGE_HOST: AtomicU8 = AtomicU8::new(0);
/// The BLE state of that host, from bits 4..3 of the same report (only when
/// bit 7 is set; there those bits are not Compose / Kana): 0 not registered,
/// 1 registered and waiting for the computer, 2 connected but no input yet,
/// 3 input works.
static BRIDGE_STATE: AtomicU8 = AtomicU8::new(0);

/// Held modifiers, in HID order: bit 0 LCtrl, 1 LShift, 2 LAlt, 3 LGui, 4..=7 the right ones.
static MODIFIERS: AtomicU8 = AtomicU8::new(0);

/// What the hands did since the screen last asked: clicks of the two encoders
/// (clockwise positive), trackball counts, and whether any key went down.
/// Added up here on core 0, taken by the UI loop on core 1.
static ENCODER_LEFT: AtomicI16 = AtomicI16::new(0);
static ENCODER_CENTER: AtomicI16 = AtomicI16::new(0);
static BALL_X: AtomicI16 = AtomicI16::new(0);
static BALL_Y: AtomicI16 = AtomicI16::new(0);
static KEY_PRESSED: AtomicBool = AtomicBool::new(false);
/// Keys from Vial's User tab that change the screen's settings
/// (`pointing_mode::user_key`): CPI steps (up positive) and how often each
/// switch was pressed. The screen owns those settings, so it applies them.
static CPI_KEYS: AtomicI16 = AtomicI16::new(0);
static SCROLL_TOGGLES: AtomicI16 = AtomicI16::new(0);
static AUTO_MOUSE_TOGGLES: AtomicI16 = AtomicI16::new(0);
/// Set by the UI loop while the panel is dimmed or off: only then do keys and
/// the trackball wake it at once. Otherwise it picks them up on its next
/// frame, which keeps a rolling ball from making it redraw 125 times a second.
static SCREEN_RESTING: AtomicBool = AtomicBool::new(false);

/// The encoder ids given in main.rs.
const ENCODER_LEFT_ID: u8 = 0;

#[allow(dead_code)] // the `display-ui` screen does not use it
#[derive(Default)]
pub struct Input {
    pub encoder_left: i16,
    pub encoder_center: i16,
    pub ball: (i16, i16),
    pub key_pressed: bool,
    pub cpi_keys: i16,
    pub scroll_toggles: i16,
    pub auto_mouse_toggles: i16,
}

/// Everything since the last call.
#[allow(dead_code)]
pub fn take_input() -> Input {
    Input {
        encoder_left: ENCODER_LEFT.swap(0, Ordering::Relaxed),
        encoder_center: ENCODER_CENTER.swap(0, Ordering::Relaxed),
        ball: (BALL_X.swap(0, Ordering::Relaxed), BALL_Y.swap(0, Ordering::Relaxed)),
        key_pressed: KEY_PRESSED.swap(false, Ordering::Relaxed),
        cpi_keys: CPI_KEYS.swap(0, Ordering::Relaxed),
        scroll_toggles: SCROLL_TOGGLES.swap(0, Ordering::Relaxed),
        auto_mouse_toggles: AUTO_MOUSE_TOGGLES.swap(0, Ordering::Relaxed),
    }
}

/// A key that changes one of the screen's settings went down (core 0).
#[allow(dead_code)] // only the ui-lab screen takes them
pub fn setting_key(id: u8) {
    use crate::pointing_mode::user_key;
    match id {
        user_key::CPI_DOWN => add(&CPI_KEYS, -1),
        user_key::CPI_UP => add(&CPI_KEYS, 1),
        user_key::SCROLL_TOGGLE => add(&SCROLL_TOGGLES, 1),
        user_key::AUTO_MOUSE_TOGGLE => add(&AUTO_MOUSE_TOGGLES, 1),
        _ => return,
    }
    CHANGED.signal(());
}

#[allow(dead_code)]
pub fn set_screen_resting(resting: bool) {
    SCREEN_RESTING.store(resting, Ordering::Relaxed);
}

fn add(to: &AtomicI16, by: i16) {
    // Core 0 is the only writer besides `swap(0)`: a lost update costs one
    // frame's worth of motion at worst.
    to.store(to.load(Ordering::Relaxed).saturating_add(by), Ordering::Relaxed);
}

/// The two keys that have to be held for the write-mode chord.
static CHORD_BOTTOM_RIGHT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static CHORD_TOP_RIGHT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Raised on every change; the UI loop sleeps on it.
pub static CHANGED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

#[cfg(feature = "display-ui")]
pub fn snapshot() -> KeyboardState {
    KeyboardState {
        layer: LAYER.load(Ordering::Relaxed),
        layer_count: crate::keymap::NUM_LAYER as u8,
        caps_lock: CAPS_LOCK.load(Ordering::Relaxed),
        num_lock: NUM_LOCK.load(Ordering::Relaxed),
        wpm: crate::wpm::shown(),
    }
}

/// For the ui-lab screen. Left and right modifiers light the same tag.
#[cfg(all(feature = "display-ui-lab", not(feature = "display-ui")))]
pub fn snapshot() -> agar_mini_ui_lab::KeyboardState {
    let held = MODIFIERS.load(Ordering::Relaxed);
    let either = |bit: u8| held & (0x11 << bit) != 0;
    agar_mini_ui_lab::KeyboardState {
        layer: LAYER.load(Ordering::Relaxed),
        caps_lock: CAPS_LOCK.load(Ordering::Relaxed),
        ctrl: either(0),
        shift: either(1),
        alt: either(2),
        gui: either(3),
        // Not RMK's figure as it comes: it falls slowly (wpm.rs).
        wpm: crate::wpm::shown(),
        bridge_host: BRIDGE_HOST.load(Ordering::Relaxed),
        bridge_state: BRIDGE_STATE.load(Ordering::Relaxed),
    }
}

/// The kb_bridge host in an LED output report, 1..=4, or 0 (see `BRIDGE_HOST`).
fn bridge_host(raw: u8) -> u8 {
    if raw & 0x80 != 0 { ((raw >> 5) & 0x03) + 1 } else { 0 }
}

/// Uses the subscriber slots that RMK's `display` feature reserves.
#[processor(subscribe = [KeyboardEvent, LayerChangeEvent, LedIndicatorEvent, ModifierEvent, PointingEvent, WpmUpdateEvent])]
pub struct ScreenState;

impl ScreenState {
    pub fn new() -> Self {
        Self
    }

    async fn on_layer_change_event(&mut self, event: LayerChangeEvent) {
        LAYER.store(event.0, Ordering::Relaxed);
        // Lights that show the layer by their colour.
        crate::led::set_layer(event.0);
        CHANGED.signal(());
    }

    async fn on_led_indicator_event(&mut self, event: LedIndicatorEvent) {
        CAPS_LOCK.store(event.0.caps_lock(), Ordering::Relaxed);
        NUM_LOCK.store(event.0.num_lock(), Ordering::Relaxed);
        let raw = event.0.into_bits();
        BRIDGE_HOST.store(bridge_host(raw), Ordering::Relaxed);
        BRIDGE_STATE.store((raw >> 3) & 0x03, Ordering::Relaxed);
        CHANGED.signal(());
    }

    async fn on_keyboard_event(&mut self, event: KeyboardEvent) {
        // Write mode from the keys: hold the bottom-right key (3,9) and the
        // top-right key (0,9), then press the top-left key (0,0). The board
        // restarts in the boot loader (the RP2350 drive appears), as BOOT +
        // RESET does. RMK's own `Bootloader` key does nothing on this chip
        // (it is written for the `rp2040` feature, which is not enabled).
        // By matrix position, so it does not depend on the keymap.
        if let KeyboardEventSource::Key(key) = &event.source {
            match (key.row, key.col) {
                (3, 9) => CHORD_BOTTOM_RIGHT.store(event.pressed, Ordering::Relaxed),
                (0, 9) => CHORD_TOP_RIGHT.store(event.pressed, Ordering::Relaxed),
                (0, 0)
                    if event.pressed
                        && CHORD_BOTTOM_RIGHT.load(Ordering::Relaxed)
                        && CHORD_TOP_RIGHT.load(Ordering::Relaxed) =>
                {
                    info!("key chord: going to the boot loader");
                    embassy_time::Timer::after_millis(300).await;
                    embassy_rp::rom_data::reset_to_usb_boot(0, 0);
                }
                _ => {}
            }
        }
        if !event.pressed {
            return;
        }
        match event.source {
            // One click of an encoder: the screen's ribbon answers it.
            KeyboardEventSource::RotaryEncoder(encoder) => {
                let by = match encoder.direction {
                    Direction::Clockwise => 1,
                    Direction::CounterClockwise => -1,
                    Direction::None => return,
                };
                add(if encoder.id == ENCODER_LEFT_ID { &ENCODER_LEFT } else { &ENCODER_CENTER }, by);
                CHANGED.signal(());
            }
            // A key: somebody is typing, which keeps the panel lit, and
            // the reactive LED effect lights the key.
            KeyboardEventSource::Key(key) => {
                crate::led::key_pressed(key.row, key.col);
                KEY_PRESSED.store(true, Ordering::Relaxed);
                if SCREEN_RESTING.load(Ordering::Relaxed) {
                    CHANGED.signal(());
                }
            }
            _ => {}
        }
    }

    async fn on_pointing_event(&mut self, event: PointingEvent) {
        for axis in event.axes {
            match axis.axis {
                Axis::X => add(&BALL_X, axis.value),
                Axis::Y => add(&BALL_Y, axis.value),
                _ => {}
            }
        }
        if SCREEN_RESTING.load(Ordering::Relaxed) {
            CHANGED.signal(());
        }
    }

    async fn on_modifier_event(&mut self, event: ModifierEvent) {
        MODIFIERS.store(event.modifier.into_bits(), Ordering::Relaxed);
        CHANGED.signal(());
    }

    async fn on_wpm_update_event(&mut self, event: WpmUpdateEvent) {
        // The screen and the lights that show the typing speed by their
        // colour read it from there.
        crate::wpm::set(event.0);
        CHANGED.signal(());
    }
}
