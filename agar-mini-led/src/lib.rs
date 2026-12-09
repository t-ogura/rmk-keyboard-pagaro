//! The colour of every key LED for the effects the screen offers (Light
//! studio: Rainbow in six kinds, Solid, Breathing, Wave, Comet, Reactive,
//! Off), and what a current limit needs to scale them (`dim_to`).
//!
//! Only arithmetic: no hardware, and not the limit's figures (the firmware
//! knows what the LED rail may draw, src/led.rs there). The colours
//! are the screen's own (ui-lab/slint/display.slint, the dark set), so that
//! the keys and the ribbon on the screen match.
//!
//! NOT SEEN ON REAL LEDS.

#![cfg_attr(not(test), no_std)]

/// 36 key LEDs, then 8 optional side LEDs behind a solder jumper.
pub const KEY_LED_COUNT: usize = 44;

/// (row, column) of the key each LED of the chain sits under, in chain order.
/// The chain snakes: right half top row left to right, back along the next
/// row, ..., so an LED's number says little about where it is; `place` does.
///
/// From the hardware notes (reports/main_netlist.md, "Key-LED chain order",
/// SWrc = row r, column c), where it is marked PROVISIONAL (N-14), though the
/// routed board was checked against it ("36 LEDs walked"). If the board's
/// chain differs, only this table changes.
pub const CHAIN: [(u8, u8); 36] = [
    (0, 5), (0, 6), (0, 7), (0, 8), (0, 9),
    (1, 9), (1, 8), (1, 7), (1, 6), (1, 5),
    (2, 5), (2, 6), (2, 7), (2, 8), (2, 9),
    (3, 9), (3, 6), (3, 5), (3, 3), (3, 2), (3, 0),
    (2, 0), (2, 1), (2, 2), (2, 3), (2, 4),
    (1, 4), (1, 3), (1, 2), (1, 1), (1, 0),
    (0, 0), (0, 1), (0, 2), (0, 3), (0, 4),
];

// Where things are on the main board, in mm, as KiCad has them (x to the
// right, y towards the front edge). Read from hardware/main/main.kicad_pcb
// of the hand-over folder on 2026-11-30; a moved footprint there means new
// numbers here.

/// Key to key.
const PITCH_MM: f32 = 19.05;
/// The centre of SW00, the top left key. The LED sits a little behind its
/// key's centre, every one by the same amount, so the centres serve.
const FIRST_KEY_MM: (f32, f32) = (39.525, 39.525);
/// The centre of column 5: the two halves are four key widths apart.
const RIGHT_HALF_MM: f32 = 191.925;
/// The bottom row's keys are not under the columns they are wired to.
const BOTTOM_ROW_MM: [Option<f32>; 10] =
    [Some(70.48125), None, Some(115.725), Some(134.775), None, Some(172.875), Some(191.925), None, None, Some(244.3125)];
/// LED37..LED44, in chain order (reports/main_netlist.md, LED_S0..LED_S7):
/// up the left edge, along the back edge, down the right edge.
const SIDE_MM: [(f32, f32); KEY_LED_COUNT - CHAIN.len()] = [
    (31.853, 68.058),
    (32.926, 32.866),
    (78.867, 31.853),
    (128.867, 31.853),
    (178.867, 31.853),
    (228.867, 31.853),
    (274.784, 32.926),
    (275.797, 68.142),
];
/// The middle of the notch the trackball sits in (reports/
/// main_outline_import.md: x 176.05..196.00 from the board's left edge,
/// which is at 30.0 here; open to the front edge). That the ball is in the
/// middle of its notch is ASSUMED; y is for pictures only.
pub const TRACKBALL_MM: (f32, f32) = (216.025, 96.9);

/// Where an LED of the chain is on the board, in mm. `None` past the chain.
pub fn place_mm(led: usize) -> Option<(f32, f32)> {
    let Some(&(row, column)) = CHAIN.get(led) else {
        return SIDE_MM.get(led.wrapping_sub(CHAIN.len())).copied();
    };
    let x = if row == 3 {
        BOTTOM_ROW_MM[column as usize]?
    } else if column < 5 {
        FIRST_KEY_MM.0 + PITCH_MM * column as f32
    } else {
        RIGHT_HALF_MM + PITCH_MM * (column - 5) as f32
    };
    Some((x, FIRST_KEY_MM.1 + PITCH_MM * row as f32))
}

/// mm across the board to the effects' scale: 0.0 = the leftmost keys'
/// centres, 1.0 = the rightmost keys'.
pub fn across(x_mm: f32) -> f32 {
    (x_mm - FIRST_KEY_MM.0) / (RIGHT_HALF_MM + 4.0 * PITCH_MM - FIRST_KEY_MM.0)
}

/// Where the LED is across the keyboard, measured on the board: 0.0 = the
/// leftmost keys, 1.0 = the rightmost. The side LEDs on the left and right
/// edges are a little outside that. Past the chain: the middle.
pub fn position(led: usize) -> f32 {
    place_mm(led).map_or(0.5, |(x, _)| across(x))
}

/// A place on the board on the effects' scale: `x` as `across`, `y` in the
/// same unit from the top row's centres towards the front (so the bottom
/// row is at 0.25, and a slope of one is 45 degrees on the board).
fn scaled((x_mm, y_mm): (f32, f32)) -> (f32, f32) {
    (across(x_mm), across(y_mm - FIRST_KEY_MM.1 + FIRST_KEY_MM.0))
}

/// Where the LED is, on the effects' scale. Past the chain: the middle.
pub fn place(led: usize) -> (f32, f32) {
    place_mm(led).map_or(MIDDLE, scaled)
}

/// The trackball on the same scale.
pub fn trackball_place() -> (f32, f32) {
    scaled(TRACKBALL_MM)
}

/// The middle of the keys: of the four rows and of the ten columns.
const MIDDLE: (f32, f32) = (0.5, 0.125);

/// The directions an effect can travel in (`Settings::flow`).
pub const FLOWS: u8 = 4;

