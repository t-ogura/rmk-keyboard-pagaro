//! Addressable LEDs. RMK has no RGB support (rmk-rs/rmk issue #247), so this
//! is this crate's own code on top of embassy-rp's WS2812 PIO driver.
//!
//! Two independent chains:
//! - key LEDs: `LED_DATA` GP41 -> level shifter -> 44 x SK6812MINI-E on the
//!   5 V rail that `LED_EN` GP42 switches (TPS2553, limit 188 mA minimum);
//! - trackball light: `TB_LED_DATA` GP18 -> 1 x WS2812B-2020-V6 at 3.3 V.
//!
//! PIO blocks: in embassy-rp 0.10.0 a PIO block is switched as a whole to
//! GPIO 16..47 when one of its state machines uses a pin >= 32, so GP41 has
//! PIO1 to itself and GP18 uses PIO2. PIO0 is kept for the display (GP20..24).
//!
//! NOT RUN ON HARDWARE. The current figures below come from the hardware
//! notes (blockers N-10 / N-38), not from a measurement.

use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, Ordering};

use agar_mini_led::{Presses, Rgb, Settings};
use embassy_sync::blocking_mutex::CriticalSectionMutex;
use embassy_rp::gpio::Output;
use embassy_rp::peripherals::{PIO1, PIO2};
use embassy_rp::pio_programs::ws2812::{Grb, PioWs2812};
use embassy_time::{Duration, Instant, Timer};
use smart_leds::RGB8;

/// 36 key positions + 8 optional side LEDs (not fitted by default; clocking
/// out data for LEDs that are not there does no harm).
pub const KEY_LED_COUNT: usize = agar_mini_led::KEY_LED_COUNT;

/// What the LED rail may draw. The switch limits at 188 mA at the earliest
/// (R5 = 124 k), and when it limits, the rail sags; stay clear of it.
const KEY_LED_BUDGET_MA: u32 = 170;
/// One colour channel fully on. 44 LEDs at full white were estimated at
/// 1.6 A in the hardware notes = 12 mA per channel.
const MA_PER_CHANNEL_FULL: u32 = 12;
/// Each LED's controller draws current even when dark. ASSUMED 1 mA; take the
/// figure from the SK6812MINI-E datasheet or measure it.
const IDLE_MA_PER_LED: u32 = 1;

/// Estimated rail current for a frame, in mA.
pub fn estimate_ma(frame: &[RGB8]) -> u32 {
    let lit: u32 = frame.iter().map(|c| c.r as u32 + c.g as u32 + c.b as u32).sum();
    frame.len() as u32 * IDLE_MA_PER_LED + lit * MA_PER_CHANNEL_FULL / 255
}

/// Scale a frame down, all LEDs alike, until its estimate fits the budget.
/// Every frame goes through here on its way to the LEDs; there is no other
/// path to the data pin.
///
/// `brightness` (0..=100) is the share of the budget the frame may use. The
/// budget is small against what the LEDs could draw (about a twelfth of full
/// white), so a brightness applied to the colours themselves would be eaten
/// by this limit over most of its range; applied to the budget, every step of
/// the screen's slider shows.
///
/// `fullest` is the frame with every LED at the brightest its effect makes
/// it (`agar_mini_led::frame_zones`). The scale is worked out from that, not
/// from the frame of the moment: otherwise a dim moment would be turned up
/// to the budget (Breathing would not breathe, a single lit key would glare).
/// The frame itself is never above it, so it fits whenever `fullest` does.
pub fn limit_current(frame: &mut [Rgb], fullest: &[Rgb], brightness: u8) {
    let idle = frame.len() as u32 * IDLE_MA_PER_LED;
    let allowed_ma = KEY_LED_BUDGET_MA.saturating_sub(idle) * brightness.min(100) as u32 / 100;
    // In the units of `estimate_ma`: 255 per channel fully on.
    agar_mini_led::dim_to(frame, fullest, allowed_ma * 255 / MA_PER_CHANNEL_FULL);
}

/// Key LEDs wanted on or off. Written by the status screen's LED switch
/// (core 1, `display-ui`), read by `key_led_task` (core 0).
pub static KEY_LEDS_ON: AtomicBool = AtomicBool::new(true);

// What the ui-lab screen's Light studio is set to: written on core 1, read
// by the LED tasks on core 0. Without that screen these stay at its defaults.
struct Shared {
    /// The side LEDs and the trackball: these settings are in use. Not set:
    /// they do as the keys do.
    own: AtomicBool,
    effect: AtomicU8,
    palette: AtomicU8,
    tint: AtomicU32,
    brightness: AtomicU8,
    speed: AtomicU8,
    flow: AtomicU8,
    tint_from: AtomicU8,
}

