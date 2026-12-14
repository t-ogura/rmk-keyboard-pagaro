//! Trial port of the ui-lab screen (`../ui-lab/slint/display.slint`) to the
//! firmware. Same role as `agar-mini-ui`, with one difference that the screen
//! forces: it is drawn into a whole frame buffer, not line by line.
//!
//! Why: the screen's ribbon is made of Slint `Path` elements, and Slint's
//! software renderer draws paths only when rendering into a buffer
//! (`render`), never in `render_by_line`. A 480 x 480 RGB565 buffer is
//! 460 800 bytes; the caller owns it (on the RP2350 it has to live in PSRAM).
//!
//! NOT RUN ON HARDWARE.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::rc::Rc;
use core::time::Duration;

#[cfg(feature = "own-strip")]
use slint::platform::software_renderer::PremultipliedRgbaColor;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, PhysicalSize, PlatformError, SharedString, VecModel};

pub use slint::platform::software_renderer::Rgb565Pixel;

slint::include_modules!();

pub mod notice;
pub mod saved;
#[cfg(feature = "own-strip")]
mod strip;
#[cfg(feature = "own-ribbon")]
pub mod ribbon;

pub const WIDTH: usize = 480;
pub const HEIGHT: usize = 480;
/// Length of the frame buffer, in pixels.
pub const PIXELS: usize = WIDTH * HEIGHT;

/// What the keyboard side knows and the screen shows.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyboardState {
    /// The top layer, 0..[`LAYERS`]: its name is shown.
    pub layer: u8,
    pub caps_lock: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub gui: bool,
    /// Typing speed, words per minute. Shown where the clock would be while
    /// no time has been set (`set_clock`).
    pub wpm: u16,
    /// The kb_bridge host this keyboard types to, 1..=4, or 0 when it is not
    /// plugged into a kb_bridge that says so (then nothing is shown).
    pub bridge_host: u8,
    /// That host's BLE state, when `bridge_host` is not 0: 0 not registered,
    /// 1 waiting for the computer, 2 connected but no input yet, 3 input works.
    pub bridge_state: u8,
}

/// What is set on the screen's sheets. The firmware acts on the trackball,
/// light and display settings, and stores all of it (`saved`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub cpi: u16,
    pub scroll_ball: bool,
    pub invert_y: bool,
    /// How fast the ball scrolls, 1 (slowest) ..= 5: [`SCROLL_DIVISORS`].
    pub scroll_speed: u8,
    /// The ball scrolls sideways as well.
    pub pan: bool,
    /// Moving the ball brings up the mouse layer.
    pub auto_mouse: bool,
    /// How long the mouse layer stays once the ball stops: an index into
    /// [`AUTO_MOUSE_WAITS_MS`].
    pub auto_mouse_wait: u8,
    /// The layer on which the ball scrolls, if any, and the one moving the
    /// ball brings up: see [`layer_roles_ok`].
    pub scroll_layer: Option<u8>,
    pub mouse_layer: u8,
    /// Each layer's name: its place in display.slint `layer-name-list`. A
    /// number past the last name counts as the last ([`Ui::apply`]).
    pub layer_names: [u8; LAYERS],
    /// 0 rainbow, 1 solid, 2 breathing, 3 wave, 4 off, 5 comet, 6 reactive, 7 heatmap.
    pub led_effect: u8,
    pub led_rgb: (u8, u8, u8),
    /// What stands in for `led_rgb`: 0 nothing, 1 the layer's colour (above
    /// layer 0), 2 the rainbow's at each LED's place, 3 the typing speed's.
    pub led_tint_from: u8,
    /// 0..=100.
    pub led_brightness: u8,
    pub led_speed: u8,
    /// The way Rainbow, Wave and Comet travel over the keys: 0 across, 1 slanted,
    /// 2 rows, 3 ripple. Reactive: 3 = a ring from the pressed key, else the key itself.
    pub led_flow: u8,
    /// The rainbow's colours: 0 Arcade, 1 Tropical, 2 Ice, 3 Sakura, 4 Pastel, 5 Gaming.
    pub palette: u8,
    /// The screen's colours: display.slint `themes` (0 Black, 1 Clear pink,
    /// ...). A number past the last theme counts as the last ([`Ui::apply`]).
    pub theme: u8,
    /// The panel's own brightness, 5..=100 percent.
    pub screen_brightness: u8,
    /// Seconds without touch or keys before the panel dims / turns off; 0 = never.
    pub dim_after_s: u16,
    pub off_after_s: u16,
    /// The side LEDs and the trackball's light.
    pub side: Zone,
    pub ball: Zone,
}

/// One effect with all that belongs to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LedLight {
    /// 0 rainbow, 1 solid, 2 breathing, 3 wave, 4 off, 5 comet, 6 reactive, 7 heatmap.
    pub effect: u8,
    pub rgb: (u8, u8, u8),
    /// What stands in for `rgb`: see `Settings::led_tint_from`.
    pub tint_from: u8,
    /// 0..=100.
    pub brightness: u8,
    pub speed: u8,
    pub palette: u8,
    pub flow: u8,
}

/// Lights that do as the keys do unless they have settings of their `own`.
/// `light` is kept while it is not in use, so that it is there again when
/// the zone is set apart the next time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Zone {
    pub own: bool,
    pub light: LedLight,
}

/// Sensor counts per scroll step for scroll speeds 1..=5. Speed 3, 1/12, is
/// the Aerogu34 / Cornix TB setting the board started with.
pub const SCROLL_DIVISORS: [u8; 5] = [24, 18, 12, 8, 6];
/// The mouse layer's wait for the Trackball sheet's five choices, ms.
pub const AUTO_MOUSE_WAITS_MS: [u16; 5] = [500, 750, 1000, 1500, 2000];
/// The keyboard's layers (the firmware's `NUM_LAYER`).
pub const LAYERS: usize = 8;
/// The layer on which the encoders set the LEDs (the firmware's
/// `LAYER_LED`, display.slint `led-layer`). It stays where it is: moved, the
/// keymap's encoders there would have to be emptied in Vial as well.
pub const LED_LAYER: u8 = 5;
/// The scroll and mouse layers until others are chosen (the firmware's
/// `LAYER_SCROLL`, `LAYER_MOUSE`).
pub const DEFAULT_LAYER_ROLES: (Option<u8>, u8) = (Some(3), 4);

/// Whether these can be the scroll layer and the mouse layer: each one of
/// layers 1.. (not the base layer), not [`LED_LAYER`], and not the same.
pub fn layer_roles_ok(scroll: Option<u8>, mouse: u8) -> bool {
    let free = |layer: u8| (1..LAYERS as u8).contains(&layer) && layer != LED_LAYER;
    free(mouse) && scroll.is_none_or(|scroll| free(scroll) && scroll != mouse)
}

/// The CPI keys step between these.
pub const CPI_PRESETS: [u16; 4] = [400, 800, 1200, 1600];

/// The CPI a CPI key asks for: the nearest preset above the CPI now (`up`)
/// or below it. Past the last preset that way, the CPI stays.
pub fn cpi_step(cpi: u16, up: bool) -> u16 {
    if up {
        CPI_PRESETS.iter().copied().find(|&preset| preset > cpi).unwrap_or(cpi)
    } else {
        CPI_PRESETS.iter().rev().copied().find(|&preset| preset < cpi).unwrap_or(cpi)
    }
}

impl Settings {
    /// The scroll speed as RMK's divisor.
    pub fn scroll_divisor(&self) -> u8 {
        SCROLL_DIVISORS[(self.scroll_speed.clamp(1, 5) - 1) as usize]
    }

