//! The typing speed as it is shown: on the screen, in the ribbon's pace and
//! in the lights that take their colour from it.
//!
//! RMK's own figure (`WpmProcessor`) averages up to five seconds, but it is
//! set to 0, and the average forgotten, the moment one whole second passes
//! without a key: every short pause showed as 0. The user, 2026-12-07:
//! "WPMの値がすぐに下がってしまう" and then "ゆっくり下げる形にしてください".
//!
//! Here a rise shows at once and a fall is spread over [`FALL_MS`], in
//! steps (the screen redraws the figure on every change).
//!
//! Written on core 0 (the processor that feeds the screen), read on both.

use core::sync::atomic::{AtomicU16, AtomicU32, Ordering};

use embassy_time::Instant;

/// From the figure shown down to RMK's, in this time, whatever the distance.
/// A first value; the user has not seen it yet.
const FALL_MS: u32 = 5000;
/// The figure changes this often while it falls.
pub const STEP_MS: u32 = 250;

/// RMK's figure.
static RAW: AtomicU16 = AtomicU16::new(0);
/// What was shown when RMK's figure last fell, and when that was.
static FROM: AtomicU16 = AtomicU16::new(0);
static FELL_MS: AtomicU32 = AtomicU32::new(0);

fn now_ms() -> u32 {
    // Wraps after 49 days; only differences are used.
    Instant::now().as_millis() as u32
}

/// RMK has a new figure.
#[allow(dead_code)] // told by the processor that feeds the screen
pub fn set(raw: u16) {
    let shown = shown();
    if raw < shown {
        FROM.store(shown, Ordering::Relaxed);
        FELL_MS.store(now_ms(), Ordering::Relaxed);
    } else {
        FROM.store(raw, Ordering::Relaxed);
    }
    RAW.store(raw, Ordering::Relaxed);
}

/// The figure to show now.
pub fn shown() -> u16 {
    let raw = RAW.load(Ordering::Relaxed);
    let from = FROM.load(Ordering::Relaxed);
    if from <= raw {
        return raw;
    }
    let passed = now_ms().wrapping_sub(FELL_MS.load(Ordering::Relaxed)) / STEP_MS * STEP_MS;
    if passed >= FALL_MS {
        return raw;
    }
    from - ((from - raw) as u32 * passed / FALL_MS) as u16
}

/// The figure shown is still on its way down: whoever shows it has to look
/// again in [`STEP_MS`].
#[allow(dead_code)] // the ui-lab screen's loop only
pub fn falling() -> bool {
    shown() > RAW.load(Ordering::Relaxed)
}