impl Shared {
    const fn new(own: bool) -> Self {
        let d = Settings::DEFAULT;
        Self {
            own: AtomicBool::new(own),
            effect: AtomicU8::new(d.effect),
            palette: AtomicU8::new(d.palette),
            tint: AtomicU32::new((d.tint.0 as u32) << 16 | (d.tint.1 as u32) << 8 | d.tint.2 as u32),
            brightness: AtomicU8::new(d.brightness),
            speed: AtomicU8::new(d.speed),
            flow: AtomicU8::new(d.flow),
            tint_from: AtomicU8::new(d.tint_from),
        }
    }

    fn set(&self, settings: Option<Settings>) {
        if let Some(s) = settings {
            self.effect.store(s.effect, Ordering::Relaxed);
            self.palette.store(s.palette, Ordering::Relaxed);
            self.tint.store((s.tint.0 as u32) << 16 | (s.tint.1 as u32) << 8 | s.tint.2 as u32, Ordering::Relaxed);
            self.brightness.store(s.brightness, Ordering::Relaxed);
            self.speed.store(s.speed, Ordering::Relaxed);
            self.flow.store(s.flow, Ordering::Relaxed);
            self.tint_from.store(s.tint_from, Ordering::Relaxed);
        }
        self.own.store(settings.is_some(), Ordering::Relaxed);
    }

    fn get(&self) -> Option<Settings> {
        if !self.own.load(Ordering::Relaxed) {
            return None;
        }
        let tint = self.tint.load(Ordering::Relaxed);
        Some(Settings {
            effect: self.effect.load(Ordering::Relaxed),
            palette: self.palette.load(Ordering::Relaxed),
            tint: ((tint >> 16) as u8, (tint >> 8) as u8, tint as u8),
            brightness: self.brightness.load(Ordering::Relaxed),
            speed: self.speed.load(Ordering::Relaxed),
            flow: self.flow.load(Ordering::Relaxed),
            tint_from: self.tint_from.load(Ordering::Relaxed),
        })
    }
}

static KEYS: Shared = Shared::new(true);
static SIDE: Shared = Shared::new(false);
static BALL: Shared = Shared::new(false);
/// The keys' effect clock in hundredths of a degree, kept by `key_led_task`
/// and read by the trackball light so that the two move together.
static PHASE: AtomicU16 = AtomicU16::new(0);

/// `None` for the side LEDs or the trackball: as the keys.
#[allow(dead_code)] // only the ui-lab screen sets them
pub fn set_lights(keys: Settings, side: Option<Settings>, ball: Option<Settings>) {
    KEYS.set(Some(keys));
    SIDE.set(side);
    BALL.set(ball);
}

/// The layer that is up, for lights that show it by their colour. (The
/// typing speed, for those that show that, is in wpm.rs.)
static LAYER: AtomicU8 = AtomicU8::new(0);
/// What the keys have been doing, for the reactive effect and the heatmap. `key_led_task`
/// lets time pass in it; both LED tasks take a copy to work with, so the
/// lock is held for the copy only.
static PRESSES: CriticalSectionMutex<RefCell<Presses>> = CriticalSectionMutex::new(RefCell::new(Presses::new()));

#[allow(dead_code)] // told by the processor that feeds the screen
pub fn set_layer(layer: u8) {
    LAYER.store(layer, Ordering::Relaxed);
}

/// The key at `row`, `column` of the matrix went down.
#[allow(dead_code)]
pub fn key_pressed(row: u8, column: u8) {
    PRESSES.lock(|presses| presses.borrow_mut().press(row, column));
}

/// Settings as they are right now: with the layer's or the typing speed's
/// colour, if they are set to show one of them.
fn now(settings: Settings) -> Settings {
    settings.now(LAYER.load(Ordering::Relaxed), crate::wpm::shown())
}

fn key_settings() -> Settings {
    now(KEYS.get().unwrap_or(Settings::DEFAULT))
}

pub type KeyLedDriver = PioWs2812<'static, PIO1, 0, Grb>;

/// A moving effect is sent this often; a still one once a second, so that a
/// glitched LED recovers.
const EFFECT_FRAME: Duration = Duration::from_millis(33);
const STILL_REFRESH: Duration = Duration::from_secs(1);