    /// The mouse layer's wait, ms.
    pub fn auto_mouse_wait_ms(&self) -> u16 {
        AUTO_MOUSE_WAITS_MS[(self.auto_mouse_wait as usize).min(AUTO_MOUSE_WAITS_MS.len() - 1)]
    }

    /// The key LEDs' effect.
    pub fn keys(&self) -> LedLight {
        LedLight {
            effect: self.led_effect,
            rgb: self.led_rgb,
            tint_from: self.led_tint_from,
            brightness: self.led_brightness,
            speed: self.led_speed,
            palette: self.palette,
            flow: self.led_flow,
        }
    }
}

/// The highest number an effect has.
pub const EFFECT_MAX: u8 = 7;
/// The highest number a source of the colour has.
pub const TINT_FROM_MAX: u8 = 3;

/// A zone's values as the screen holds them.
fn light(effect: i32, tint: (slint::Color, i32), brightness: f32, speed: f32, palette: i32, flow: i32) -> LedLight {
    let (tint, tint_from) = tint;
    LedLight {
        effect: effect.clamp(0, EFFECT_MAX as i32) as u8,
        rgb: (tint.red(), tint.green(), tint.blue()),
        tint_from: tint_from.clamp(0, TINT_FROM_MAX as i32) as u8,
        brightness: brightness as u8,
        speed: speed as u8,
        palette: palette.clamp(0, 5) as u8,
        flow: flow.clamp(0, 3) as u8,
    }
}

/// Touch, in panel pixels (0..480).
#[derive(Clone, Copy)]
pub enum Touch {
    Down { x: u16, y: u16 },
    Move { x: u16, y: u16 },
    Up { x: u16, y: u16 },
}

/// The part of the frame buffer that changed in one `draw`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dirty {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// own-strip: the box on the screen that the LED strip of the home screen
/// stays in (the strip itself begins one column in; its pieces swing two
/// rows up and down). As large as `StripWindow` in ui/lab.slint.
#[cfg(feature = "own-strip")]
pub const STRIP: Dirty = Dirty { x: 324, y: 408, width: 122, height: 14 };

/// own-strip with quick-sheet: the box on the screen that the preview strip
/// of the open LED sheet stays in (the strip itself begins one row down). As
/// large as `SheetStripWindow` in ui/lab.slint.
#[cfg(feature = "own-strip")]
pub const SHEET_STRIP: Dirty = Dirty { x: 28, y: 176, width: 424, height: 22 };

struct UiPlatform {
    /// The window the next component that is made belongs to: `Ui::new` puts
    /// it here before it makes the screen, and again before each of the small
    /// windows of own-strip and own-backdrop.
    next_window: Rc<core::cell::RefCell<Rc<MinimalSoftwareWindow>>>,
    millis: fn() -> u64,
}

impl Platform for UiPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.next_window.borrow().clone())
    }

    fn duration_since_start(&self) -> Duration {
        Duration::from_millis((self.millis)())
    }
}

pub struct Ui {
    window: Rc<MinimalSoftwareWindow>,
    main: LabWindow,
    state: Option<KeyboardState>,
    motion: bool,
    millis: fn() -> u64,
    light: Light,
    /// What the last `render` redrew: rectangles that do not overlap. Kept
    /// only once somebody has asked for it (`Ui::watch_redrawn`).
    redrawn: Option<alloc::vec::Vec<Dirty>>,
    /// own-ribbon: the two phases the screen keeps to itself, kept here.
    #[cfg(feature = "own-ribbon")]
    orbit: Orbit,
    #[cfg(feature = "own-strip")]
    strip: strip::Strip,
    #[cfg(feature = "own-strip")]
    sheet_strip: strip::Strip,
    #[cfg(feature = "own-backdrop")]
    backdrop: Backdrop,
    /// quick-sheet: the window that draws the veil and a sheet's ground
    /// onto a picture of the screen's ground (`Picture::with_sheet`).
    #[cfg(all(feature = "own-backdrop", feature = "quick-sheet"))]
    sheet_scene: (Rc<MinimalSoftwareWindow>, SheetWindow),
}

/// own-backdrop: the screen's ground, drawn by itself into a picture.
#[cfg(feature = "own-backdrop")]
struct Backdrop {
    window: Rc<MinimalSoftwareWindow>,
    component: BackdropWindow,
    /// The look whose picture the screen shows now; `None` while the screen
    /// draws its ground itself.
    shown: Option<BackdropLook>,
    /// The pictures at hand, the one used last at the end.
    pictures: alloc::vec::Vec<Picture>,
    /// The ground under the screen has changed without anything in the
    /// screen changing: the next `render` has to draw all of it.
    redraw: bool,
    /// A look there is no picture of yet, and since when (ms) it has stayed.
    waiting: Option<(BackdropLook, u64)>,
    /// Since when (ms) the picture now shown has been shown.
    #[cfg_attr(not(feature = "quick-sheet"), allow(dead_code))]
    since: u64,
}

/// own-backdrop: one picture of the screen's ground: whole frames, in the
/// frame buffer's own pixels.
#[cfg(feature = "own-backdrop")]
struct Picture {
    look: BackdropLook,
    ground: Box<[Rgb565Pixel]>,
    /// quick-sheet: the same with the veil and a sheet's own ground on it,
    /// as the screen would draw them. Made when a sheet first opens on
    /// this ground (`Ui::render`).
    #[cfg_attr(not(feature = "quick-sheet"), allow(dead_code))]
    with_sheet: Option<Box<[Rgb565Pixel]>>,
}

/// quick-sheet: a picture of the ground gets its sheet (`Picture::with_sheet`)
/// once it has been shown this long, or at once if a sheet opens on it
/// before. Making it takes about 0.3 s on the RP2350 (measured 2026-12-07:
/// the first opening took 699 ms instead of 290), which is better spent
/// while nothing waits for it.
#[cfg(all(feature = "own-backdrop", feature = "quick-sheet"))]
const SHEET_PICTURE_AFTER_MS: u64 = 700;

/// own-backdrop: a look gets its picture once it has stayed this long.
/// Drawing the picture takes about as long as two full redraws, so a look
/// that keeps changing (a brightness slider being dragged, a colour that
/// follows the typing speed) is left to the screen, as without this feature.
#[cfg(feature = "own-backdrop")]
const BACKDROP_AFTER_MS: u64 = 1000;
/// own-backdrop: pictures kept (450 KiB each, and as much again for the one
/// that is shown, with quick-sheet), so that looks that alternate
/// (a colour per layer) are drawn once each.
#[cfg(feature = "own-backdrop")]
const BACKDROP_PICTURES: usize = 3;

/// Everything the ground's look depends on, reduced to what shows: on the
/// pale screen and with the LEDs off there are no lights, so their colours
/// and strength do not count then.
#[cfg(feature = "own-backdrop")]
#[derive(Clone, Copy, PartialEq)]
struct BackdropLook {
    /// display.slint `themes`: the ground's colours, and dark or pale.
    theme: i32,
    lights: Option<(slint::Color, slint::Color, f32)>,
}

/// own-backdrop: the frame buffer as the renderer is given it, with the
/// picture of the ground that belongs under it (`None` while the screen
/// draws its ground itself). Before the renderer draws the items of the
/// region it redraws, it asks for that region's background; here that is
/// the same rows of the picture, copied.
#[cfg(feature = "own-backdrop")]
struct Grounded<'a> {
    frame: &'a mut [Rgb565Pixel],
    ground: Option<&'a [Rgb565Pixel]>,
    /// quick-sheet, while a sheet is open: the ground with the veil and a
    /// sheet's own ground on it. Where `sheet_span` says so it is what
    /// belongs under everything (the screen draws neither there then).
    sheet: Option<&'a [Rgb565Pixel]>,
}

