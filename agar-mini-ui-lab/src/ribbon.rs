//! The ribbon of the ui-lab screen (`afterglow.slint`), drawn without Slint.
//!
//! Same curves as the screen's `Trail` paths: per strand a closed curve of 24
//! cubic segments through the same points with the same tangents. What
//! differs is how they reach the panel:
//!
//! - Slint rasterises a 480 x 360 coverage mask per strand and blends it into
//!   the frame. Here every strand is drawn as short anti-aliased lines into
//!   ONE 480 x 360 coverage map (one byte per pixel), touching only the
//!   pixels on the lines.
//! - The map is not blended into Slint's frame buffer. It is mixed in while
//!   a row is copied out to the panel ([`Ribbon::compose_row`]). The frame
//!   buffer keeps the screen without the ribbon, so Slint has nothing to
//!   redraw while only the ribbon moves.
//!
//! The mix is a "screen" blend: light adds on dark pixels and does nothing on
//! white ones. That keeps the white text on top of the ribbon, as in the
//! original (where the text is drawn after it), without knowing where the
//! text is.
//!
//! The loops that run per pixel ([`Ribbon::line`], [`Ribbon::compose_row`])
//! were first written plainly and rewritten for speed on 2026-12-06, when
//! the ribbon first ran on the board; the tests at the end hold them to what
//! the plain versions drew, pixel for pixel.
//!
//! On the pale screen of the pink case (`Look::multiply`) it is the mirror
//! image, a "multiply" blend: the ribbon's colour filters the light of pale
//! pixels and does nothing to dark ones, which keeps the dark text on top.

use crate::{Dirty, Rgb565Pixel, WIDTH};

/// The ribbon's box on the screen (`Afterglow { x:0; y:39px; 480 x 360 }`).
pub const TOP: usize = 39;
pub const ROWS: usize = 360;
/// Length of the coverage map the caller provides, in bytes.
pub const COVERAGE_LEN: usize = WIDTH * ROWS;

const KNOTS: usize = 24;
/// Straight lines per cubic segment (each segment is about 50 px long).
const LINES_PER_SEGMENT: usize = 4;
/// Entries of the colour ramp: the 97 degree gradient line across the box.
const RAMP: usize = 520;

/// Everything that decides what the ribbon looks like in one frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// `orbit-angle` of the screen.
    pub phase: f32,
    /// `phase` of the screen (breathing and wave effects).
    pub led_phase: f32,
    /// `yaw` and `pitch` of the screen: how far a drag has pulled the ribbon.
    pub dx: f32,
    pub dy: f32,
    /// 22, or 11 (every other strand, as `half-density`).
    pub strands: u8,
    /// 0 rainbow, 1 solid, 2 breathing, 3 wave, 4 off.
    pub effect: u8,
    /// 0.0..=1.0 (`brightness / 100`).
    pub intensity: f32,
    /// Left, middle and right colour of the gradient.
    pub colors: [(u8, u8, u8); 3],
    /// Screen row of the sheet's top edge (`sheet.y`): 93 when open, below
    /// the screen when closed, in between while it slides. The ribbon is not
    /// drawn where the sheet covers it.
    pub sheet_top: u16,
    /// Pale screen: mix by multiplying instead of screening.
    pub multiply: bool,
    /// How much of the ribbon shows where a card of the home screen is in
    /// front of it: 0 = none (solid cards) ..= 255 = all of it.
    pub under_cards: u8,
    /// The caller should keep the frames coming.
    pub moving: bool,
}

pub struct Ribbon<'a> {
    coverage: &'a mut [u8],
    /// Per row of the box: first and last column with coverage (first > last = none).
    extent: [(u16, u16); ROWS],
    /// Rows of the box that have coverage (first > last = none).
    rows: (u16, u16),
    /// The gradient as 5, 6 and 5 bit components.
    ramp: [(u8, u8, u8); RAMP],
    look: Option<Look>,
    /// sin and cos of a, 2a and 3a at the 24 knots (a = 15 degrees * k).
    knots: [[f32; 6]; KNOTS],
    /// The weights of a cubic segment's four control points at the end of
    /// each of its lines.
    basis: [[f32; 4]; LINES_PER_SEGMENT],
    #[cfg(feature = "profile")]
    clock: Option<fn() -> u64>,
    #[cfg(feature = "profile")]
    profile: Profile,
}

/// What the last [`Ribbon::update`] cost, in the clock's units (microseconds).
#[cfg(feature = "profile")]
#[derive(Clone, Copy, Default, Debug)]
pub struct Profile {
    /// Taking the previous ribbon out of the map.
    pub clear: u32,
    /// Drawing the strands.
    pub strands: u32,
    /// The cards, the sheet and the two boxes.
    pub rest: u32,
    /// Lines drawn, and pixels written by them.
    pub lines: u32,
    pub plots: u32,
}

const EMPTY: (u16, u16) = (u16::MAX, 0);

/// The sheet of the screen (display.slint, `sheet`: x 8px, width 464px,
/// border-radius 28px): first and last column, and the corner radius.
const SHEET_LEFT: usize = 8;
const SHEET_RIGHT: usize = 471;
const SHEET_RADIUS: f32 = 28.0;

/// The three cards of the home screen (display.slint, `Card`: y 361px,
/// height 66px, border-radius 17px): first and last column of each. Only
/// their top rows reach into the ribbon's box.
const CARDS: [(usize, usize); 3] = [(14, 147), (156, 292), (301, 465)];
const CARD_TOP: usize = 361;
const CARD_RADIUS: f32 = 17.0;