/// Where a place is along the way the effect travels: what `colour` takes
/// as its `x`. The keys cover about 0.0..=1.0 in every direction, so the
/// colours are spread about as far in each.
///
/// 0 across (left to right), 1 slanted (45 degrees on the board), 2 rows
/// (back to front), 3 ripple (rings around the middle, moving outwards).
pub fn along(flow: u8, (x, y): (f32, f32)) -> f32 {
    match flow {
        1 => (x + y) * 0.8,
        2 => y * 4.0,
        3 => {
            let (dx, dy) = (x - MIDDLE.0, y - MIDDLE.1);
            // Outwards: the other way along the scale.
            -2.0 * libm::sqrtf(dx * dx + dy * dy)
        }
        _ => x,
    }
}

pub type Rgb = (u8, u8, u8);

/// The effects: 0 rainbow, 1 solid, 2 breathing, 3 wave, 4 off, 5 comet (a
/// light with a tail runs over the keys), 6 reactive (a pressed key lights
/// up and fades), 7 heatmap (the more a key is pressed, the hotter its
/// colour).
pub const EFFECTS: u8 = 8;
const COMET: u8 = 5;
const REACTIVE: u8 = 6;
const HEAT: u8 = 7;

/// Where the colour of Solid, Breathing, Wave, Comet and Reactive comes from
/// (`Settings::tint_from`): the tint; the layer that is up (`LAYER_TINTS`;
/// layer 0: the tint); the rainbow of `Settings::palette`, each LED the
/// colour of its place; how fast one is typing (`wpm_tint`).
pub const FROM_TINT: u8 = 0;
pub const FROM_LAYER: u8 = 1;
pub const FROM_RAINBOW: u8 = 2;
pub const FROM_WPM: u8 = 3;
pub const TINT_SOURCES: u8 = 4;

/// The colours of layers 1.. for a light that is set to show the layer;
/// layer 0 has the light's own colour. Chosen to be told apart at a glance,
/// not taken from anywhere.
pub const LAYER_TINTS: [Rgb; 7] = [
    (0x3c, 0xd8, 0xff), // 1 sky blue
    (0xff, 0xa0, 0x30), // 2 orange
    (0x5c, 0xff, 0x7a), // 3 green
    (0xff, 0x5f, 0xa2), // 4 pink
    (0xf2, 0xf2, 0xff), // 5 white
    (0xff, 0xe0, 0x40), // 6 yellow
    (0xff, 0x40, 0x40), // 7 red
];

/// At this many words per minute and above the colour is the hottest.
pub const WPM_FULL: u16 = 120;

/// The colour for a typing speed: blue at rest, then cyan, green, yellow,
/// and red at `WPM_FULL` (the screen: `hsv(220 - 220 * wpm / 120, 1, 1)`).
pub fn wpm_tint(wpm: u16) -> Rgb {
    hue_rgb(220.0 - 220.0 * wpm.min(WPM_FULL) as f32 / WPM_FULL as f32, 1.0)
}

/// What the Light studio sheet of the screen sets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    /// See `EFFECTS`.
    pub effect: u8,
    /// The rainbow's kind: 0 Arcade, 1 Tropical, 2 Ice, 3 Sakura, 4 Pastel, 5 Gaming.
    pub palette: u8,
    /// The colour of Solid, Breathing, Wave, Comet and Reactive.
    pub tint: Rgb,
    /// 0..=100.
    pub brightness: u8,
    /// 0..=100: how fast the effect moves. Reactive: how soon a key fades.
    /// Heatmap: how soon the keys cool.
    pub speed: u8,
    /// The way Rainbow, Wave and Comet travel over the keys: see `along`.
    /// Reactive: 3 = a ring spreads from the pressed key, anything else =
    /// the key itself lights up.
    pub flow: u8,
    /// `FROM_TINT` ..: what stands in for `tint`.
    pub tint_from: u8,
}

impl Settings {
    /// What the screen starts with.
    pub const DEFAULT: Self =
        Self { effect: 0, palette: 0, tint: (189, 124, 255), brightness: 70, speed: 45, flow: 0, tint_from: FROM_TINT };

    /// Nothing is lit.
    pub fn dark(&self) -> bool {
        self.effect == 4 || self.effect >= EFFECTS || self.brightness == 0
    }

    /// The colours change with time (otherwise one frame is enough).
    /// Reactive and Heatmap count at any speed: a key may be pressed at any
    /// moment.
    pub fn animated(&self) -> bool {
        !self.dark() && self.effect != 1 && (self.speed > 0 || matches!(self.effect, REACTIVE | HEAT))
    }

    /// These settings as they are right now, while `layer` is up and the
    /// typing speed is `wpm`: a colour that comes from the layer or from the
    /// typing speed is put in the tint's place. (The rainbow's is not one
    /// colour; `colour` and `light` see to that.)
    pub fn now(self, layer: u8, wpm: u16) -> Self {
        match (self.tint_from, layer) {
            (FROM_LAYER, 1..) => {
                Self { tint: LAYER_TINTS[(layer as usize - 1) % LAYER_TINTS.len()], tint_from: FROM_TINT, ..self }
            }
            (FROM_WPM, _) => Self { tint: wpm_tint(wpm), tint_from: FROM_TINT, ..self },
            (FROM_RAINBOW, _) => self,
            _ => Self { tint_from: FROM_TINT, ..self },
        }
    }

    /// LEDs are at times dimmer than the effect's full colour: what a
    /// current limit has to reckon with, so that it does not turn a dim
    /// moment up (see `frame_zones`).
    fn dims(&self) -> bool {
        matches!(self.effect, 2 | 3 | COMET | REACTIVE)
    }
}

/// What the keys have been doing: the ones pressed a moment ago, for the
/// reactive effect, and how much each has been pressed, for the heatmap.
#[derive(Clone, Copy, Debug)]
pub struct Presses {
    /// The LED under the key, and for how long it has been since the press.
    list: [(u8, u32); Self::KEPT],
    /// One for every press of the key, cooling with time. By LED.
    heat: [f32; CHAIN.len()],
}

impl Presses {
    /// As many presses are remembered; a further one replaces the oldest.
    /// At ten keys a second and the slowest fade (1.2 s) a few are cut short.
    const KEPT: usize = 8;
    const GONE: u32 = u32::MAX;
    /// With fewer presses than this on the most used key, the heatmap does
    /// not reach its hottest colour: one press is not yet "often".
    const HOT: f32 = 4.0;

    pub const fn new() -> Self {
        Self { list: [(0, Self::GONE); Self::KEPT], heat: [0.0; CHAIN.len()] }
    }