/// The key LEDs, and the side LEDs after them on the same chain, show the
/// effects the screen's Light studio is set to.
///
/// Order matters: the data line idles low (the PIO program holds it low from
/// the moment the driver is built) while `LED_EN` is low, because the level
/// shifter on the main board must not be driven while it has no supply.
#[embassy_executor::task]
pub async fn key_led_task(mut leds: KeyLedDriver, mut led_en: Output<'static>) {
    // Let USB enumerate on the low-current budget first.
    Timer::after_secs(1).await;

    let mut frame = [RGB8::default(); KEY_LED_COUNT];
    let mut colours = [(0u8, 0u8, 0u8); KEY_LED_COUNT];
    let mut fullest = [(0u8, 0u8, 0u8); KEY_LED_COUNT];
    let mut rail_on = false;
    let mut phase = 0.0f32;
    // The side LEDs' clock while they have an effect of their own.
    let mut side_phase = 0.0f32;
    let mut ticked = Instant::now();
    // What the LEDs were last sent, and when.
    let mut shown: Option<(Settings, Settings)> = None;
    let mut sent = Instant::MIN;
    let mut reported = false;
    loop {
        let keys = key_settings();
        let own_side = SIDE.get().map(now);
        let side = own_side.unwrap_or(keys);
        let want_on = KEY_LEDS_ON.load(Ordering::Relaxed) && !(keys.dark() && side.dark());
        let animated = keys.animated() || side.animated();
        let elapsed = ticked.elapsed().as_millis() as u32;
        ticked = Instant::now();
        let presses = PRESSES.lock(|presses| {
            presses.borrow_mut().tick(elapsed, keys.speed);
            *presses.borrow()
        });
        if keys.animated() {
            phase = agar_mini_led::advance(phase, keys.speed, elapsed);
            PHASE.store((phase * 100.0) as u16, Ordering::Relaxed);
        }
        if own_side.is_some() && side.animated() {
            side_phase = agar_mini_led::advance(side_phase, side.speed, elapsed);
        }
        let side_clock = if own_side.is_some() { side_phase } else { phase };

        if want_on && !rail_on {
            led_en.set_high();
            // TPS2553 turn-on plus the LEDs' own reset.
            Timer::after_millis(10).await;
            shown = None;
        } else if !want_on && rail_on {
            // Nothing is being clocked out here, so the data line is low
            // (the PIO program idles low) when the rail goes away. A dark
            // effect switches the rail off too: the LEDs' controllers draw
            // current even when they show nothing.
            led_en.set_low();
        }
        rail_on = want_on;

        if want_on && (animated || shown != Some((keys, side)) || sent.elapsed() >= STILL_REFRESH) {
            let brightness =
                agar_mini_led::frame_zones((&keys, phase), (&side, side_clock), &presses, &mut colours, &mut fullest);
            limit_current(&mut colours, &fullest, brightness);
            for (out, &(r, g, b)) in frame.iter_mut().zip(&colours) {
                *out = RGB8::new(r, g, b);
            }
            leds.write_slice(&frame).await;
            shown = Some((keys, side));
            sent = Instant::now();
            if !reported {
                reported = true;
                info!("key LEDs: estimated {} mA", estimate_ma(&frame));
            }
        }
        Timer::after(if want_on && animated { EFFECT_FRAME } else { Duration::from_millis(100) }).await;
    }
}

pub type TrackballLedDriver = PioWs2812<'static, PIO2, 0, Grb>;

/// The trackball LED runs from the PGA2350's 3.3 V regulator, whose spare
/// current has not been checked (blockers N-38): keep each channel at a
/// quarter (about 3 mA per channel, 9 mA white).
const TRACKBALL_LED_MAX: u32 = 64;

/// The ball's light takes its colour from the same effect as the keys, at
/// the ball's place on the board, unless it has an effect of its own.
#[embassy_executor::task]
pub async fn trackball_led_task(mut led: TrackballLedDriver) {
    Timer::after_secs(1).await;
    let mut own_phase = 0.0f32;
    let mut ticked = Instant::now();
    loop {
        let own = BALL.get().map(now);
        let now = own.unwrap_or_else(key_settings);
        let lit = KEY_LEDS_ON.load(Ordering::Relaxed) && !now.dark();
        let elapsed = ticked.elapsed().as_millis() as u32;
        ticked = Instant::now();
        if own.is_some() && now.animated() {
            own_phase = agar_mini_led::advance(own_phase, now.speed, elapsed);
        }
        let (r, g, b) = if lit {
            let phase = if own.is_some() { own_phase } else { PHASE.load(Ordering::Relaxed) as f32 / 100.0 };
            let presses = PRESSES.lock(|presses| *presses.borrow());
            agar_mini_led::light(&now, agar_mini_led::trackball_place(), None, phase, &presses)
        } else {
            (0, 0, 0)
        };
        // Full brightness on the screen = the cap; all channels alike.
        let scale = |v: u8| (v as u32 * TRACKBALL_LED_MAX / 255 * now.brightness.min(100) as u32 / 100) as u8;
        led.write_slice(&[RGB8::new(scale(r), scale(g), scale(b))]).await;
        Timer::after_millis(if lit && now.animated() { 50 } else { 500 }).await;
    }
}