impl<'a> Ribbon<'a> {
    /// `coverage`: [`COVERAGE_LEN`] bytes, kept for as long as the ribbon.
    pub fn new(coverage: &'a mut [u8]) -> Self {
        assert_eq!(coverage.len(), COVERAGE_LEN);
        coverage.fill(0);
        let mut knots = [[0.0; 6]; KNOTS];
        for (k, knot) in knots.iter_mut().enumerate() {
            let a = (k as f32 * 15.0).to_radians();
            *knot = [
                libm::sinf(a),
                libm::cosf(a),
                libm::sinf(2.0 * a),
                libm::cosf(2.0 * a),
                libm::sinf(3.0 * a),
                libm::cosf(3.0 * a),
            ];
        }
        let mut basis = [[0.0; 4]; LINES_PER_SEGMENT];
        for (i, weights) in basis.iter_mut().enumerate() {
            let t = (i + 1) as f32 / LINES_PER_SEGMENT as f32;
            let u = 1.0 - t;
            *weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        }
        Self {
            coverage,
            extent: [EMPTY; ROWS],
            rows: EMPTY,
            ramp: [(0, 0, 0); RAMP],
            look: None,
            knots,
            basis,
            #[cfg(feature = "profile")]
            clock: None,
            #[cfg(feature = "profile")]
            profile: Profile::default(),
        }
    }

    /// A clock for [`Ribbon::profile`] (microseconds, monotonic).
    #[cfg(feature = "profile")]
    pub fn set_clock(&mut self, micros: fn() -> u64) {
        self.clock = Some(micros);
    }

    /// What the last `update` that drew anything cost.
    #[cfg(feature = "profile")]
    pub fn profile(&self) -> Profile {
        self.profile
    }

    #[cfg(feature = "profile")]
    fn now(&self) -> u64 {
        self.clock.map_or(0, |clock| clock())
    }

    /// Draw the ribbon for `look` into the coverage map. Returns the part of
    /// the screen whose ribbon pixels changed (old and new ribbon together),
    /// `None` if the look is the same as last time.
    /// Does `look` differ from what is drawn in something that has to show
    /// in the same pass as the screen's own redraw: a sheet in front of the
    /// ribbon, the dimming behind one, the effect, the brightness? Motion
    /// and colour are not that: they can wait for the ribbon's next frame.
    pub fn must_follow(&self, look: &Look) -> bool {
        self.look.is_none_or(|drawn| {
            drawn.sheet_top != look.sheet_top
                || drawn.intensity != look.intensity
                || drawn.effect != look.effect
                || drawn.strands != look.strands
                || drawn.multiply != look.multiply
                || drawn.under_cards != look.under_cards
        })
    }

    pub fn update(&mut self, look: &Look) -> Option<Dirty> {
        if self.look.as_ref() == Some(look) {
            return None;
        }
        let colors_changed = self.look.is_none_or(|old| old.colors != look.colors);
        self.look = Some(*look);
        if colors_changed {
            self.fill_ramp(&look.colors);
        }

        #[cfg(feature = "profile")]
        let t0 = {
            self.profile.lines = 0;
            self.profile.plots = 0;
            self.now()
        };
        let before = self.bounds();
        self.clear();
        #[cfg(feature = "profile")]
        let t1 = self.now();
        if look.effect != 4 && look.intensity > 0.0 {
            self.draw_strands(look);
        }
        #[cfg(feature = "profile")]
        let t2 = self.now();
        self.dim_under_cards(look.under_cards as u32);
        self.hide_under_sheet(look.sheet_top as usize);
        let changed = union(before, self.bounds());
        #[cfg(feature = "profile")]
        {
            let t3 = self.now();
            self.profile.clear = (t1 - t0) as u32;
            self.profile.strands = (t2 - t1) as u32;
            self.profile.rest = (t3 - t2) as u32;
        }
        changed
    }

    /// The cards are drawn by Slint and the ribbon is mixed in afterwards, so
    /// it would lie on top of them. Scale it down there: `keep` of 256.
    fn dim_under_cards(&mut self, keep: u32) {
        if self.rows.0 > self.rows.1 || keep >= 255 {
            return;
        }
        let from = (CARD_TOP - TOP).max(self.rows.0 as usize);
        for row in from..=self.rows.1 as usize {
            let (first, last) = self.extent[row];
            if first > last {
                continue;
            }
            // Rounded corners: a card's first rows are narrower.
            let depth = (row + TOP - CARD_TOP) as f32 + 0.5;
            let inset = if depth < CARD_RADIUS {
                let up = CARD_RADIUS - depth;
                libm::ceilf(CARD_RADIUS - libm::sqrtf(CARD_RADIUS * CARD_RADIUS - up * up)) as usize
            } else {
                0
            };
            for (left, right) in CARDS {
                let (a, b) = ((first as usize).max(left + inset), (last as usize).min(right - inset));
                if a <= b {
                    for cell in &mut self.coverage[row * WIDTH + a..=row * WIDTH + b] {
                        *cell = ((*cell as u32 * keep) >> 8) as u8;
                    }
                }
            }
        }
    }