    /// The key at `row`, `column` of the matrix went down. Positions without
    /// an LED (the encoders' push switches) are ignored.
    pub fn press(&mut self, row: u8, column: u8) {
        let Some(led) = CHAIN.iter().position(|&key| key == (row, column)) else { return };
        let again = self.list.iter().position(|&(l, age)| l == led as u8 && age != Self::GONE);
        let slot = again.unwrap_or_else(|| (0..Self::KEPT).max_by_key(|&i| self.list[i].1).unwrap_or(0));
        self.list[slot] = (led as u8, 0);
        // Far below where an f32 stops counting by ones.
        self.heat[led] = (self.heat[led] + 1.0).min(1_000_000.0);
    }

    /// Time went by. `speed` (0..=100, the keys' `Settings::speed`) is how
    /// soon the heatmap cools: the heat halves in ten minutes at 0, in about
    /// a minute at 45, in five seconds at 100.
    pub fn tick(&mut self, elapsed_ms: u32, speed: u8) {
        for (_, age) in &mut self.list {
            *age = age.saturating_add(elapsed_ms);
        }
        // 600 s * (5 / 600) ^ (speed / 100)
        let half_life_ms = 600_000.0 * libm::powf(5.0 / 600.0, speed.min(100) as f32 / 100.0);
        let keep = libm::powf(0.5, elapsed_ms as f32 / half_life_ms);
        for heat in &mut self.heat {
            *heat *= keep;
        }
    }

    /// How long a press shows: 1.2 s at speed 0, 0.3 s at speed 100.
    fn life_ms(speed: u8) -> f32 {
        1200.0 - 9.0 * speed.min(100) as f32
    }

    /// How strongly the presses light the LED at `place` (`led`: its number
    /// in the chain, if it is under a key), 0.0..=1.0.
    fn level(&self, settings: &Settings, place: (f32, f32), led: Option<usize>) -> f32 {
        let life = Self::life_ms(settings.speed);
        let mut level = 0.0f32;
        for &(pressed, age) in &self.list {
            let t = age as f32 / life;
            if age == Self::GONE || t >= 1.0 {
                continue;
            }
            let by = if settings.flow == 3 {
                // A ring that grows to about seven keys' width and fades.
                let (px, py) = self::place(pressed as usize);
                let far = libm::sqrtf((place.0 - px) * (place.0 - px) + (place.1 - py) * (place.1 - py));
                (1.0 - libm::fabsf(far - t * RING_REACH) / RING_WIDTH).max(0.0) * (1.0 - t)
            } else if led.is_none_or(|led| led >= CHAIN.len() || led == pressed as usize) {
                // The key itself. A light that is under no key (side LEDs,
                // the trackball) answers every key.
                (1.0 - t) * (1.0 - t)
            } else {
                0.0
            };
            level = level.max(by);
        }
        level
    }

    /// How much the key at the LED has been pressed against the most used
    /// key, 0.0..=1.0. A light under no key goes with the key nearest to it.
    fn warmth(&self, place: (f32, f32), led: Option<usize>) -> f32 {
        let key = led.filter(|&led| led < CHAIN.len()).unwrap_or_else(|| {
            let far = |key: usize| {
                let (x, y) = self::place(key);
                (x - place.0) * (x - place.0) + (y - place.1) * (y - place.1)
            };
            (0..CHAIN.len()).min_by(|&a, &b| far(a).total_cmp(&far(b))).unwrap_or(0)
        });
        let hottest = self.heat.iter().fold(Self::HOT, |hottest, &heat| hottest.max(heat));
        self.heat[key] / hottest
    }
}

impl Default for Presses {
    fn default() -> Self {
        Self::new()
    }
}

/// How far a reactive ring travels and how wide it is, on the effects' scale
/// (a key is 0.083 wide).
const RING_REACH: f32 = 0.6;
const RING_WIDTH: f32 = 0.09;

/// The effect's clock: degrees, 0..360. Same pace as the screen's `phase`
/// (speed * 0.064 degrees per 33 ms), so speed 45 goes round in about 4 s.
pub fn advance(phase: f32, speed: u8, elapsed_ms: u32) -> f32 {
    (phase + speed as f32 * 0.064 * elapsed_ms as f32 / 33.0) % 360.0
}

/// Left, middle and right colour of the four rainbows that keep their colours.
const RAINBOWS: [[Rgb; 3]; 4] = [
    [(0xff, 0x39, 0xac), (0x65, 0x43, 0xff), (0x15, 0xef, 0xec)], // Arcade
    [(0xff, 0x53, 0x5c), (0xff, 0xbe, 0x36), (0x77, 0xff, 0xe1)], // Tropical
    [(0x3c, 0xf1, 0xff), (0x41, 0x91, 0xff), (0xdc, 0x8e, 0xff)], // Ice
    [(0xff, 0x5f, 0xa2), (0xff, 0xdb, 0xe8), (0xf5, 0x8f, 0xd6)], // Sakura: a pale, nearly white pink in the middle
];

/// The rainbow of `palette` at `x` along its way.
fn rainbow(palette: u8, x: f32, phase: f32) -> Rgb {
    match palette {
        // The loops: the colour wheel itself travels across the keys.
        4 => hue_rgb(phase + x * 180.0, 0.5),
        5 => hue_rgb(phase + x * 180.0, 1.0),
        // The others: their three colours, left to right and back, so
        // that the pattern has no seam when it slides.
        kind => {
            let stops = &RAINBOWS[(kind as usize).min(RAINBOWS.len() - 1)];
            let along = x * 0.5 + phase / 360.0;
            let along = along - libm::floorf(along);
            gradient(stops, 1.0 - libm::fabsf(2.0 * along - 1.0))
        }
    }
}

/// The colour the effect has at its fullest at `x`: the tint, or what
/// stands in for it.
fn full(settings: &Settings, x: f32, phase: f32) -> Rgb {
    if settings.tint_from == FROM_RAINBOW { rainbow(settings.palette, x, phase) } else { settings.tint }
}

fn dim((r, g, b): Rgb, by: f32) -> Rgb {
    ((r as f32 * by) as u8, (g as f32 * by) as u8, (b as f32 * by) as u8)
}