/// quick-sheet: where in row `y` an open sheet's box is (left, right): the
/// sheet is at 8,93 .. 472,472. build.rs `quick_sheet` cuts the veil round
/// the same box and leaves what is in it, under the sheet's contents, to
/// `Grounded`.
#[cfg(feature = "own-backdrop")]
fn sheet_span(y: usize) -> Option<(usize, usize)> {
    (93..472).contains(&y).then_some((8, 472))
}

#[cfg(feature = "own-backdrop")]
impl i_slint_renderer_software::TargetPixelBuffer for Grounded<'_> {
    type TargetPixel = Rgb565Pixel;

    fn line_slice(&mut self, line: usize) -> &mut [Rgb565Pixel] {
        &mut self.frame[line * WIDTH..(line + 1) * WIDTH]
    }

    fn num_lines(&self) -> usize {
        HEIGHT
    }

    fn fill_background(&mut self, _: &slint::Brush, region: &i_slint_renderer_software::PhysicalRegion) -> bool {
        let Some(ground) = self.ground else {
            return false; // the renderer fills it with the window's colour, as it always did
        };
        for (origin, size) in region.iter() {
            let x0 = (origin.x.max(0) as usize).min(WIDTH);
            let y0 = (origin.y.max(0) as usize).min(HEIGHT);
            let x1 = (x0 + size.width as usize).min(WIDTH);
            let y1 = (y0 + size.height as usize).min(HEIGHT);
            for y in y0..y1 {
                let row = y * WIDTH;
                match (self.sheet, sheet_span(y)) {
                    (Some(sheet), Some((left, right))) => {
                        let (a, b) = (left.clamp(x0, x1), right.clamp(x0, x1));
                        self.frame[row + x0..row + a].copy_from_slice(&ground[row + x0..row + a]);
                        self.frame[row + a..row + b].copy_from_slice(&sheet[row + a..row + b]);
                        self.frame[row + b..row + x1].copy_from_slice(&ground[row + b..row + x1]);
                    }
                    _ => self.frame[row + x0..row + x1].copy_from_slice(&ground[row + x0..row + x1]),
                }
            }
        }
        true
    }
}

/// The panel's brightness: what it is now and what it is heading for.
struct Light {
    last_activity_ms: u64,
    /// 0.0..=255.0, as last returned by `panel_level`.
    shown: f32,
    updated_ms: u64,
    /// The target is reached.
    settled: bool,
    /// The target is below the set brightness: dimmed or off.
    resting: bool,
    /// A touch that began while the panel was off: it only wakes the panel.
    waking_touch: bool,
}

/// Dimmed = this share of the set brightness.
const DIMMED: f32 = 0.25;
/// Going darker takes this long from full to off; going brighter is at once.
const FADE_MS: f32 = 600.0;

/// A fully bright colour of the colour wheel: `hue` in degrees (any value),
/// `saturation` 0.0 (white) ..= 1.0.
#[cfg(feature = "own-ribbon")]
fn hue_rgb(hue: f32, saturation: f32) -> (u8, u8, u8) {
    let h = (hue % 360.0 + 360.0) % 360.0 / 60.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    let channel = |v: f32| ((1.0 - saturation + saturation * v) * 255.0) as u8;
    (channel(r), channel(g), channel(b))
}

#[cfg(feature = "own-ribbon")]
#[derive(Default)]
struct Orbit {
    phase: f32,
    led_phase: f32,
    last_ms: Option<u64>,
    /// Extra speed of the ribbon from an encoder that was just turned, in
    /// phase units per 33 ms; negative = backwards. Dies away by itself.
    spin: f32,
    /// How much faster the ribbon runs because of typing: 0.0 (not typing)
    /// to `TYPING_BOOST`. Follows the typing speed with a delay.
    typing: f32,
    /// The ribbon stands still (`Ui::rest_ribbon`).
    rests: bool,
}

/// The ribbon's own speed, in phase units per 33 ms (the screen's `orbit-angle`).
#[cfg(feature = "own-ribbon")]
const ORBIT_SPEED: f32 = 0.8;
/// At `TYPING_FULL_WPM` and above the ribbon runs this much faster than idle (2.5 = 3.5 times).
#[cfg(feature = "own-ribbon")]
const TYPING_BOOST: f32 = 2.5;
#[cfg(feature = "own-ribbon")]
const TYPING_FULL_WPM: f32 = 100.0;
/// The typing boost closes this share of its gap per 33 ms (about 1 s to settle).
#[cfg(feature = "own-ribbon")]
const TYPING_FOLLOW: f32 = 0.06;
/// One click of an encoder adds this much spin, and the spin keeps this share per 33 ms.
#[cfg(feature = "own-ribbon")]
const CLICK_SPIN: f32 = 5.0;
#[cfg(feature = "own-ribbon")]
const SPIN_KEEP: f32 = 0.9;
/// Trackball counts to the ribbon's push. 0.2 until 2026-12-07; the user
/// found the ribbon moved too much with the ball ("かなり鈍くしてほしい"):
/// 0.04, a fifth of it; and, having seen that, "もう少し弱く": 0.02. An
/// ordinary move of the pointer (some 200 counts) now leans the ribbon by
/// about 4 px; at 0.2 it went to its stop at 45.
const BALL_PUSH: f32 = 0.02;

/// How far [`Ui::new`] has come (see the steps there). Added 2026-12-06: on
/// the board it did not return, and the other core can read this.
pub static PROGRESS: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