    /// Take the ribbon away where the sheet covers it: the sheet is drawn by
    /// Slint, opaque, and the ribbon is mixed in afterwards, so it would
    /// show through otherwise. `top`: screen row of the sheet's top edge.
    fn hide_under_sheet(&mut self, top: usize) {
        if self.rows.0 > self.rows.1 || top > TOP + self.rows.1 as usize {
            return;
        }
        let from = top.saturating_sub(TOP).max(self.rows.0 as usize);
        for row in from..=self.rows.1 as usize {
            let (first, last) = self.extent[row];
            if first > last {
                continue;
            }
            // Rounded corners: the sheet's first rows are narrower.
            let depth = (row + TOP - top) as f32 + 0.5;
            let inset = if depth < SHEET_RADIUS {
                let up = SHEET_RADIUS - depth;
                libm::ceilf(SHEET_RADIUS - libm::sqrtf(SHEET_RADIUS * SHEET_RADIUS - up * up)) as usize
            } else {
                0
            };
            let (left, right) = (SHEET_LEFT + inset, SHEET_RIGHT - inset);
            let (a, b) = ((first as usize).max(left), (last as usize).min(right));
            if a <= b {
                self.coverage[row * WIDTH + a..=row * WIDTH + b].fill(0);
            }
            if first as usize >= left && last as usize <= right {
                self.extent[row] = EMPTY;
            }
        }
        // Rows that lost everything at the bottom no longer count.
        let mut last_row = self.rows.1;
        while self.extent[last_row as usize] == EMPTY {
            if last_row == self.rows.0 {
                self.rows = EMPTY;
                return;
            }
            last_row -= 1;
        }
        self.rows.1 = last_row;
    }

    /// One row of the screen for the panel: `src` (the frame buffer's pixels
    /// from column `x0` of row `y`) with the ribbon mixed in, as RGB565 with
    /// the high byte first.
    ///
    /// `src` is read once, front to back, and never again (the firmware
    /// passes the frame buffer itself, which is in the slow PSRAM): where the
    /// ribbon is mixed in, the pixel is taken back from `out`.
    ///
    /// In RAM on the microcontroller, like [`Ribbon::line`]: see there.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".data.ribbon_compose_row"))]
    #[inline(never)]
    pub fn compose_row(&self, y: usize, x0: usize, src: &[Rgb565Pixel], out: &mut [u8]) {
        // The byte order first, two pixels at a time.
        let pixels = src.len().min(out.len() / 2);
        let (src, out) = (&src[..pixels], &mut out[..pixels * 2]);
        let mut pairs = src.chunks_exact(2);
        let mut words = out.chunks_exact_mut(4);
        for (pair, word) in (&mut pairs).zip(&mut words) {
            let both = pair[0].0 as u32 | (pair[1].0 as u32) << 16;
            let swapped = (both & 0x00FF_00FF) << 8 | (both >> 8) & 0x00FF_00FF;
            word.copy_from_slice(&swapped.to_le_bytes());
        }
        if let [px] = pairs.remainder() {
            words.into_remainder().copy_from_slice(&px.0.to_be_bytes());
        }

        let Some(row) = y.checked_sub(TOP).filter(|row| *row < ROWS) else {
            return;
        };
        if pixels == 0 {
            return;
        }
        let (first, last) = self.extent[row];
        let first = (first as usize).max(x0);
        let last = (last as usize).min(x0 + pixels - 1);
        if first > last {
            return;
        }
        let coverage = &self.coverage[row * WIDTH..(row + 1) * WIDTH];
        // The gradient runs at 97 degrees: almost along x, a little down.
        let ramp_row = row * 31 + 13;
        let multiply = self.look.is_some_and(|look| look.multiply);
        let mut x = first;
        while x <= last {
            // Most of a row has nothing of the ribbon: four pixels at a look.
            if x + 3 <= last {
                let four: [u8; 4] = coverage[x..x + 4].try_into().unwrap_or([1; 4]);
                if u32::from_ne_bytes(four) == 0 {
                    x += 4;
                    continue;
                }
            }
            let a = coverage[x] as u32;
            if a != 0 {
                let (r, g, b) = self.ramp[(x * 254 + ramp_row) >> 8];
                let at = (x - x0) * 2;
                let s = u16::from_be_bytes([out[at], out[at + 1]]) as u32;
                let (sr, sg, sb) = (s >> 11, (s >> 5) & 0x3F, s & 0x1F);
                let v = if multiply {
                    // Multiply blend per component: s - s * (max - colour) * a / max.
                    let dr = ((31 - r as u32) * a) >> 8;
                    let dg = ((63 - g as u32) * a) >> 8;
                    let db = ((31 - b as u32) * a) >> 8;
                    let nr = sr - ((sr * dr * 33 + 512) >> 10).min(sr);
                    let ng = sg - ((sg * dg * 65 + 2048) >> 12).min(sg);
                    let nb = sb - ((sb * db * 33 + 512) >> 10).min(sb);
                    nr << 11 | ng << 5 | nb
                } else {
                    // Screen blend per component: s + (max - s) * light / max.
                    // (The sum cannot pass the component's maximum: the light
                    // is at most max - 1, and the rounding adds less than 1.)
                    let lr = (r as u32 * a) >> 8;
                    let lg = (g as u32 * a) >> 8;
                    let lb = (b as u32 * a) >> 8;
                    let nr = sr + (((31 - sr) * lr * 33 + 512) >> 10);
                    let ng = sg + (((63 - sg) * lg * 65 + 2048) >> 12);
                    let nb = sb + (((31 - sb) * lb * 33 + 512) >> 10);
                    nr << 11 | ng << 5 | nb
                };
                out[at..at + 2].copy_from_slice(&(v as u16).to_be_bytes());
            }
            x += 1;
        }
    }