/// The colour of an LED at `x` along the effect's way (`along`; 0.0 left
/// ..= 1.0 right when it travels across) when the effect's clock is at
/// `phase` degrees. Full strength: `brightness` is not applied. A colour
/// from the layer or the typing speed: see `Settings::now`.
pub fn colour(settings: &Settings, x: f32, phase: f32) -> Rgb {
    let by = match settings.effect {
        0 => return rainbow(settings.palette, x, phase),
        1 => return full(settings, x, phase),
        2 => 0.55 + 0.45 * libm::sinf(phase.to_radians()),
        3 => 0.52 + 0.48 * libm::sinf((phase + x * 448.0).to_radians()),
        COMET => {
            // The head goes the way the rainbow's colours go, twice per turn
            // of the clock; behind it the tail fades, ahead of it is dark.
            // 0.75: a little less than one comet on the keys at a time.
            let behind = phase / 180.0 + x * 0.75;
            let behind = behind - libm::floorf(behind);
            (1.0 - behind) * (1.0 - behind) * (1.0 - behind)
        }
        // Reactive and Heatmap need the presses: `light`.
        _ => return (0, 0, 0),
    };
    dim(full(settings, x, phase), by)
}

/// The colour of the light at `place` (`led`: its number in the chain, if it
/// is one of the chain's), for every effect. Full strength, as `colour`.
pub fn light(settings: &Settings, place: (f32, f32), led: Option<usize>, phase: f32, presses: &Presses) -> Rgb {
    let x = along(settings.flow, place);
    match settings.effect {
        REACTIVE => dim(full(settings, x, phase), presses.level(settings, place, led)),
        // Blue for a key that is seldom pressed, through green and yellow
        // to red for the most used one.
        HEAT => hue_rgb(240.0 * (1.0 - presses.warmth(place, led)), 1.0),
        _ => colour(settings, x, phase),
    }
}

/// All LEDs at once, at full strength (not Reactive: see `frame_zones`).
pub fn frame(settings: &Settings, phase: f32, out: &mut [Rgb]) {
    for (led, out) in out.iter_mut().enumerate() {
        *out = colour(settings, along(settings.flow, place(led)), phase);
    }
}

/// The key LEDs and then the side LEDs, each with its own settings and
/// clock (`(settings, phase)`), into one frame for the one chain they are on.
///
/// Returns how bright the frame is meant to be, 0..=100: the brighter zone's
/// `brightness`. The other zone's colours are scaled down to their share of
/// it, so that whoever sends the frame has one brightness to apply.
///
/// `fullest` is the same frame with every LED at the brightest its effect
/// makes it (never below `out`). A current limit that scales by what `out`
/// draws would turn a dim moment up to the limit: Breathing would not
/// breathe, and one lit key would glare. Scaled by what `fullest` draws, an
/// LED at its brightest is as bright as it is in Solid.
pub fn frame_zones(
    keys: (&Settings, f32),
    side: (&Settings, f32),
    presses: &Presses,
    out: &mut [Rgb],
    fullest: &mut [Rgb],
) -> u8 {
    let level = |s: &Settings| if s.dark() { 0 } else { s.brightness.min(100) };
    let top = level(keys.0).max(level(side.0));
    for (led, (out, fullest)) in out.iter_mut().zip(fullest.iter_mut()).enumerate() {
        let (settings, phase) = if led < CHAIN.len() { keys } else { side };
        let share = |(r, g, b): Rgb| {
            let share = |v: u8| (v as u16 * level(settings) as u16 / top.max(1) as u16) as u8;
            (share(r), share(g), share(b))
        };
        *out = share(light(settings, place(led), Some(led), phase, presses));
        *fullest = match (settings.dark(), settings.dims()) {
            (true, _) => (0, 0, 0),
            (false, true) => share(full(settings, along(settings.flow, place(led)), phase)),
            (false, false) => *out,
        };
    }
    top
}

/// Scale `out` down, all LEDs alike, until the frame at its fullest
/// (`fullest` of `frame_zones`; an LED missing there counts as it is in
/// `out`) adds up to no more than `allowed`, the sum of all its channels'
/// values. For a current limit: the current goes with that sum.
pub fn dim_to(out: &mut [Rgb], fullest: &[Rgb], allowed: u32) {
    let mut total = 0u32;
    for (led, &(r, g, b)) in out.iter().enumerate() {
        // Never less than the frame itself, whatever `fullest` says.
        let (fr, fg, fb) = fullest.get(led).copied().unwrap_or((0, 0, 0));
        total += r.max(fr) as u32 + g.max(fg) as u32 + b.max(fb) as u32;
    }
    if total <= allowed {
        return;
    }
    // total > allowed >= 0, so total > 0. Rounded down, in 256ths.
    let scale = (allowed as u64 * 256 / total as u64) as u32;
    for (r, g, b) in out.iter_mut() {
        *r = (*r as u32 * scale / 256) as u8;
        *g = (*g as u32 * scale / 256) as u8;
        *b = (*b as u32 * scale / 256) as u8;
    }
}

/// Stops at 0 %, 51 % and 100 %, as on the screen.
fn gradient(stops: &[Rgb; 3], t: f32) -> Rgb {
    let (from, to, t) = if t < 0.51 { (stops[0], stops[1], t / 0.51) } else { (stops[1], stops[2], (t - 0.51) / 0.49) };
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
    (mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2))
}