impl Ui {
    /// `millis`: milliseconds since boot, monotonic.
    pub fn new(millis: fn() -> u64) -> Self {
        let step = |n: u8| PROGRESS.store(n, core::sync::atomic::Ordering::Relaxed);
        // ReusedBuffer: the caller passes the same buffer every time, so only
        // what changed is drawn again.
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let next_window = Rc::new(core::cell::RefCell::new(window.clone()));
        step(1);
        slint::platform::set_platform(Box::new(UiPlatform { next_window: next_window.clone(), millis }))
        .expect("the Slint platform is set once");
        step(2);
        window.set_size(PhysicalSize::new(WIDTH as u32, HEIGHT as u32));
        step(3);

        let main = LabWindow::new().expect("LabWindow");
        step(4);
        main.show().expect("show");
        step(5);
        // The small windows are drawn whole every time (`NewBuffer`).
        // own-strip: the strips are drawn by src/strip.rs. Slint draws each
        // once, here, in white: the shape of its pieces is taken from that.
        // The windows are let go again.
        #[cfg(feature = "own-strip")]
        let strip = {
            let strip_window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            next_window.replace(strip_window.clone());
            strip_window.set_size(PhysicalSize::new(STRIP.width as u32, STRIP.height as u32));
            let component = StripWindow::new().expect("StripWindow");
            component.set_effect(1);
            component.set_tint(slint::Color::from_rgb_u8(255, 255, 255));
            component.set_intensity(1.0);
            component.show().expect("show");
            let clear = PremultipliedRgbaColor { red: 0, green: 0, blue: 0, alpha: 0 };
            let mut pixels = alloc::vec![clear; STRIP.width as usize * STRIP.height as usize];
            strip_window.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, STRIP.width as usize);
            });
            let _ = component.hide();
            // In `StripWindow` the strip is at 1, 0; on the screen at 325, 408
            // (display.slint), 120 x 12.
            strip::Strip::taken_from(&pixels, STRIP.width as usize, (1.0, 0.0), (325.0, 408.0), (120.0, 12.0))
        };
        #[cfg(feature = "own-strip")]
        let sheet_strip = {
            let strip_window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            next_window.replace(strip_window.clone());
            strip_window.set_size(PhysicalSize::new(SHEET_STRIP.width as u32, SHEET_STRIP.height as u32));
            let component = SheetStripWindow::new().expect("SheetStripWindow");
            component.set_effect(1);
            component.set_tint(slint::Color::from_rgb_u8(255, 255, 255));
            component.set_intensity(1.0);
            component.show().expect("show");
            let clear = PremultipliedRgbaColor { red: 0, green: 0, blue: 0, alpha: 0 };
            let mut pixels = alloc::vec![clear; SHEET_STRIP.width as usize * SHEET_STRIP.height as usize];
            strip_window.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, SHEET_STRIP.width as usize);
            });
            let _ = component.hide();
            // In `SheetStripWindow` the strip is at 0, 1; on the screen at
            // 28, 177 (the sheet at 8, 93; its page at 20, 0; the strip at
            // 0, 84 on it), 424 x 20.
            strip::Strip::taken_from(&pixels, SHEET_STRIP.width as usize, (0.0, 1.0), (28.0, 177.0), (424.0, 20.0))
        };
        #[cfg(feature = "own-backdrop")]
        let backdrop = {
            let backdrop_window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            next_window.replace(backdrop_window.clone());
            backdrop_window.set_size(PhysicalSize::new(WIDTH as u32, HEIGHT as u32));
            let component = BackdropWindow::new().expect("BackdropWindow");
            component.show().expect("show");
            Backdrop { window: backdrop_window, component, shown: None, pictures: alloc::vec::Vec::new(), redraw: false, waiting: None, since: 0 }
        };
        #[cfg(all(feature = "own-backdrop", feature = "quick-sheet"))]
        let sheet_scene = {
            let sheet_window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            next_window.replace(sheet_window.clone());
            sheet_window.set_size(PhysicalSize::new(WIDTH as u32, HEIGHT as u32));
            let component = SheetWindow::new().expect("SheetWindow");
            component.show().expect("show");
            (sheet_window, component)
        };
        let _ = next_window;
        Self {
            window,
            main,
            state: None,
            motion: true,
            millis,
            light: Light {
                last_activity_ms: millis(),
                shown: 0.0,
                updated_ms: millis(),
                settled: false,
                resting: false,
                waking_touch: false,
            },
            redrawn: None,
            #[cfg(feature = "own-ribbon")]
            orbit: Orbit::default(),
            #[cfg(feature = "own-strip")]
            strip,
            #[cfg(feature = "own-strip")]
            sheet_strip,
            #[cfg(feature = "own-backdrop")]
            backdrop,
            #[cfg(all(feature = "own-backdrop", feature = "quick-sheet"))]
            sheet_scene,
        }
    }

    /// own-backdrop: keep the picture of the screen's ground in step with
    /// what the ground looks like (the case, the lights' colours, their
    /// strength). Called by `render`; true if the screen was switched to a
    /// picture or back.
    ///
    /// While the look is one a picture exists of, the screen shows the
    /// picture. When the look changes, the screen draws its ground itself
    /// again at once (as without this feature); when the new look has stayed
    /// for `BACKDROP_AFTER_MS`, its picture is drawn and the screen switched
    /// to it. That drawing shows as one long frame (about half a second on
    /// the RP2350).
    ///
    /// The picture is drawn by Slint itself, from the screen's own elements,
    /// into the frame buffer's own pixels, so the screen comes out the same
    /// either way, pixel for pixel (examples/backdrop_check.rs).
    ///
    /// How the screen shows it: not as an image. Slint draws an image pixel
    /// by pixel, which on the RP2350 took as long as blending the lights
    /// did (measured 2026-12-07: a layer change 264 -> 230 ms, no more).
    /// Instead `render` gives the renderer a buffer whose background it
    /// fills itself ([`Grounded`]): the rows of the picture are copied
    /// under whatever is about to be redrawn.
    #[cfg(feature = "own-backdrop")]
    pub fn update_backdrop(&mut self) -> bool {
        let main = &self.main;
        let theme = main.get_theme();
        let pale = main.get_pale();
        let rainbowish = main.get_rainbowish();
        let tint = main.get_live_tint();
        let look = BackdropLook {
            theme,
            lights: (!pale && main.get_effect() != 4).then(|| {
                (
                    if rainbowish { main.get_ribbon_left() } else { tint },
                    if rainbowish { main.get_ribbon_right() } else { tint },
                    main.get_brightness(),
                )
            }),
        };
        let now = (self.millis)();
        let backdrop = &mut self.backdrop;
        if backdrop.shown == Some(look) {
            return false;
        }
        // quick-sheet: while a sheet is open, the picture that is shown stays,
        // whatever the lights' look does. Otherwise every step of the LED
        // sheet's brightness slider made the screen draw its ground itself,
        // all of it, in the pass: 385 ms a step on the RP2350 (measured
        // 2026-12-07, 2 to 3 frames a second while the slider was pulled).
        // Nearly all of the ground is behind the sheet; what shows of it, above
        // and beside the sheet, keeps the old lights until the sheet has gone
        // and the look has stayed for `BACKDROP_AFTER_MS` (counted from then).
        // Not so when the theme changes: the things on
        // the screen change their colours with it at once, and the old ground
        // under them would be the wrong one to read them on.
        #[cfg(feature = "quick-sheet")]
        if backdrop.shown.is_some_and(|shown| shown.theme == look.theme) && main.get_sheet_covers() {
            backdrop.waiting = Some((look, now));
            return false;
        }
        // A picture of this look is at hand: show it.
        if let Some(index) = backdrop.pictures.iter().position(|picture| picture.look == look) {
            let picture = backdrop.pictures.remove(index);
            // (Only the picture shown keeps its second half: 450 KiB each.)
            if let Some(last) = backdrop.pictures.last_mut() {
                last.with_sheet = None;
            }
            main.set_use_backdrop(true);
            backdrop.pictures.push(picture);
            backdrop.shown = Some(look);
            backdrop.since = now;
            backdrop.redraw = true;
            backdrop.waiting = None;
            return true;
        }
        // None yet: the screen draws its ground itself until the look has stayed.
        match backdrop.waiting {
            Some((waiting, since)) if waiting == look => {
                if now.saturating_sub(since) < BACKDROP_AFTER_MS {
                    return false;
                }
            }
            _ => {
                backdrop.waiting = Some((look, now));
                let switched = backdrop.shown.take().is_some();
                if switched {
                    main.set_use_backdrop(false);
                    backdrop.redraw = true;
                }
                return switched;
            }
        }

        let ground = &backdrop.component;
        ground.set_pale(pale);
        ground.set_ground_a(main.get_ground_a());
        ground.set_ground_b(main.get_ground_b());
        ground.set_ground_c(main.get_ground_c());
        ground.set_rainbowish(rainbowish);
        ground.set_primary_light(main.get_ribbon_left());
        ground.set_edge_light(main.get_ribbon_right());
        ground.set_live_tint(tint);
        ground.set_effect(main.get_effect());
        ground.set_brightness(main.get_brightness());
        // Room first: the oldest picture goes before the new one is made, and
        // the one shown until now loses its sheet (`with_sheet`): with a sheet
        // kept for every picture the heap stood at 2.85 of its 4 MiB after
        // three looks (measured 2026-12-07).
        if backdrop.pictures.len() >= BACKDROP_PICTURES {
            backdrop.pictures.remove(0);
        }
        if let Some(last) = backdrop.pictures.last_mut() {
            last.with_sheet = None;
        }
        let mut picture = alloc::vec![Rgb565Pixel(0); PIXELS].into_boxed_slice();
        backdrop.window.request_redraw();
        backdrop.window.draw_if_needed(|renderer| {
            renderer.render(&mut picture, WIDTH);
        });
        main.set_use_backdrop(true);
        backdrop.pictures.push(Picture { look, ground: picture, with_sheet: None });
        backdrop.shown = Some(look);
        backdrop.since = now;
        backdrop.redraw = true;
        backdrop.waiting = None;
        true
    }

    /// own-strip: bring the LED strip of the home screen up to date. Call it
    /// after `draw` / `render`. True if what [`Ui::strip_over_row`] lays over
    /// the box [`STRIP`] has changed: that box then has to go to the panel
    /// again, whether or not the screen changed there.
    ///
    /// Why the strip is not left to the screen: it moves every 33 ms, and
    /// for the screen to redraw it — some 120 x 9 pixels — costs about 34 ms
    /// on the RP2350 (measured 2026-12-06; the time goes into walking the
    /// whole screen, not into the pixels). It is drawn by src/strip.rs, as
    /// the screen would draw it.
    ///
    /// One difference: a sheet that opens covers the strip at once here,
    /// while in the screen the strip stays visible (dimmed) for the first
    /// moments of the sheet's slide.
    #[cfg(feature = "own-strip")]
    pub fn update_strip(&mut self) -> bool {
        let main = &self.main;
        // A sheet, and the veil behind it, are in front of the strip; both
        // are in the frame buffer. So: only while no sheet is open or on its way.
        let shown = main.get_panel() == 0 && main.get_sheet_top() >= (STRIP.y + STRIP.height) as f32;
        let was_shown = core::mem::replace(&mut self.strip.shown, shown);
        if !shown {
            return was_shown;
        }
        // The home screen's `LedStrip` in display.slint, binding for binding.
        let look = strip::Look {
            effect: main.get_effect(),
            phase: main.get_led_phase(),
            tint: main.get_live_tint(),
            // `intensity:root.brightness/100`, as Slint works it out.
            intensity: (main.get_brightness() as f64 / 100f64) as f32,
            a: main.get_ribbon_left(),
            b: main.get_ribbon_middle(),
            c: main.get_ribbon_right(),
            mixed: main.get_rainbowish(),
        };
        self.strip.update(&look) || !was_shown
    }

    /// own-strip: lay the strip over one row for the panel: `out` is row `y`
    /// of the screen from column `x0` on, RGB565 with the high byte first.
    /// Does nothing outside [`STRIP`] and while a sheet is in front.
    #[cfg(feature = "own-strip")]
    pub fn strip_over_row(&self, y: usize, x0: usize, out: &mut [u8]) {
        if self.strip.shown {
            self.strip.lay_over(y, x0, out);
        }
    }

    /// own-strip with quick-sheet: bring the preview strip of the LED sheet
    /// up to date, as [`Ui::update_strip`] does the home screen's. Call it
    /// after `draw` / `render`. True if what [`Ui::sheet_strip_over_row`]
    /// lays over the box [`SHEET_STRIP`] has changed: that box then has to
    /// go to the panel again. Never true unless the screen was built
    /// without that strip (build.rs `sheet_strip`).
    ///
    /// Left to the screen, the strip cost about 36 ms of every pass while
    /// the LED sheet was open (2026-12-07): a slider there moved at 114 ms a
    /// frame.
    ///
    /// It may also be called right after the touch that opens the LED
    /// sheet, before the screen has drawn it: the strip is then what the
    /// sheet is going to show (for a picture of the sheet that slides in).
    #[cfg(feature = "own-strip")]
    pub fn update_sheet_strip(&mut self) -> bool {
        let main = &self.main;
        let shown = main.get_sheet_strip_shown();
        let was_shown = core::mem::replace(&mut self.sheet_strip.shown, shown);
        if !shown {
            return was_shown;
        }
        // The values of that strip's own bindings (build.rs `sheet_strip`).
        let look = strip::Look {
            effect: main.get_sheet_strip_effect(),
            phase: main.get_led_phase(),
            tint: main.get_sheet_strip_tint(),
            intensity: main.get_sheet_strip_intensity(),
            a: main.get_sheet_strip_a(),
            b: main.get_sheet_strip_b(),
            c: main.get_sheet_strip_c(),
            mixed: main.get_sheet_strip_mixed(),
        };
        self.sheet_strip.update(&look) || !was_shown
    }

    /// own-strip with quick-sheet: lay the LED sheet's preview strip over
    /// one row for the panel, as [`Ui::strip_over_row`] does the home
    /// screen's. `y` is the row of the screen that `out` was made from: for
    /// a sheet that is being slid, the row where it lies in the frame
    /// buffer, not the one it is sent to. Does nothing outside
    /// [`SHEET_STRIP`] and while the strip is not to be seen.
    #[cfg(feature = "own-strip")]
    pub fn sheet_strip_over_row(&self, y: usize, x0: usize, out: &mut [u8]) {
        if self.sheet_strip.shown {
            self.sheet_strip.lay_over(y, x0, out);
        }
    }

    pub fn set_state(&mut self, state: KeyboardState) {
        if self.state == Some(state) {
            return;
        }
        // The first state is not somebody typing.
        if self.state.is_some() {
            self.activity();
        }
        self.state = Some(state);
        self.main.set_layer(state.layer as i32);
        self.main.set_caps(state.caps_lock);
        self.main.set_ctrl(state.ctrl);
        self.main.set_shift(state.shift);
        self.main.set_alt(state.alt);
        self.main.set_gui(state.gui);
        self.main.set_wpm(state.wpm as i32);
        self.main.set_bridge_host(state.bridge_host as i32);
        self.main.set_bridge_state(state.bridge_state as i32);
    }

    /// "10:24", or "" for "not known" (the start-up state): the typing speed
    /// is then shown in its place. The keyboard has no clock of its own; a
    /// program on the host would have to send the time. Nothing does yet.
    pub fn set_clock(&mut self, text: &str) {
        self.main.set_clock(SharedString::from(text));
    }

    /// Stops the ribbon and every transition (the screen's own switch).
    pub fn set_motion(&mut self, on: bool) {
        self.motion = on;
        self.main.set_motion(on);
    }

    /// The layer has changed and its number is still moving to its place
    /// (245 ms in display.slint; only on the home screen, with motion on).
    pub fn layer_moving(&self) -> bool {
        self.main.get_layer_moving()
    }

    /// own-ribbon: from the next [`Ui::ribbon_look`] on the ribbon stands
    /// still (`true`) or runs again. For whoever leaves the ribbon's frames
    /// out for a moment and does not want it to jump afterwards.
    #[cfg(feature = "own-ribbon")]
    pub fn rest_ribbon(&mut self, rests: bool) {
        self.orbit.rests = rests;
    }

    /// own-ribbon: what the ribbon looks like at `now_ms` (the same clock as
    /// `millis`). The phases advance with real time, at the screen's speed
    /// (`orbit-angle`: 0.8 per 33 ms; `phase`: speed * 0.064 per 33 ms), so a
    /// lower frame rate does not slow the motion down.
    ///
    /// The palette's colours, the drag offset (`yaw`, `pitch`) and the
    /// sheet's position are read from the screen.
    #[cfg(feature = "own-ribbon")]
    pub fn ribbon_look(&mut self, now_ms: u64, strands: u8) -> ribbon::Look {
        let panel = self.main.get_panel();
        let effect = self.main.get_effect() as u8;
        let brightness = self.main.get_brightness();
        let steps = self.orbit.last_ms.map_or(0.0, |last| now_ms.saturating_sub(last) as f32 / 33.0);
        self.orbit.last_ms = Some(now_ms);
        // A ribbon that is told to rest goes on from where it stood, without
        // a jump (`Ui::rest_ribbon`).
        let steps = if self.orbit.rests { 0.0 } else { steps };

        // Typing makes the ribbon run faster; a turned encoder gives it a push
        // that dies away.
        let wpm = self.state.map_or(0.0, |s| s.wpm as f32);
        let typing = (wpm / TYPING_FULL_WPM).min(1.0) * TYPING_BOOST;
        self.orbit.typing += (typing - self.orbit.typing) * (TYPING_FOLLOW * steps).min(1.0);
        let moving = self.motion && panel == 0 && effect != 4 && brightness > 0.0;
        if moving {
            let speed = ORBIT_SPEED * (1.0 + self.orbit.typing) + self.orbit.spin;
            // The spin can run it backwards: keep the phase in 0..18000.
            let phase = (self.orbit.phase + speed * steps) % 18000.0;
            self.orbit.phase = if phase < 0.0 { phase + 18000.0 } else { phase };
        }
        self.orbit.spin *= libm::powf(SPIN_KEEP, steps);
        if self.orbit.spin.abs() < 0.01 {
            self.orbit.spin = 0.0;
        }
        // Only on the home screen. The screen itself lets its LED phase run on
        // the LED sheet as well, for the strip shown there; the ribbon is behind
        // that sheet but for its topmost rows, and redrawing it for them cost
        // 17 ms of every pass on the RP2350 while the sheet was open.
        if self.motion && panel == 0 && effect != 4 && effect != 1 {
            self.orbit.led_phase = (self.orbit.led_phase + self.main.get_speed() * 0.064 * steps) % 360.0;
        }

        let tint = self.main.get_live_tint();
        let scale = |v: u8, by: f32| (v as f32 * by).min(255.0) as u8;
        let tinted = |by: f32| (scale(tint.red(), by), scale(tint.green(), by), scale(tint.blue(), by));
        let rgb = |c: slint::Color| (c.red(), c.green(), c.blue());
        let multiply = self.main.get_ribbon_multiplies();
        let rainbowish = self.main.get_rainbowish();
        let colors = if rainbowish && self.main.get_palette_loops() {
            // The loops: three colours a third of the colour wheel apart,
            // travelling round it with the LED phase. Pastel is the pale
            // one; on the pale screen it needs more colour to show at all.
            let saturation = match (self.main.get_palette(), multiply) {
                (4, false) => 0.42,
                (4, true) => 0.62,
                _ => 1.0,
            };
            let hue = self.orbit.led_phase;
            [hue_rgb(hue, saturation), hue_rgb(hue + 120.0, saturation), hue_rgb(hue + 240.0, saturation)]
        } else if rainbowish {
            [rgb(self.main.get_ribbon_left()), rgb(self.main.get_ribbon_middle()), rgb(self.main.get_ribbon_right())]
        } else {
            // tint, tint.darker(0.25), tint.brighter(0.22)
            [tinted(1.0), tinted(1.0 / 1.25), tinted(1.22)]
        };
        ribbon::Look {
            phase: self.orbit.phase,
            led_phase: self.orbit.led_phase,
            // A drag on the screen pulls the ribbon; the screen lets it swing back.
            dx: self.main.get_yaw(),
            dy: self.main.get_pitch(),
            strands,
            effect,
            // An open sheet dims everything behind it (`#33213c30`).
            intensity: brightness / 100.0 * if panel == 0 { 1.0 } else { 0.81 },
            colors,
            // Where the sheet is right now, also while it slides.
            sheet_top: self.main.get_sheet_top().clamp(0.0, HEIGHT as f32) as u16,
            multiply,
            // The cards are in front of the ribbon: solid ones hide it, the
            // frosted ones of the pale screen let a little through.
            under_cards: if multiply { 70 } else { 0 },
            moving,
        }
    }

    /// The screen's colours: display.slint `themes` (0 Black, the dark screen
    /// for the black case; 1 Clear pink, the pale one for the pink case).
    /// Past the last theme: the last.
    pub fn set_theme(&mut self, theme: u8) {
        self.main.set_theme(self.theme_in_range(theme));
    }

    /// How many themes the screen has.
    pub fn theme_count(&self) -> u8 {
        self.main.get_theme_count().clamp(1, u8::MAX as i32) as u8
    }

    fn theme_in_range(&self, theme: u8) -> i32 {
        theme.min(self.theme_count() - 1) as i32
    }

    /// How many names a layer can be given.
    pub fn layer_name_count(&self) -> u8 {
        self.main.get_layer_name_count().clamp(1, u8::MAX as i32) as u8
    }

    /// The rainbow's colours: 0 Arcade, 1 Tropical, 2 Ice, 3 Sakura, 4 Pastel, 5 Gaming.
    pub fn set_flow(&mut self, flow: u8) {
        self.main.set_flow(flow.min(3) as i32);
    }

    pub fn set_palette(&mut self, palette: u8) {
        self.main.set_palette(palette.min(5) as i32);
    }

    /// The LED effect, also settable from the keyboard side.
    pub fn set_led_effect(&mut self, effect: u8) {
        self.main.set_effect(effect.min(EFFECT_MAX) as i32);
    }

    /// The open sheet shows its first page, as it does whenever it is
    /// opened (not the list of effects, the colour editor, another zone).
    pub fn sheet_plain(&self) -> bool {
        self.main.get_sheet_plain()
    }

    /// A finger is pulling the open sheet down by its head.
    pub fn sheet_pulled(&self) -> bool {
        self.main.get_sheet_pulled()
    }

    /// 0 home, 1 trackball, 2 encoder, 3 LED sheet, 4 display sheet.
    pub fn panel(&self) -> u8 {
        self.main.get_panel() as u8
    }

    pub fn set_panel(&mut self, panel: u8) {
        self.main.set_panel(panel as i32);
    }

    /// One detent of the centre encoder. What it sends to the computer is the
    /// keymap's business; here the ribbon answers it, and on the LED settings
    /// layer it sets the LEDs' brightness.
    pub fn encoder_turned(&mut self, delta: i8) {
        self.activity();
        self.main.invoke_turn(delta as i32);
        self.spin_ribbon(delta);
    }

    /// One detent of the left encoder: the ribbon again, and on the LED
    /// settings layer the speed of the LEDs' effect.
    pub fn left_encoder_turned(&mut self, delta: i8) {
        self.activity();
        self.main.invoke_turn_left(delta as i32);
        self.spin_ribbon(delta);
    }

    /// The ribbon runs forwards or backwards for a moment.
    fn spin_ribbon(&mut self, delta: i8) {
        #[cfg(feature = "own-ribbon")]
        {
            self.orbit.spin = (self.orbit.spin + delta as f32 * CLICK_SPIN).clamp(-4.0 * CLICK_SPIN, 4.0 * CLICK_SPIN);
        }
        #[cfg(not(feature = "own-ribbon"))]
        let _ = delta;
    }

    /// A CPI key from the keymap: the next preset up or down ([`cpi_step`]).
    pub fn cpi_key(&mut self, up: bool) {
        let cpi = self.main.get_cpi().clamp(0, u16::MAX as i32) as u16;
        self.main.set_cpi(cpi_step(cpi, up) as i32);
    }

    /// The keymap's Scroll toggle key: the Trackball sheet's Pointer / Scroll.
    pub fn toggle_scroll_ball(&mut self) {
        self.main.set_scroll_ball(!self.main.get_scroll_ball());
    }

    /// The keymap's Auto mouse key: the Trackball sheet's switch.
    pub fn toggle_auto_mouse(&mut self) {
        self.main.set_auto_mouse(!self.main.get_auto_mouse());
    }

    /// The trackball moved by this many counts (right and down positive):
    /// the ribbon leans that way and swings back.
    pub fn trackball_moved(&mut self, dx: i16, dy: i16) {
        self.activity();
        self.main.invoke_nudge(dx as f32 * BALL_PUSH, dy as f32 * BALL_PUSH);
    }

    /// Somebody is using the keyboard: the idle time starts again. Touch,
    /// state changes and the encoder count by themselves; call this for
    /// anything else (key presses the screen does not show, the trackball).
    pub fn activity(&mut self) {
        self.light.last_activity_ms = (self.millis)();
    }

    /// What the panel's brightness should be now: 0 = display off, otherwise
    /// 1..=255. From the screen's display settings and the idle time. Call it
    /// once per pass of the display loop, before `asleep`.
    pub fn panel_level(&mut self) -> u8 {
        let now = (self.millis)();
        let idle_s = now.saturating_sub(self.light.last_activity_ms) / 1000;
        let full = self.main.get_screen_brightness().clamp(5, 100) as f32 * 2.55;
        let after = |seconds: i32| (seconds > 0).then_some(seconds as u64);
        let target = match (after(self.main.get_dim_after()), after(self.main.get_sleep_after())) {
            (_, Some(off)) if idle_s >= off => 0.0,
            (Some(dim), _) if idle_s >= dim => (full * DIMMED).max(3.0),
            _ => full,
        };
        let elapsed = now.saturating_sub(self.light.updated_ms) as f32;
        self.light.updated_ms = now;
        self.light.shown = if target >= self.light.shown {
            target
        } else {
            (self.light.shown - 255.0 * elapsed / FADE_MS).max(target)
        };
        self.light.settled = self.light.shown == target;
        self.light.resting = target < full;
        if self.light.shown <= 0.0 { 0 } else { (self.light.shown + 0.5).clamp(1.0, 255.0) as u8 }
    }

    /// The panel is off (as of the last `panel_level`): nothing needs drawing.
    pub fn asleep(&self) -> bool {
        self.light.shown <= 0.0
    }

    /// The panel is dimmed or off because nobody used the keyboard (as of the
    /// last `panel_level`).
    pub fn resting(&self) -> bool {
        self.light.resting
    }

    /// The brightness is still on its way down: `panel_level` wants calling
    /// again soon.
    pub fn light_changing(&self) -> bool {
        !self.light.settled
    }

    pub fn settings(&self) -> Settings {
        let tint = self.main.get_tint();
        // The screen gives no other; should it, the defaults.
        let roles = (u8::try_from(self.main.get_scroll_layer()).ok(), self.main.get_mouse_layer().clamp(0, 255) as u8);
        let (scroll_layer, mouse_layer) = if layer_roles_ok(roles.0, roles.1) { roles } else { DEFAULT_LAYER_ROLES };
        let names = self.main.get_layer_names();
        Settings {
            cpi: self.main.get_cpi() as u16,
            scroll_ball: self.main.get_scroll_ball(),
            invert_y: self.main.get_invert(),
            scroll_speed: self.main.get_scroll_speed().clamp(1, 5) as u8,
            pan: self.main.get_pan(),
            auto_mouse: self.main.get_auto_mouse(),
            auto_mouse_wait: self.main.get_auto_mouse_wait().clamp(0, 4) as u8,
            scroll_layer,
            mouse_layer,
            layer_names: core::array::from_fn(|layer| names.row_data(layer).unwrap_or(0).clamp(0, u8::MAX as i32) as u8),
            led_effect: self.main.get_effect().clamp(0, EFFECT_MAX as i32) as u8,
            led_rgb: (tint.red(), tint.green(), tint.blue()),
            led_tint_from: self.main.get_tint_from().clamp(0, TINT_FROM_MAX as i32) as u8,
            led_brightness: self.main.get_brightness() as u8,
            led_speed: self.main.get_speed() as u8,
            led_flow: self.main.get_flow().clamp(0, 3) as u8,
            palette: self.main.get_palette() as u8,
            theme: self.main.get_theme() as u8,
            screen_brightness: self.main.get_screen_brightness().clamp(5, 100) as u8,
            dim_after_s: self.main.get_dim_after().clamp(0, u16::MAX as i32) as u16,
            off_after_s: self.main.get_sleep_after().clamp(0, u16::MAX as i32) as u16,
            side: Zone {
                own: self.main.get_side_own(),
                light: light(
                    self.main.get_side_effect(),
                    (self.main.get_side_tint(), self.main.get_side_tint_from()),
                    self.main.get_side_brightness(),
                    self.main.get_side_speed(),
                    self.main.get_side_palette(),
                    self.main.get_side_flow(),
                ),
            },
            ball: Zone {
                own: self.main.get_ball_own(),
                light: light(
                    self.main.get_ball_effect(),
                    (self.main.get_ball_tint(), self.main.get_ball_tint_from()),
                    self.main.get_ball_brightness(),
                    self.main.get_ball_speed(),
                    self.main.get_ball_palette(),
                    self.main.get_ball_flow(),
                ),
            },
        }
    }

    /// Set every sheet at once: for what was stored, at start-up.
    pub fn apply(&mut self, settings: &Settings) {
        let m = &self.main;
        m.set_cpi(settings.cpi as i32);
        m.set_scroll_ball(settings.scroll_ball);
        m.set_invert(settings.invert_y);
        m.set_scroll_speed(settings.scroll_speed.clamp(1, 5) as i32);
        m.set_pan(settings.pan);
        m.set_auto_mouse(settings.auto_mouse);
        m.set_auto_mouse_wait(settings.auto_mouse_wait.min(4) as i32);
        let (scroll, mouse) = if layer_roles_ok(settings.scroll_layer, settings.mouse_layer) {
            (settings.scroll_layer, settings.mouse_layer)
        } else {
            DEFAULT_LAYER_ROLES
        };
        m.set_scroll_layer(scroll.map_or(-1, i32::from));
        m.set_mouse_layer(mouse as i32);
        let last = self.layer_name_count() - 1;
        let names = settings.layer_names.map(|name| name.min(last) as i32);
        m.set_layer_names(ModelRc::new(VecModel::from(alloc::vec::Vec::from(names))));
        m.set_effect(settings.led_effect.min(EFFECT_MAX) as i32);
        m.set_tint_from(settings.led_tint_from.min(TINT_FROM_MAX) as i32);
        let (r, g, b) = settings.led_rgb;
        m.set_tint(slint::Color::from_rgb_u8(r, g, b));
        m.set_brightness(settings.led_brightness as f32);
        m.set_speed(settings.led_speed as f32);
        m.set_flow(settings.led_flow.min(3) as i32);
        m.set_palette(settings.palette as i32);
        m.set_theme(self.theme_in_range(settings.theme));
        m.set_screen_brightness(settings.screen_brightness as i32);
        m.set_dim_after(settings.dim_after_s as i32);
        m.set_sleep_after(settings.off_after_s as i32);
        let colour = |(r, g, b): (u8, u8, u8)| slint::Color::from_rgb_u8(r, g, b);
        let side = settings.side;
        m.set_side_own(side.own);
        m.set_side_effect(side.light.effect.min(EFFECT_MAX) as i32);
        m.set_side_tint_from(side.light.tint_from.min(TINT_FROM_MAX) as i32);
        m.set_side_tint(colour(side.light.rgb));
        m.set_side_brightness(side.light.brightness.min(100) as f32);
        m.set_side_speed(side.light.speed.min(100) as f32);
        m.set_side_palette(side.light.palette.min(5) as i32);
        m.set_side_flow(side.light.flow.min(3) as i32);
        let ball = settings.ball;
        m.set_ball_own(ball.own);
        m.set_ball_effect(ball.light.effect.min(EFFECT_MAX) as i32);
        m.set_ball_tint_from(ball.light.tint_from.min(TINT_FROM_MAX) as i32);
        m.set_ball_tint(colour(ball.light.rgb));
        m.set_ball_brightness(ball.light.brightness.min(100) as f32);
        m.set_ball_speed(ball.light.speed.min(100) as f32);
        m.set_ball_palette(ball.light.palette.min(5) as i32);
        m.set_ball_flow(ball.light.flow.min(3) as i32);
    }

    pub fn touch(&mut self, touch: Touch) {
        self.activity();
        // A touch on a dark panel must not press what cannot be seen: from
        // its first contact to its release it only wakes the panel.
        if matches!(touch, Touch::Down { .. }) {
            self.light.waking_touch = self.asleep();
        }
        if self.light.waking_touch {
            if matches!(touch, Touch::Up { .. }) {
                self.light.waking_touch = false;
            }
            return;
        }
        let at = |x: u16, y: u16| LogicalPosition::new(x as f32, y as f32);
        let button = PointerEventButton::Left;
        match touch {
            Touch::Down { x, y } => self.dispatch(WindowEvent::PointerPressed { position: at(x, y), button }),
            Touch::Move { x, y } => self.dispatch(WindowEvent::PointerMoved { position: at(x, y) }),
            Touch::Up { x, y } => {
                self.dispatch(WindowEvent::PointerReleased { position: at(x, y), button });
                // A finger that lifts is gone; a mouse would still hover.
                self.dispatch(WindowEvent::PointerExited);
            }
        }
    }

    fn dispatch(&self, event: WindowEvent) {
        let _ = self.window.dispatch_event_with_result(event);
    }

    /// Advance timers and animations and, if anything changed, redraw that
    /// part of `buffer` ([`PIXELS`] long, [`WIDTH`] per row, always the same
    /// buffer). Returns the bounding box of what was redrawn.
    pub fn draw(&mut self, buffer: &mut [Rgb565Pixel]) -> Option<Dirty> {
        self.advance();
        self.render(buffer)
    }

    /// The first half of [`Ui::draw`]: timers and animations.
    pub fn advance(&mut self) {
        slint::platform::update_timers_and_animations();
    }

    /// The second half of [`Ui::draw`]: redraw what changed.
    pub fn render(&mut self, buffer: &mut [Rgb565Pixel]) -> Option<Dirty> {
        assert_eq!(buffer.len(), PIXELS);
        #[cfg(feature = "own-backdrop")]
        let (whole, ground, sheet) = {
            self.update_backdrop();
            let whole = core::mem::take(&mut self.backdrop.redraw);
            if whole {
                self.window.request_redraw();
            }
            // quick-sheet: a sheet is open on a picture of the ground. The
            // screen then draws neither the veil in the sheet's box nor the
            // sheet's own ground; both come from that picture with the two
            // drawn onto it. That one is made here: ahead of time, once the
            // ground has been shown for a while, or now if a sheet is there.
            #[cfg(feature = "quick-sheet")]
            let covers = self.backdrop.shown.is_some() && self.main.get_sheet_covers();
            #[cfg(feature = "quick-sheet")]
            let due = covers
                || (self.backdrop.shown.is_some()
                    && (self.millis)().saturating_sub(self.backdrop.since) >= SHEET_PICTURE_AFTER_MS);
            #[cfg(feature = "quick-sheet")]
            if let Some(picture) = self.backdrop.pictures.last_mut().filter(|picture| due && picture.with_sheet.is_none()) {
                let mut scene = alloc::vec![Rgb565Pixel(0); PIXELS].into_boxed_slice();
                let ground = Some(&picture.ground[..]);
                let window = &self.sheet_scene.0;
                window.request_redraw();
                window.draw_if_needed(|renderer| {
                    renderer.render_into_buffer(&mut Grounded { frame: &mut scene, ground, sheet: None });
                });
                picture.with_sheet = Some(scene);
            }
            // The picture shown is the one used last.
            let shown = self.backdrop.shown.and(self.backdrop.pictures.last());
            let ground = shown.map(|picture| &picture.ground[..]);
            #[cfg(feature = "quick-sheet")]
            let sheet = shown.filter(|_| covers).and_then(|picture| picture.with_sheet.as_deref());
            #[cfg(not(feature = "quick-sheet"))]
            let sheet = None;
            (whole, ground, sheet)
        };
        let mut dirty = None;
        let mut redrawn = self.redrawn.take();
        if let Some(redrawn) = redrawn.as_mut() {
            redrawn.clear();
        }
        self.window.draw_if_needed(|renderer| {
            #[cfg(feature = "own-backdrop")]
            let region = {
                if whole {
                    // The screen knows of nothing to redraw (its ground is not
                    // its own). Changing the kind of buffer makes the renderer
                    // forget what it has drawn where, so it draws everything.
                    renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
                    renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
                }
                renderer.render_into_buffer(&mut Grounded { frame: &mut *buffer, ground, sheet })
            };
            #[cfg(not(feature = "own-backdrop"))]
            let region = renderer.render(buffer, WIDTH);
            let (origin, size) = (region.bounding_box_origin(), region.bounding_box_size());
            if size.width > 0 && size.height > 0 {
                dirty = Some(Dirty {
                    x: origin.x.max(0) as u16,
                    y: origin.y.max(0) as u16,
                    width: size.width as u16,
                    height: size.height as u16,
                });
                if let Some(redrawn) = redrawn.as_mut() {
                    redrawn.extend(region.iter().map(|(origin, size)| Dirty {
                        x: origin.x.max(0) as u16,
                        y: origin.y.max(0) as u16,
                        width: size.width as u16,
                        height: size.height as u16,
                    }));
                }
            }
        });
        self.redrawn = redrawn;
        dirty
    }

    /// From now on keep what each [`Ui::render`] redraws, for
    /// [`Ui::redrawn`] (examples/layer_probe.rs; the firmware has no use for
    /// it and does not pay for it).
    pub fn watch_redrawn(&mut self) {
        self.redrawn.get_or_insert_with(alloc::vec::Vec::new);
    }

    /// What the last [`Ui::render`] (or [`Ui::draw`]) redrew, as rectangles
    /// that do not overlap; the box it returned is the one around them all.
    /// Empty if it redrew nothing, or if [`Ui::watch_redrawn`] was not called.
    pub fn redrawn(&self) -> &[Dirty] {
        self.redrawn.as_deref().unwrap_or(&[])
    }

    /// How long the caller may sleep before the next `draw`: `None` = until
    /// new state or touch arrives; zero = an animation is running.
    pub fn idle_time(&self) -> Option<Duration> {
        if self.window.has_active_animations() {
            return Some(Duration::ZERO);
        }
        slint::platform::duration_until_next_timer_update()
    }
}

#[cfg(test)]
mod cpi_key_tests {
    use super::cpi_step;

    #[test]
    fn cpi_keys_step_between_the_presets() {
        assert_eq!(cpi_step(800, true), 1200);
        assert_eq!(cpi_step(800, false), 400);
        // Off the presets (set on the screen): the nearest one that way.
        assert_eq!(cpi_step(1000, true), 1200);
        assert_eq!(cpi_step(1000, false), 800);
        assert_eq!(cpi_step(200, true), 400);
        assert_eq!(cpi_step(3200, false), 1600);
        // At the ends the CPI stays.
        assert_eq!(cpi_step(1600, true), 1600);
        assert_eq!(cpi_step(400, false), 400);
        assert_eq!(cpi_step(3200, true), 3200);
        assert_eq!(cpi_step(200, false), 200);
    }
}