    fn bounds(&self) -> Option<Dirty> {
        if self.rows.0 > self.rows.1 {
            return None;
        }
        let (mut first, mut last) = EMPTY;
        for &(a, b) in &self.extent[self.rows.0 as usize..=self.rows.1 as usize] {
            if a <= b {
                first = first.min(a);
                last = last.max(b);
            }
        }
        (first <= last).then(|| Dirty {
            x: first,
            y: self.rows.0 + TOP as u16,
            width: last - first + 1,
            height: self.rows.1 - self.rows.0 + 1,
        })
    }

    fn clear(&mut self) {
        if self.rows.0 <= self.rows.1 {
            for y in self.rows.0 as usize..=self.rows.1 as usize {
                let (first, last) = self.extent[y];
                if first <= last {
                    self.coverage[y * WIDTH + first as usize..=y * WIDTH + last as usize].fill(0);
                    self.extent[y] = EMPTY;
                }
            }
        }
        self.rows = EMPTY;
    }

    fn fill_ramp(&mut self, colors: &[(u8, u8, u8); 3]) {
        // Stops as in the screen: left 0 %, middle 51 %, right 100 %.
        let mix = |a: u8, b: u8, t: f32| a as f32 + (b as f32 - a as f32) * t;
        for (i, out) in self.ramp.iter_mut().enumerate() {
            let t = i as f32 / (RAMP - 1) as f32;
            let (from, to, t) = if t < 0.51 {
                (colors[0], colors[1], t / 0.51)
            } else {
                (colors[1], colors[2], (t - 0.51) / 0.49)
            };
            *out = (
                (mix(from.0, to.0, t) as u32 >> 3) as u8,
                (mix(from.1, to.1, t) as u32 >> 2) as u8,
                (mix(from.2, to.2, t) as u32 >> 3) as u8,
            );
        }
    }

    /// In RAM on the microcontroller, like [`Ribbon::line`]: see there.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".data.ribbon_strands"))]
    #[inline(never)]
    fn draw_strands(&mut self, look: &Look) {
        // sin and cos of the angle that all strands share.
        let common = (37.0 + look.phase * 0.42).to_radians();
        let (sin_c, cos_c) = (libm::sinf(common), libm::cosf(common));
        let count = if look.strands <= 11 { 11 } else { 22 };
        let (knots, basis) = (self.knots, self.basis);
        let (dx, dy) = (look.dx, look.dy);
        for n in 0..count {
            // Half density takes every other strand, both ends included.
            let strand = if count == 11 { (n * 21 + 5) / 10 } else { n };
            let s = strand as f32;
            let factor = match look.effect {
                2 => 0.58 + 0.42 * libm::sinf(look.led_phase.to_radians()),
                3 => 0.56 + 0.44 * libm::sinf((look.led_phase + s * 10.0).to_radians()),
                _ => 1.0,
            };
            let opacity = look.intensity * (0.44 + s * 0.026) * factor;
            let alpha = (opacity.clamp(0.0, 1.0) * 255.0) as u32;
            if alpha == 0 {
                continue;
            }
            let width = if strand % 7 == 0 { 2.4 } else { 1.0 };

            let own = (look.phase + s * 4.3).to_radians();
            let (sin_o, cos_o) = (libm::sinf(own), libm::cosf(own));
            // Point and tangent at a knot, as px, py, tx and ty of `Trail`.
            let at = |k: usize| -> ([f32; 2], [f32; 2]) {
                let [sin_a, cos_a, sin_2a, cos_2a, sin_3a, cos_3a] = knots[k % KNOTS];
                let sin_3 = sin_3a * cos_o + cos_3a * sin_o;
                let cos_3 = cos_3a * cos_o - sin_3a * sin_o;
                let sin_2 = sin_2a * cos_c + cos_2a * sin_c;
                let cos_2 = cos_2a * cos_c - sin_2a * sin_c;
                let radius = 136.0 + 1.25 * s + 15.0 * sin_3;
                (
                    [
                        239.0 + 1.2 * cos_a * radius + dx * sin_a,
                        179.0 + 0.78 * sin_a * radius + 32.0 * sin_2 + dy * cos_a,
                    ],
                    [
                        1.2 * (45.0 * cos_3 * cos_a - radius * sin_a) + dx * cos_a,
                        0.78 * (45.0 * cos_3 * sin_a + radius * cos_a) + 64.0 * cos_2 - dy * sin_a,
                    ],
                )
            };

            // A third of the knot spacing in radians: Hermite to Bezier.
            const K: f32 = 0.087266;
            let (mut p0, mut t0) = at(0);
            for k in 1..=KNOTS {
                let (p3, t3) = at(k);
                let p1 = [p0[0] + K * t0[0], p0[1] + K * t0[1]];
                let p2 = [p3[0] - K * t3[0], p3[1] - K * t3[1]];
                let mut from = p0;
                for [b0, b1, b2, b3] in basis {
                    let to = [
                        b0 * p0[0] + b1 * p1[0] + b2 * p2[0] + b3 * p3[0],
                        b0 * p0[1] + b1 * p1[1] + b2 * p2[1] + b3 * p3[1],
                    ];
                    self.line(from, to, width, alpha);
                    from = to;
                }
                (p0, t0) = (p3, t3);
            }
        }
    }