/// A fully bright colour of the colour wheel: `hue` in degrees (any value),
/// `saturation` 0.0 (white) ..= 1.0.
pub fn hue_rgb(hue: f32, saturation: f32) -> Rgb {
    let h = (hue % 360.0 + 360.0) % 360.0 / 60.0;
    let x = 1.0 - libm::fabsf(h % 2.0 - 1.0);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn with(effect: u8, palette: u8) -> Settings {
        Settings { effect, palette, ..Settings::DEFAULT }
    }

    #[test]
    fn chain_covers_every_key_once() {
        // The matrix: rows 0..=2 have all ten columns; row 3 has keys at
        // columns 0, 2, 3, 5, 6 and 9 (1 and 4 are the encoders, 7 and 8
        // make room for the trackball).
        let mut seen = [[false; 10]; 4];
        for (row, column) in CHAIN {
            assert!(!seen[row as usize][column as usize], "LED listed twice: SW{row}{column}");
            seen[row as usize][column as usize] = true;
        }
        for row in 0..3 {
            assert!(seen[row].iter().all(|&s| s), "row {row} is not complete");
        }
        assert_eq!(seen[3], [true, false, true, true, false, true, true, false, false, true]);
    }

    #[test]
    fn neighbours_in_the_chain_are_neighbours_on_the_board() {
        // A chain that jumps across the board would be a typing mistake in
        // the table (the bottom row has gaps, hence up to 3 columns there).
        for pair in CHAIN.windows(2) {
            let rows = (pair[0].0 as i8 - pair[1].0 as i8).abs();
            let columns = (pair[0].1 as i8 - pair[1].1 as i8).abs();
            assert!(rows <= 1 && columns <= 3, "{pair:?}");
        }
    }

    fn led_of(row: u8, column: u8) -> usize {
        CHAIN.iter().position(|&key| key == (row, column)).expect("a key with an LED")
    }

    #[test]
    fn positions_run_from_left_to_right() {
        assert_eq!(position(led_of(0, 0)), 0.0);
        assert!((position(led_of(0, 9)) - 1.0).abs() < 1e-6);
        for row in 0..3 {
            for column in 1..10 {
                assert!(position(led_of(row, column)) > position(led_of(row, column - 1)));
            }
        }
        assert_eq!(position(99), 0.5);
    }

    #[test]
    fn positions_are_the_boards_not_the_matrixs() {
        // The gap between the halves is as wide as four keys: the last
        // column of the left half is a third of the way, not 4/9.
        assert!((position(led_of(0, 4)) - 1.0 / 3.0).abs() < 1e-3);
        assert!((position(led_of(0, 5)) - 2.0 / 3.0).abs() < 1e-3);
        // Bottom row: the key wired to column 2 is under column 4's keys,
        // the one wired to column 6 under column 5's.
        assert_eq!(position(led_of(3, 2)), position(led_of(2, 4)));
        assert_eq!(position(led_of(3, 6)), position(led_of(2, 5)));
        // And two of them are in the gap, where no other key is.
        for column in [3, 5] {
            let x = position(led_of(3, column));
            assert!(x > position(led_of(2, 4)) && x < position(led_of(2, 5)));
        }
    }

    #[test]
    fn every_led_has_a_place_and_the_chain_makes_no_jumps() {
        let places: Vec<(f32, f32)> = (0..KEY_LED_COUNT).map(|led| place_mm(led).expect("a place")).collect();
        assert!(place_mm(KEY_LED_COUNT).is_none());
        for (a, pair) in places[..CHAIN.len()].windows(2).enumerate() {
            let far = ((pair[0].0 - pair[1].0).powi(2) + (pair[0].1 - pair[1].1).powi(2)).sqrt();
            // The longest step is across the trackball, SW39 to SW36.
            assert!(far > 19.0 && far < 53.0, "LED {a} to the next: {far} mm");
        }
        // No two LEDs in one place.
        for (a, p) in places.iter().enumerate() {
            for q in &places[a + 1..] {
                assert!((p.0 - q.0).abs() > 1.0 || (p.1 - q.1).abs() > 1.0);
            }
        }
        // The side LEDs are outside the keys: behind the top row or beside the outer columns.
        for &(x, y) in &places[CHAIN.len()..] {
            assert!(y < 33.0 || !(39.0..269.0).contains(&x), "({x}, {y})");
        }
        // The trackball is between the two bottom row keys it displaced.
        let ball = trackball_place().0;
        assert!(ball > position(led_of(3, 6)) && ball < position(led_of(3, 9)));
    }

    #[test]
    fn each_flow_goes_its_own_way() {
        let at = |row, column| place(led_of(row, column));
        // Across: one colour per column of keys.
        assert_eq!(along(0, at(0, 2)), along(0, at(2, 2)));
        assert!(along(0, at(1, 9)) > along(0, at(1, 0)));
        // Slanted: a key and the one a row down and a column left are alike.
        assert!((along(1, at(0, 3)) - along(1, at(1, 2))).abs() < 1e-5);
        assert!(along(1, at(1, 3)) > along(1, at(0, 3)));
        // Rows: one colour per row, the bottom row included.
        assert_eq!(along(2, at(1, 0)), along(2, at(1, 9)));
        assert_eq!(along(2, at(3, 0)), along(2, at(3, 9)));
        assert!(along(2, at(3, 0)) > along(2, at(2, 0)));
        // Ripple: the same on both halves, and further out is further along
        // (downwards: the rings move away from the middle).
        assert!((along(3, at(1, 2)) - along(3, at(1, 7))).abs() < 1e-5);
        assert!(along(3, at(0, 0)) < along(3, at(1, 4)));
        // Every way spreads the colours about as far as across does.
        for flow in 0..FLOWS {
            let all = (0..CHAIN.len()).map(|led| along(flow, place(led)));
            let (low, high) = all.fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
            assert!((0.6..=1.2).contains(&(high - low)), "flow {flow}: {low}..{high}");
        }
        // A number no flow has is across.
        assert_eq!(along(9, (0.3, 0.2)), 0.3);
        // The frame follows the setting.
        let mut out = [(0, 0, 0); KEY_LED_COUNT];
        frame(&Settings { flow: 2, ..with(0, 5) }, 40.0, &mut out);
        assert_eq!(out[led_of(1, 0)], out[led_of(1, 9)]);
        assert_ne!(out[led_of(0, 0)], out[led_of(2, 0)]);
    }

    #[test]
    fn keys_and_side_leds_can_differ() {
        let keys = Settings { effect: 1, tint: (200, 100, 0), brightness: 80, ..Settings::DEFAULT };
        let mut out = [(1, 1, 1); KEY_LED_COUNT];
        let mut full = [(1, 1, 1); KEY_LED_COUNT];
        let none_pressed = Presses::new();
        let mut frame_zones = |keys, side, out: &mut [Rgb]| super::frame_zones(keys, side, &none_pressed, out, &mut full);
        // The same settings for both: one colour everywhere, at the keys' brightness.
        assert_eq!(frame_zones((&keys, 0.0), (&keys, 0.0), &mut out), 80);
        assert!(out.iter().all(|&c| c == (200, 100, 0)));
        // The side at half the keys' brightness: half the colour, same frame brightness.
        let side = Settings { tint: (0, 0, 200), brightness: 40, ..keys };
        assert_eq!(frame_zones((&keys, 0.0), (&side, 0.0), &mut out), 80);
        assert_eq!((out[0], out[35], out[36], out[43]), ((200, 100, 0), (200, 100, 0), (0, 0, 100), (0, 0, 100)));
        // The keys off: the side alone sets the brightness, and the keys are dark.
        let off = Settings { effect: 4, ..keys };
        assert_eq!(frame_zones((&off, 0.0), (&side, 0.0), &mut out), 40);
        assert_eq!((out[0], out[36]), ((0, 0, 0), (0, 0, 200)));
        // Both dark: all black, brightness nought.
        let none = Settings { brightness: 0, ..side };
        assert_eq!(frame_zones((&off, 0.0), (&none, 0.0), &mut out), 0);
        assert!(out.iter().all(|&c| c == (0, 0, 0)));
    }

    #[test]
    fn a_comet_has_a_bright_head_and_a_dark_way_ahead() {
        let s = with(5, 0);
        let sum = |(r, g, b): Rgb| r as u32 + g as u32 + b as u32;
        for flow in 0..FLOWS {
            let s = Settings { flow, ..s };
            let mut out = [(0, 0, 0); KEY_LED_COUNT];
            let (mut brightest, mut dark) = (0, 0);
            for phase in 0..180 {
                frame(&s, phase as f32, &mut out);
                let keys = &out[..CHAIN.len()];
                assert!(keys.iter().all(|&(r, g, b)| r <= s.tint.0 && g <= s.tint.1 && b <= s.tint.2));
                brightest = brightest.max(keys.iter().map(|&c| sum(c)).max().unwrap());
                dark = dark.max(keys.iter().filter(|&&c| sum(c) < sum(s.tint) / 10).count());
            }
            // The head is nearly the full tint somewhere on its way, and at
            // some moment a good part of the keys is nearly dark.
            assert!(brightest > sum(s.tint) * 8 / 10, "flow {flow}: {brightest}");
            assert!(dark >= CHAIN.len() / 3, "flow {flow}: {dark}");
        }
        // It moves, and is back where it was after half a turn of the clock.
        assert_ne!(colour(&s, 0.3, 10.0), colour(&s, 0.3, 60.0));
        assert_eq!(colour(&s, 0.3, 10.0), colour(&s, 0.3, 190.0));
        assert!(s.animated() && !Settings { speed: 0, ..s }.animated());
    }

    #[test]
    fn a_pressed_key_lights_up_and_fades() {
        let s = with(6, 0);
        let mut presses = Presses::new();
        let at = |presses: &Presses, led: usize| light(&s, place(led), Some(led), 0.0, presses);
        let (f, g) = (led_of(1, 3), led_of(1, 6));
        // Nothing pressed: dark, but it has to be watched.
        assert_eq!(at(&presses, f), (0, 0, 0));
        assert!(s.animated() && Settings { speed: 0, ..s }.animated() && !s.dark());
        // Pressed: that key at the full tint, its neighbour dark.
        presses.press(1, 3);
        assert_eq!(at(&presses, f), s.tint);
        assert_eq!(at(&presses, led_of(1, 2)), (0, 0, 0));
        // Later: dimmer, and after its time dark again (speed 45: 795 ms).
        presses.tick(400, 45);
        let later = at(&presses, f);
        assert!(later.2 > 0 && later.2 < s.tint.2 / 2, "{later:?}");
        presses.tick(400, 45);
        assert_eq!(at(&presses, f), (0, 0, 0));
        // A light under no key answers every key: side LEDs, the trackball.
        presses.press(1, 6);
        assert_eq!(at(&presses, g), s.tint);
        assert_eq!(at(&presses, CHAIN.len()), s.tint);
        assert_eq!(light(&s, trackball_place(), None, 0.0, &presses), s.tint);
        // More presses than are kept: the newest are there, nothing breaks.
        for column in 0..10 {
            presses.press(0, column);
            presses.tick(1, 45);
            presses.press(2, column);
        }
        assert_eq!(at(&presses, led_of(2, 9)), s.tint);
        // A position without an LED (an encoder's push switch) does nothing.
        let mut none = Presses::new();
        none.press(3, 1);
        none.press(9, 9);
        assert!((0..KEY_LED_COUNT).all(|led| light(&s, place(led), Some(led), 0.0, &none) == (0, 0, 0)));
    }

    #[test]
    fn a_ring_spreads_from_a_pressed_key() {
        let s = Settings { flow: 3, ..with(6, 0) };
        let mut presses = Presses::new();
        presses.press(1, 2);
        let at = |presses: &Presses, row, column| {
            let led = led_of(row, column);
            let (r, g, b) = light(&s, place(led), Some(led), 0.0, presses);
            r as u32 + g as u32 + b as u32
        };
        // At first the key itself; later a key two columns away is the
        // brighter one, and the far half is still dark.
        assert!(at(&presses, 1, 2) > at(&presses, 1, 4));
        presses.tick(220, 45);
        assert!(at(&presses, 1, 4) > at(&presses, 1, 2), "{} {}", at(&presses, 1, 4), at(&presses, 1, 2));
        assert_eq!(at(&presses, 1, 9), 0);
        // Above and beside alike: it is a ring.
        assert_eq!(at(&presses, 0, 2), at(&presses, 2, 2));
        presses.tick(2000, 45);
        assert!((0..10).all(|column| at(&presses, 1, column) == 0));
    }

    #[test]
    fn the_colour_can_come_from_the_layer_or_the_typing_speed() {
        let own = with(1, 0);
        let s = Settings { tint_from: FROM_LAYER, ..own };
        // Layer 0: the light's own colour. What `now` gives has one colour.
        assert_eq!(s.now(0, 0), own);
        assert_eq!(s.now(1, 0), Settings { tint: LAYER_TINTS[0], ..own });
        assert_eq!(s.now(7, 0).tint, LAYER_TINTS[6]);
        assert_eq!(s.now(200, 0).tint, LAYER_TINTS[(200 - 1) % 7]);
        assert_eq!(own.now(3, 99), own);
        // No two layers alike, and none like the default colour.
        for (a, p) in LAYER_TINTS.iter().enumerate() {
            assert!(LAYER_TINTS[a + 1..].iter().all(|q| p != q) && *p != Settings::DEFAULT.tint);
        }
        // Typing: blue at rest, red at full speed and beyond, the layer does not matter.
        let s = Settings { tint_from: FROM_WPM, ..own };
        let (rest, some, fast) = (s.now(3, 0).tint, s.now(0, 60).tint, s.now(0, 120).tint);
        assert!(rest.2 == 255 && rest.0 == 0, "{rest:?}");
        assert!(some.1 == 255 && some.2 < 128, "{some:?}");
        assert_eq!(fast, (255, 0, 0));
        assert_eq!(s.now(0, 999).tint, fast);
        assert_eq!(s.now(0, 60).tint_from, FROM_TINT);
        // A number no source has is the tint.
        assert_eq!(Settings { tint_from: 9, ..own }.now(3, 60), own);
    }

    #[test]
    fn the_colour_can_come_from_the_rainbow() {
        let presses = Presses::new();
        for palette in 0..6 {
            let rainbow = with(0, palette);
            for effect in [1, 2, 3, 5] {
                let s = Settings { effect, palette, tint_from: FROM_RAINBOW, ..Settings::DEFAULT };
                // `now` leaves it to the LEDs' places.
                assert_eq!(s.now(3, 60), s);
                for (x, phase) in [(0.0, 0.0), (0.4, 77.0), (0.9, 300.0)] {
                    let (full, c) = (colour(&rainbow, x, phase), colour(&s, x, phase));
                    // Never brighter than the rainbow there, and Solid is the rainbow.
                    assert!(c.0 <= full.0 && c.1 <= full.1 && c.2 <= full.2, "{effect} {c:?} {full:?}");
                    assert!(effect != 1 || c == full);
                }
            }
        }
        // A pressed key has the colour of its place: keys far apart differ.
        let s = Settings { effect: 6, palette: 5, tint_from: FROM_RAINBOW, ..Settings::DEFAULT };
        let mut pressed = presses;
        pressed.press(1, 0);
        pressed.press(1, 9);
        let at = |led: usize| light(&s, place(led), Some(led), 0.0, &pressed);
        assert_eq!(at(led_of(1, 0)), colour(&with(0, 5), 0.0, 0.0));
        assert_eq!(at(led_of(1, 9)), colour(&with(0, 5), 1.0, 0.0));
        assert_ne!(at(led_of(1, 0)), at(led_of(1, 9)));
        assert_eq!(at(led_of(1, 4)), (0, 0, 0));
    }

    #[test]
    fn the_heatmap_shows_which_keys_are_used() {
        let s = with(7, 0);
        assert!(!s.dark() && s.animated() && Settings { speed: 0, ..s }.animated());
        let mut presses = Presses::new();
        let at = |presses: &Presses, led: usize| light(&s, place(led), Some(led), 0.0, presses);
        // Nothing pressed yet: all blue.
        assert!((0..KEY_LED_COUNT).all(|led| at(&presses, led) == (0, 0, 255)));
        // One press does not make a key red yet; many do, and the others
        // are measured against the most used key.
        presses.press(1, 3);
        let once = at(&presses, led_of(1, 3));
        assert!(once != (0, 0, 255) && once.0 == 0, "{once:?}");
        for _ in 0..19 {
            presses.press(1, 3);
        }
        for _ in 0..10 {
            presses.press(1, 6);
        }
        assert_eq!(at(&presses, led_of(1, 3)), (255, 0, 0));
        let half = at(&presses, led_of(1, 6));
        assert!(half.1 == 255 && half.0 < 20 && half.2 < 20, "{half:?}");
        assert_eq!(at(&presses, led_of(0, 0)), (0, 0, 255));
        // Lights under no key go with the nearest key: the side LED at the
        // left edge with the left half (cold); the trackball with the key
        // just behind it.
        assert_eq!(at(&presses, CHAIN.len()), (0, 0, 255));
        presses.press(2, 6);
        assert_ne!(light(&s, trackball_place(), None, 0.0, &presses), (0, 0, 255));
        // It cools: at speed 45 the heat halves in about 70 s, and what
        // matters is the share, so one hot key alone stays red until it is
        // below the mark, then goes through yellow and green to blue.
        let mut alone = Presses::new();
        for _ in 0..8 {
            alone.press(0, 0);
        }
        let hot = led_of(0, 0);
        alone.tick(60_000, 45);
        assert_eq!(at(&alone, hot), (255, 0, 0));
        alone.tick(150_000, 45);
        let cooler = at(&alone, hot);
        assert!(cooler != (255, 0, 0) && cooler != (0, 0, 255), "{cooler:?}");
        alone.tick(3_600_000, 45);
        assert_eq!(at(&alone, hot), (0, 0, 255));
        // Speed 100 cools in seconds, speed 0 keeps it for many minutes.
        let (mut fast, mut slow) = (Presses::new(), Presses::new());
        for _ in 0..4 {
            fast.press(0, 0);
            slow.press(0, 0);
        }
        fast.tick(30_000, 100);
        slow.tick(30_000, 0);
        assert!(at(&fast, hot).2 > 200 && at(&slow, hot).0 > 200, "{:?} {:?}", at(&fast, hot), at(&slow, hot));
    }

    #[test]
    fn the_fullest_frame_is_what_a_current_limit_can_go_by() {
        let mut out = [(0, 0, 0); KEY_LED_COUNT];
        let mut full = [(0, 0, 0); KEY_LED_COUNT];
        let mut presses = Presses::new();
        presses.press(1, 3);
        let sum = |frame: &[Rgb]| frame.iter().map(|&(r, g, b)| r as u32 + g as u32 + b as u32).sum::<u32>();
        for effect in 0..EFFECTS {
            let keys = with(effect, 3);
            let side = Settings { brightness: 35, ..with(2, 0) };
            let mut fullest = None;
            for phase in [0.0, 45.0, 90.0, 200.0, 270.0] {
                frame_zones((&keys, phase), (&side, phase), &presses, &mut out, &mut full);
                // Never below the frame itself.
                for (o, f) in out.iter().zip(&full) {
                    assert!(o.0 <= f.0 && o.1 <= f.1 && o.2 <= f.2, "effect {effect}: {o:?} {f:?}");
                }
                // The same at every moment for the effects that dim (the
                // side LEDs here breathe: their part is always the same).
                // Half as bright as the keys; all of the frame's if the keys are off.
                let half = (side.tint.0 / 2, side.tint.1 / 2, side.tint.2 / 2);
                let share = if keys.dark() { side.tint } else { half };
                assert_eq!(sum(&full[CHAIN.len()..]), 8 * sum(&[share]), "side");
                if matches!(effect, 2 | 3 | 5 | 6) {
                    assert_eq!(*fullest.get_or_insert(sum(&full)), sum(&full), "effect {effect}");
                }
            }
        }
        // Dark zones have nothing to reckon with.
        frame_zones((&with(4, 0), 0.0), (&with(4, 0), 0.0), &presses, &mut out, &mut full);
        assert_eq!(sum(&full), 0);
    }

    #[test]
    fn a_limited_frame_fits_and_still_breathes() {
        let sum = |frame: &[Rgb]| frame.iter().map(|&(r, g, b)| r as u32 + g as u32 + b as u32).sum::<u32>();
        let presses = Presses::new();
        let limited = |settings: &Settings, phase: f32, presses: &Presses| {
            let mut out = [(0, 0, 0); KEY_LED_COUNT];
            let mut full = [(0, 0, 0); KEY_LED_COUNT];
            frame_zones((settings, phase), (settings, phase), presses, &mut out, &mut full);
            dim_to(&mut out, &full, 2000);
            out
        };
        // Every effect fits, at every moment.
        for effect in 0..EFFECTS {
            for phase in [0.0, 90.0, 180.0, 270.0] {
                assert!(sum(&limited(&with(effect, 5), phase, &presses)) <= 2000, "effect {effect}");
            }
        }
        // Solid uses what it may (but for rounding).
        let solid = sum(&limited(&with(1, 0), 0.0, &presses));
        assert!(solid > 1800, "{solid}");
        // Breathing at its brightest is as Solid, and at its dimmest far below:
        // the limit does not flatten it.
        let (high, low) = (sum(&limited(&with(2, 0), 90.0, &presses)), sum(&limited(&with(2, 0), 270.0, &presses)));
        assert!(high > 1800 && low < high / 5, "{high} {low}");
        // One pressed key is as bright as a key of Solid, not all the limit allows.
        let mut pressed = Presses::new();
        pressed.press(1, 3);
        let one = limited(&with(6, 0), 0.0, &pressed);
        assert_eq!(one[led_of(1, 3)], limited(&with(1, 0), 0.0, &presses)[led_of(1, 3)]);
        // A frame under the limit is left alone; a `fullest` that is too
        // short or too dim cannot make the frame exceed it.
        let mut few = [(10, 10, 10); 4];
        dim_to(&mut few, &[], 200);
        assert_eq!(few, [(10, 10, 10); 4]);
        dim_to(&mut few, &[(0, 0, 0)], 60);
        assert!(sum(&few) <= 60 && sum(&few) > 40, "{few:?}");
        dim_to(&mut few, &[], 0);
        assert_eq!(few, [(0, 0, 0); 4]);
    }

    #[test]
    fn sakura_has_a_pale_pink_in_it() {
        // Halfway along at the clock's start is the middle colour: nearly white.
        let palest = (0..100).map(|n| colour(&with(0, 3), n as f32 / 100.0, 0.0)).map(|(r, g, b)| r.min(g).min(b)).max();
        assert!(palest >= Some(200), "{palest:?}");
        // And every colour of it is a pink: red leads, green is the least.
        for n in 0..100 {
            let (r, g, b) = colour(&with(0, 3), n as f32 / 100.0, 0.0);
            assert!(r >= b && b >= g, "{r} {g} {b}");
        }
    }

    #[test]
    fn off_is_black_and_solid_is_the_tint() {
        assert_eq!(colour(&with(4, 0), 0.3, 120.0), (0, 0, 0));
        assert_eq!(colour(&with(1, 0), 0.3, 120.0), Settings::DEFAULT.tint);
        assert!(with(4, 0).dark() && !with(4, 0).animated());
        // A number no effect has is dark too.
        assert!(with(EFFECTS, 0).dark() && with(200, 0).dark() && !with(5, 0).dark() && !with(6, 0).dark());
        assert_eq!(colour(&with(EFFECTS, 0), 0.3, 120.0), (0, 0, 0));
        assert!(!with(1, 0).animated() && with(0, 0).animated());
    }

    #[test]
    fn a_rainbow_starts_with_its_first_colour_and_has_no_seam() {
        for kind in 0..4 {
            let s = with(0, kind);
            assert_eq!(colour(&s, 0.0, 0.0), RAINBOWS[kind as usize][0]);
            // One full turn of the clock later it looks the same again.
            let (a, b) = (colour(&s, 0.4, 1.0), colour(&s, 0.4, 359.0));
            let close = |p: u8, q: u8| (p as i16 - q as i16).abs() <= 6;
            assert!(close(a.0, b.0) && close(a.1, b.1) && close(a.2, b.2), "{a:?} {b:?}");
        }
    }

    #[test]
    fn the_loops_go_round_the_colour_wheel() {
        assert_eq!(hue_rgb(0.0, 1.0), (255, 0, 0));
        assert_eq!(hue_rgb(120.0, 1.0), (0, 255, 0));
        assert_eq!(hue_rgb(240.0, 1.0), (0, 0, 255));
        assert_eq!(hue_rgb(-120.0, 1.0), (0, 0, 255));
        // Pastel never lets a channel go dark.
        let (r, g, b) = colour(&with(0, 4), 0.2, 77.0);
        assert!(r.min(g).min(b) >= 127);
        // Gaming is fully saturated: one channel is off or nearly so.
        let (r, g, b) = colour(&with(0, 5), 0.2, 77.0);
        assert!(r.min(g).min(b) == 0 && r.max(g).max(b) == 255);
    }

    #[test]
    fn breathing_and_wave_stay_within_the_tint() {
        for phase in [0.0, 90.0, 180.0, 270.0] {
            for effect in [2, 3] {
                let (r, g, b) = colour(&with(effect, 0), 0.7, phase);
                let tint = Settings::DEFAULT.tint;
                assert!(r <= tint.0 && g <= tint.1 && b <= tint.2);
                assert!(b >= 9, "never fully dark: {b}");
            }
        }
    }

    #[test]
    fn the_clock_wraps() {
        assert_eq!(advance(0.0, 0, 1000), 0.0);
        let after = advance(359.0, 45, 33);
        assert!(after < 5.0, "{after}");
    }
}