    /// An anti-aliased line `width` pixels wide. Along its longer axis it
    /// covers the pixels whose centre lies in [from, to), so that consecutive
    /// lines neither leave a gap nor cover a pixel twice.
    ///
    /// On the microcontroller this function is placed in RAM (`.data` is
    /// copied there at start-up). Code in the flash is fetched through the
    /// cache in front of it, and even when the cache has it, a fetch takes
    /// several clock cycles: measured on the RP2350 board 2026-12-06, the
    /// same summing loop took 1 225 us from flash and 241 us from RAM. This
    /// loop and [`Ribbon::compose_row`] run for every pixel of the ribbon.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".data.ribbon_line"))]
    #[inline(never)]
    fn line(&mut self, from: [f32; 2], to: [f32; 2], width: f32, alpha: u32) {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let steep = dy.abs() > dx.abs();
        // (major, minor) coordinates: x and y, swapped for steep lines.
        let (mut a, mut b) = if steep { ([from[1], from[0]], [to[1], to[0]]) } else { (from, to) };
        if a[0] > b[0] {
            core::mem::swap(&mut a, &mut b);
        }
        let length = b[0] - a[0];
        if length < 1e-3 {
            return;
        }
        #[cfg(feature = "profile")]
        {
            self.profile.lines += 1;
        }
        let slope = (b[1] - a[1]) / length;
        // How much of the minor axis the stroke spans in one column.
        let half = (width * sqrt(1.0 + slope * slope) * 128.0) as i32;
        let first = ceil(a[0] - 0.5);
        let end = ceil(b[0] - 0.5);
        // The centre line in 24.8 fixed point, stepped per column.
        let centre = ((a[1] + (first as f32 + 0.5 - a[0]) * slope) * 256.0) as i32;
        let step = (slope * 256.0) as i32;
        let major_limit = if steep { ROWS } else { WIDTH } as i32;
        let minor_limit = if steep { WIDTH } else { ROWS } as i32;

        // The columns that are on the map, and the centre line at the first.
        let (from_major, to_major) = (first.max(0), end.min(major_limit));
        if from_major >= to_major || half <= 0 {
            return;
        }
        let centre = centre.wrapping_add(step.wrapping_mul(from_major - first));
        // The minor pixels the stroke touches in any column: the centre line
        // is straight, so its two ends are the extremes.
        let centre_last = centre.wrapping_add(step.wrapping_mul(to_major - 1 - from_major));
        let low_all = (centre.min(centre_last) - half) >> 8;
        let high_all = (centre.max(centre_last) + half - 1) >> 8;
        if high_all < 0 || low_all >= minor_limit {
            return;
        }
        // Nothing of it is beyond the map's edge: no pixel needs a check.
        let inside = low_all >= 0 && high_all < minor_limit;

        // Which rows have coverage now, and from where to where. Once per
        // line, not once per pixel. For a steep line each row's reach is
        // exact (in `columns`); a flat one is taken to reach over its whole
        // length in each of its few rows, which can only be too wide: these
        // limits bound the work elsewhere, they do not decide what is drawn.
        if steep {
            self.rows.0 = self.rows.0.min(from_major as u16);
            self.rows.1 = self.rows.1.max((to_major - 1) as u16);
        } else {
            let (top, bottom) = (low_all.max(0), high_all.min(minor_limit - 1));
            self.rows.0 = self.rows.0.min(top as u16);
            self.rows.1 = self.rows.1.max(bottom as u16);
            for extent in &mut self.extent[top as usize..=bottom as usize] {
                extent.0 = extent.0.min(from_major as u16);
                extent.1 = extent.1.max((to_major - 1) as u16);
            }
        }

        let stroke = Stroke { centre, step, half, alpha, from_major, to_major, inside };
        // Two copies of the loop, so that each knows its strides.
        let plots = if steep {
            stroke.columns::<true>(&mut *self.coverage, &mut self.extent)
        } else {
            stroke.columns::<false>(&mut *self.coverage, &mut self.extent)
        };
        #[cfg(feature = "profile")]
        {
            self.profile.plots += plots;
        }
        #[cfg(not(feature = "profile"))]
        let _ = plots;
    }
}

/// One line of [`Ribbon::line`], ready to be drawn column by column.
struct Stroke {
    /// The centre line at the first column, in 256ths of a pixel, and how far
    /// it moves from one column to the next.
    centre: i32,
    step: i32,
    /// Half of what the stroke spans across a column, in 256ths.
    half: i32,
    alpha: u32,
    /// The columns: all of them are on the map.
    from_major: i32,
    to_major: i32,
    /// No pixel of it is beyond the map's edge.
    inside: bool,
}

impl Stroke {
    /// Draw it. `STEEP`: the columns are rows of the map (the line is nearer
    /// to upright than to level). Returns the number of pixels written.
    #[inline(always)]
    fn columns<const STEEP: bool>(self, coverage: &mut [u8], extent: &mut [(u16, u16); ROWS]) -> u32 {
        // From one pixel of a column to the next, and from one column to the next.
        let (minor_stride, major_stride) = if STEEP { (1, WIDTH) } else { (WIDTH, 1) };
        let minor_limit = if STEEP { WIDTH } else { ROWS } as i32;
        let Stroke { mut centre, step, half, alpha, from_major, to_major, inside } = self;
        let mut plots = 0;
        for major in from_major..to_major {
            let (low, high) = (centre - half, centre + half);
            centre = centre.wrapping_add(step);
            // The pixels of this column, and where the stroke begins in the first.
            let (mut minor, mut last) = (low >> 8, (high - 1) >> 8);
            let mut covered_from = low;
            if !inside {
                if minor < 0 {
                    (minor, covered_from) = (0, 0);
                }
                last = last.min(minor_limit - 1);
                if minor > last {
                    continue;
                }
            }
            if STEEP {
                let extent = &mut extent[major as usize];
                extent.0 = extent.0.min(minor as u16);
                extent.1 = extent.1.max(last as u16);
            }
            plots += (last - minor + 1) as u32;
            // Strands over each other: a over b. `add` is how much of the
            // pixel this stroke covers, times its strength; at most 255, so
            // that at most 255 - old is added and the sum stays a byte.
            let mut index = major as usize * major_stride + minor as usize * minor_stride;
            let mut edge = (minor + 1) << 8;
            // Every pixel but the last is covered up to its far edge ...
            while minor < last {
                let add = ((edge - covered_from) as u32 * alpha) >> 8;
                let cell = &mut coverage[index];
                let old = *cell as u32;
                *cell = (old + (((255 - old) * add) >> 8)) as u8;
                covered_from = edge;
                edge += 256;
                index += minor_stride;
                minor += 1;
            }
            // ... the last one up to where the stroke ends (or the map does).
            let add = ((edge.min(high) - covered_from) as u32 * alpha) >> 8;
            let cell = &mut coverage[index];
            let old = *cell as u32;
            *cell = (old + (((255 - old) * add) >> 8)) as u8;
        }
        plots
    }
}

/// Square root. The FPU's own instruction on the microcontroller (libm's is
/// a loop over the bits); both give the correctly rounded result.
#[inline(always)]
fn sqrt(v: f32) -> f32 {
    #[cfg(all(target_arch = "arm", target_abi = "eabihf"))]
    {
        let root: f32;
        // SAFETY: one FPU instruction on two registers.
        unsafe {
            core::arch::asm!("vsqrt.f32 {root}, {v}", root = lateout(sreg) root, v = in(sreg) v, options(pure, nomem, nostack));
        }
        root
    }
    #[cfg(not(all(target_arch = "arm", target_abi = "eabihf")))]
    libm::sqrtf(v)
}

/// The smallest whole number that is not below `v` (for values far inside
/// the range of `i32`).
#[inline(always)]
fn ceil(v: f32) -> i32 {
    let whole = v as i32;
    if (whole as f32) < v { whole + 1 } else { whole }
}

/// The box around two parts of the screen.
pub fn union(a: Option<Dirty>, b: Option<Dirty>) -> Option<Dirty> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let x = a.x.min(b.x);
            let y = a.y.min(b.y);
            let right = (a.x + a.width).max(b.x + b.width);
            let bottom = (a.y + a.height).max(b.y + b.height);
            Some(Dirty { x, y, width: right - x, height: bottom - y })
        }
        (a, b) => a.or(b),
    }
}

/// What to send to the panel for two changed parts: one box if they touch,
/// otherwise each on its own (the ribbon and the LED strip are far apart; a
/// box around both would send everything in between as well).
pub fn windows(a: Option<Dirty>, b: Option<Dirty>) -> [Option<Dirty>; 2] {
    match (a, b) {
        (Some(a), Some(b)) => {
            let apart = a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;
            if apart { [Some(a), Some(b)] } else { [union(Some(a), Some(b)), None] }
        }
        (a, b) => [a.or(b), None],
    }
}

#[cfg(test)]
mod tests {
    //! The loops above were rewritten for speed on 2026-12-06. These tests
    //! hold them to what the first, plain versions drew (kept here).

    use super::*;

    /// The map as the first version filled it: one `plot` per pixel, every
    /// pixel checked against the map's edges, libm for the root and the
    /// rounding.
    struct Plain {
        coverage: Vec<u8>,
    }

    impl Plain {
        fn new() -> Self {
            Self { coverage: vec![0; COVERAGE_LEN] }
        }

        fn line(&mut self, from: [f32; 2], to: [f32; 2], width: f32, alpha: u32) {
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let steep = dy.abs() > dx.abs();
            let (mut a, mut b) = if steep { ([from[1], from[0]], [to[1], to[0]]) } else { (from, to) };
            if a[0] > b[0] {
                core::mem::swap(&mut a, &mut b);
            }
            let length = b[0] - a[0];
            if length < 1e-3 {
                return;
            }
            let slope = (b[1] - a[1]) / length;
            let half = (width * libm::sqrtf(1.0 + slope * slope) * 128.0) as i32;
            let first = libm::ceilf(a[0] - 0.5) as i32;
            let end = libm::ceilf(b[0] - 0.5) as i32;
            let mut centre = ((a[1] + (first as f32 + 0.5 - a[0]) * slope) * 256.0) as i32;
            let step = (slope * 256.0) as i32;
            let major_limit = if steep { ROWS } else { WIDTH } as i32;
            let minor_limit = if steep { WIDTH } else { ROWS } as i32;
            for major in first..end {
                let (low, high) = (centre - half, centre + half);
                centre += step;
                if major < 0 || major >= major_limit {
                    continue;
                }
                let mut minor = low >> 8;
                while (minor << 8) < high {
                    let covered = high.min((minor + 1) << 8) - low.max(minor << 8);
                    if minor >= 0 && minor < minor_limit && covered > 0 {
                        let (x, y) = if steep { (minor, major) } else { (major, minor) };
                        let cell = &mut self.coverage[y as usize * WIDTH + x as usize];
                        let old = *cell as u32;
                        *cell = (old + (((255 - old) * ((covered as u32 * alpha) >> 8)) >> 8)).min(255) as u8;
                    }
                    minor += 1;
                }
            }
        }

        fn strands(&mut self, look: &Look, knots: &[[f32; 6]; KNOTS]) {
            let common = (37.0 + look.phase * 0.42).to_radians();
            let (sin_c, cos_c) = (libm::sinf(common), libm::cosf(common));
            let count = if look.strands <= 11 { 11 } else { 22 };
            let (dx, dy) = (look.dx, look.dy);
            for n in 0..count {
                let strand = if count == 11 { (n * 21 + 5) / 10 } else { n };
                let s = strand as f32;
                let factor = match look.effect {
                    2 => 0.58 + 0.42 * libm::sinf(look.led_phase.to_radians()),
                    3 => 0.56 + 0.44 * libm::sinf((look.led_phase + s * 10.0).to_radians()),
                    _ => 1.0,
                };
                let opacity = look.intensity * (0.44 + s * 0.026) * factor;
                let alpha = (opacity.clamp(0.0, 1.0) * 255.0) as u32;
                if alpha == 0 {
                    continue;
                }
                let width = if strand % 7 == 0 { 2.4 } else { 1.0 };
                let own = (look.phase + s * 4.3).to_radians();
                let (sin_o, cos_o) = (libm::sinf(own), libm::cosf(own));
                let at = |k: usize| -> ([f32; 2], [f32; 2]) {
                    let [sin_a, cos_a, sin_2a, cos_2a, sin_3a, cos_3a] = knots[k % KNOTS];
                    let sin_3 = sin_3a * cos_o + cos_3a * sin_o;
                    let cos_3 = cos_3a * cos_o - sin_3a * sin_o;
                    let sin_2 = sin_2a * cos_c + cos_2a * sin_c;
                    let cos_2 = cos_2a * cos_c - sin_2a * sin_c;
                    let radius = 136.0 + 1.25 * s + 15.0 * sin_3;
                    (
                        [
                            239.0 + 1.2 * cos_a * radius + dx * sin_a,
                            179.0 + 0.78 * sin_a * radius + 32.0 * sin_2 + dy * cos_a,
                        ],
                        [
                            1.2 * (45.0 * cos_3 * cos_a - radius * sin_a) + dx * cos_a,
                            0.78 * (45.0 * cos_3 * sin_a + radius * cos_a) + 64.0 * cos_2 - dy * sin_a,
                        ],
                    )
                };
                const K: f32 = 0.087266;
                let (mut p0, mut t0) = at(0);
                for k in 1..=KNOTS {
                    let (p3, t3) = at(k);
                    let p1 = [p0[0] + K * t0[0], p0[1] + K * t0[1]];
                    let p2 = [p3[0] - K * t3[0], p3[1] - K * t3[1]];
                    let mut from = p0;
                    for i in 1..=LINES_PER_SEGMENT {
                        let t = i as f32 / LINES_PER_SEGMENT as f32;
                        let u = 1.0 - t;
                        let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        let to = [
                            b0 * p0[0] + b1 * p1[0] + b2 * p2[0] + b3 * p3[0],
                            b0 * p0[1] + b1 * p1[1] + b2 * p2[1] + b3 * p3[1],
                        ];
                        self.line(from, to, width, alpha);
                        from = to;
                    }
                    (p0, t0) = (p3, t3);
                }
            }
        }
    }

    /// `compose_row` as it was first written.
    fn plain_compose_row(ribbon: &Ribbon, y: usize, x0: usize, src: &[Rgb565Pixel], out: &mut [u8]) {
        for (px, bytes) in src.iter().zip(out.chunks_exact_mut(2)) {
            bytes.copy_from_slice(&px.0.to_be_bytes());
        }
        let Some(row) = y.checked_sub(TOP).filter(|row| *row < ROWS) else {
            return;
        };
        let (first, last) = ribbon.extent[row];
        let first = (first as usize).max(x0);
        let last = (last as usize).min(x0 + src.len().saturating_sub(1));
        if first > last || src.is_empty() {
            return;
        }
        let coverage = &ribbon.coverage[row * WIDTH..(row + 1) * WIDTH];
        let ramp_row = row * 31 + 13;
        let multiply = ribbon.look.is_some_and(|look| look.multiply);
        for x in first..=last {
            let a = coverage[x] as u32;
            if a == 0 {
                continue;
            }
            let (r, g, b) = ribbon.ramp[(x * 254 + ramp_row) >> 8];
            let s = src[x - x0].0 as u32;
            let (sr, sg, sb) = (s >> 11, (s >> 5) & 0x3F, s & 0x1F);
            let v = if multiply {
                let dr = ((31 - r as u32) * a) >> 8;
                let dg = ((63 - g as u32) * a) >> 8;
                let db = ((31 - b as u32) * a) >> 8;
                let nr = sr - ((sr * dr * 33 + 512) >> 10).min(sr);
                let ng = sg - ((sg * dg * 65 + 2048) >> 12).min(sg);
                let nb = sb - ((sb * db * 33 + 512) >> 10).min(sb);
                (nr << 11 | ng << 5 | nb) as u16
            } else {
                let lr = (r as u32 * a) >> 8;
                let lg = (g as u32 * a) >> 8;
                let lb = (b as u32 * a) >> 8;
                let nr = sr + (((31 - sr) * lr * 33 + 512) >> 10);
                let ng = sg + (((63 - sg) * lg * 65 + 2048) >> 12);
                let nb = sb + (((31 - sb) * lb * 33 + 512) >> 10);
                (nr.min(31) << 11 | ng.min(63) << 5 | nb.min(31)) as u16
            };
            out[(x - x0) * 2..(x - x0) * 2 + 2].copy_from_slice(&v.to_be_bytes());
        }
    }

    /// Numbers that look random and are the same on every run.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }

        fn between(&mut self, low: f32, high: f32) -> f32 {
            low + (high - low) * (self.roll() % 1_000_000) as f32 / 1_000_000.0
        }
    }

    /// Every pixel with coverage lies inside what `extent` and `rows` say.
    fn limits_hold(ribbon: &Ribbon) {
        for row in 0..ROWS {
            let (first, last) = ribbon.extent[row];
            for x in 0..WIDTH {
                if ribbon.coverage[row * WIDTH + x] != 0 {
                    assert!(first as usize <= x && x <= last as usize, "row {row}: pixel {x} outside {first}..={last}");
                    assert!(ribbon.rows.0 as usize <= row && row <= ribbon.rows.1 as usize, "row {row} outside {:?}", ribbon.rows);
                }
            }
        }
    }

    fn look(phase: f32) -> Look {
        Look {
            phase,
            led_phase: phase * 0.7,
            dx: 0.0,
            dy: 0.0,
            strands: 22,
            effect: 0,
            intensity: 1.0,
            colors: [(255, 60, 200), (90, 120, 255), (40, 230, 220)],
            sheet_top: 480,
            multiply: false,
            under_cards: 255,
            moving: true,
        }
    }

    #[test]
    fn lines_cover_what_they_covered() {
        let mut map = vec![0; COVERAGE_LEN];
        let mut ribbon = Ribbon::new(&mut map);
        let mut plain = Plain::new();
        let mut dice = Dice(1);
        for n in 0..60_000 {
            // Mostly short lines, as the strands are made of; some long, some
            // across or beyond the map's edges, at every slope.
            let from = [dice.between(-60.0, 540.0), dice.between(-60.0, 420.0)];
            let reach = if n % 50 == 0 { 300.0 } else { 16.0 };
            let to = match n % 7 {
                0 => [from[0] + dice.between(-reach, reach), from[1]],
                1 => [from[0], from[1] + dice.between(-reach, reach)],
                _ => [from[0] + dice.between(-reach, reach), from[1] + dice.between(-reach, reach)],
            };
            let width = match n % 5 {
                0 => 2.4,
                1 => dice.between(0.3, 5.0),
                _ => 1.0,
            };
            let alpha = 1 + dice.roll() % 255;
            ribbon.line(from, to, width, alpha);
            plain.line(from, to, width, alpha);
            // Clear now and then, or everything ends up fully covered.
            if n % 400 == 399 {
                assert!(ribbon.coverage == &plain.coverage[..], "the maps differ after line {n}");
                limits_hold(&ribbon);
                ribbon.clear();
                assert!(ribbon.coverage.iter().all(|&c| c == 0), "`clear` left something after line {n}");
                plain.coverage.fill(0);
            }
        }
    }

    #[test]
    fn the_ribbon_is_what_it_was() {
        let mut map = vec![0; COVERAGE_LEN];
        let mut ribbon = Ribbon::new(&mut map);
        let knots = ribbon.knots;
        let mut dice = Dice(2);
        for n in 0..120 {
            let mut look = look(dice.between(0.0, 18000.0));
            look.strands = if n % 3 == 0 { 11 } else { 22 };
            look.effect = [0, 1, 2, 3][n % 4];
            look.intensity = [1.0, 0.81, 0.4, 0.05][n % 4];
            if n % 5 == 0 {
                (look.dx, look.dy) = (dice.between(-45.0, 45.0), dice.between(-32.0, 32.0));
            }
            // Far enough to leave the map on one side.
            if n % 17 == 0 {
                (look.dx, look.dy) = (dice.between(-400.0, 400.0), dice.between(-300.0, 300.0));
            }
            ribbon.update(&look);
            let mut plain = Plain::new();
            plain.strands(&look, &knots);
            assert!(ribbon.coverage == &plain.coverage[..], "the maps differ for look {n}: {look:?}");
            limits_hold(&ribbon);
        }
    }

    #[test]
    fn rows_are_composed_as_they_were() {
        let mut map = vec![0; COVERAGE_LEN];
        let mut ribbon = Ribbon::new(&mut map);
        let mut dice = Dice(3);
        for n in 0..40 {
            let mut look = look(dice.between(0.0, 18000.0));
            look.multiply = n % 2 == 1;
            ribbon.update(&look);
            for _ in 0..400 {
                let y = (dice.roll() % 480) as usize;
                let x0 = (dice.roll() % 470) as usize;
                let width = 1 + (dice.roll() as usize % (WIDTH - x0));
                let src: Vec<Rgb565Pixel> = (0..width)
                    .map(|i| match n % 4 {
                        // Dark screen, pale screen, anything.
                        0 => Rgb565Pixel(0x0841),
                        1 => Rgb565Pixel(0xFEDB),
                        _ => Rgb565Pixel((dice.roll() >> (i % 3)) as u16),
                    })
                    .collect();
                let (mut now, mut then) = (vec![0xAA; width * 2], vec![0x55; width * 2]);
                ribbon.compose_row(y, x0, &src, &mut now);
                plain_compose_row(&ribbon, y, x0, &src, &mut then);
                assert!(now == then, "row {y} from {x0}, {width} wide, look {n}");
            }
        }
    }
}
