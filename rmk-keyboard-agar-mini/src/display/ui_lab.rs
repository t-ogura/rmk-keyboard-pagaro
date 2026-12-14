//! TRIAL: the screen being designed in ../ui-lab, on core 1. The screen is
//! the `agar-mini-ui-lab` crate, which builds ../ui-lab/slint/display.slint.
//!
//! Differences from `ui.rs`, all forced by that screen:
//! - It is drawn into a whole frame buffer (Slint draws `Path` only that
//!   way): 460 800 bytes, which with the rest does not fit in the 520 KiB of
//!   internal RAM. The buffer is in the PSRAM.
//! - Slint's heap is in the PSRAM too. On the PC (64-bit) the screen keeps
//!   about 840 KiB allocated and asks for 168 KiB blocks some 40 times per
//!   frame (one coverage mask per ribbon strand).
//! - Only the changed rectangles are sent to the panel.
//!
//! On the board since 2026-12-06. With `display-ui-lab-ribbon` the two things
//! that move all the time are kept out of the screen's own redraw: the ribbon
//! (drawn by the firmware into a coverage map and mixed in while a row goes
//! out) and the LED strips, the home screen's and the LED sheet's preview
//! (worked out by the library's own code, src/strip.rs of agar-mini-ui-lab,
//! and laid over the rows the same way). Measured that day, at
//! `opt-level = 3`, with the strip still drawn by Slint in a window of its
//! own: the ribbon at 14.6 to 15.0 frames a second, a frame of about 66 ms
//! (strip 12, ribbon 18, reading the rows from the PSRAM and mixing 31, the
//! rest waiting for the panel). Since 2026-12-07, with the strip by own
//! code: a frame of 53 ms (strip 1), 15.0 frames a second. What it took to get there
//! from 2.0 frames a second is in the hardware folder's
//! docs/blockers_and_validation.md, N-86. Three things to keep in mind here:
//! - core 0 must sleep between its jobs (`paced_matrix.rs`): both cores fetch
//!   their code through one port, and a core that never sleeps makes this
//!   one four times slower;
//! - anything in the screen that changes every tick makes Slint walk the
//!   whole screen (34 ms for the strip's 120 x 9 pixels), and an element that
//!   moves is redrawn over its whole box even if it shows nothing;
//! - the frame buffer is read at about 20 MB/s, whatever the code does.

#[cfg(feature = "display-ui-lab-ribbon")]
use agar_mini_ui_lab::ribbon::{self, Ribbon};
use agar_mini_ui_lab::saved::{self, Stored};
use agar_mini_ui_lab::{Dirty, HEIGHT, PIXELS, Rgb565Pixel, Touch, Ui, WIDTH};
use embassy_futures::select::{Either3, select3};
use embassy_time::{Duration, Instant, Timer};
use embedded_alloc::LlffHeap;

use super::{Panel, PsramRegion, TouchPanel, cst9220};
use crate::screen_state;

// The screen's layers are the keymap's.
const _: () = assert!(agar_mini_ui_lab::LAYERS == crate::keymap::NUM_LAYER);
const _: () = assert!(agar_mini_ui_lab::LED_LAYER as usize == crate::keymap::LAYER_LED);
const _: () = assert!(matches!(
    agar_mini_ui_lab::DEFAULT_LAYER_ROLES,
    (Some(crate::keymap::LAYER_SCROLL), crate::keymap::LAYER_MOUSE)
));

/// PSRAM layout: the frame buffer first, then Slint's heap.
const FRAME_BYTES: usize = PIXELS * 2;
const HEAP_SIZE: usize = 4 * 1024 * 1024;

#[global_allocator]
static HEAP: LlffHeap = LlffHeap::empty();

/// At most one frame per 33 ms (the screen's own timer period).
const ANIMATION_TICK: Duration = Duration::from_millis(33);
const TOUCH_POLL: Duration = Duration::from_millis(20);
/// sheet-slide: how long a sheet takes to slide in, in how many pictures,
/// and the row of its top edge when it has arrived (`sheet.y` of the screen).
#[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
const SLIDE_TIME: Duration = Duration::from_millis(500);
#[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
const SLIDE_FRAMES: u32 = 8;
#[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
const SHEET_TOP: usize = 93;
/// sheet-slide: pictures of the sheet's box that are kept behind the heap:
/// number 0 the home screen, numbers 1..=4 the sheets (by `Ui::panel`), each
/// as the screen last drew it WHILE NO FINGER WAS DOWN: a picture taken at
/// the moment a sheet is closed shows its close button as pressed (the user
/// saw that, 2026-12-07), one taken when a sheet opens the card that was
/// tapped. With them a slide begins at once, before the screen has drawn
/// what is to come (which takes it 0.2 s and more): see the loop.
#[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
const SLIDE_PICTURES: usize = 5;
/// sheet-slide: the sheet's box on the screen, from its top edge to the
/// bottom of the screen: first column, width, rows.
#[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
const SLIDE_BOX: (usize, usize, usize) = (8, 464, HEIGHT - SHEET_TOP);
/// `bench`: the script takes its next step this often (ms).
#[cfg(feature = "bench")]
const SCRIPT_STEP_MS: u64 = 1500;
/// While no finger is down, the touch controller is not asked more often
/// than this, whatever its INT line does (a line stuck low must not fill a
/// pass with reads of 2.5 ms each).
const TOUCH_READ_GAP: Duration = Duration::from_millis(10);

/// What the loop knows of the finger on the panel.
struct Finger {
    /// Where it is, while it is down.
    at: Option<(u16, u16)>,
    /// When the touch controller was last asked.
    read: Instant,
    /// When the finger came down (for the log).
    down: Instant,
    /// How many more reports without a finger the log may show.
    notes: u32,
    /// It has just come down or gone up, and no pass has shown yet what
    /// that did on the screen.
    #[cfg_attr(not(feature = "display-ui-lab-ribbon"), allow(dead_code))]
    fresh: bool,
}

/// Ask the touch controller if there is reason to, and hand what it says to
/// the screen. Returns whether it was asked.
///
/// Called at the end of a pass and several times within it (2026-12-07). It
/// used to be the end only, and there only INT's level counted: a pass on
/// the home screen takes 65 ms, so a quick tap that came and went within
/// one was never seen (the user: "瞬時にパッとタッチしたときに割と反応せず、
/// 長押しのように長めのタップをすることで反応する"). Now a finger that is
/// down is followed every `TOUCH_POLL`; one that is not is looked for by the
/// edge INT has made since the last look (`take_int_edge`), which is kept
/// while the loop draws.
///
/// A tap that is over before any read (it fell into a long stretch of
/// drawing, such as the 0.4 s of a sheet opening) is still not taken.
///
/// Within a pass it must be called only after the ribbon's and the strip's
/// look for that pass have been taken: a touch can open a sheet, and the
/// ribbon would hide under a sheet the screen has not drawn yet.
async fn serve_touch(touch: &mut TouchPanel, ui: &mut Ui, finger: &mut Finger, force: bool, pass: Instant) -> bool {
    let due = match finger.at {
        Some(_) => finger.read.elapsed() >= TOUCH_POLL,
        // (The gap first: asking for the edge forgets it.)
        None => finger.read.elapsed() >= TOUCH_READ_GAP && touch.take_int_edge(),
    };
    if !(force || due) {
        return false;
    }
    // (A read that fails is logged and dealt with by the driver.)
    let report = touch.read_raw().await;
    finger.read = Instant::now();
    let point = report.as_ref().and_then(cst9220::parse);
    match (point, finger.at) {
        (Some(p), None) => {
            finger.down = finger.read;
            info!("touch: down at {},{}, read {} ms into the pass", p.x, p.y, pass.elapsed().as_millis());
            ui.touch(Touch::Down { x: p.x, y: p.y });
            finger.fresh = true;
        }
        (Some(p), Some(_)) => ui.touch(Touch::Move { x: p.x, y: p.y }),
        (None, Some((x, y))) => {
            info!("touch: up after {} ms", finger.down.elapsed().as_millis());
            ui.touch(Touch::Up { x, y });
            finger.fresh = true;
        }
        (None, None) => {
            // INT said something and the finger is not in the report: one
            // that was gone before the read, or the report of its lifting.
            // The first few are shown, to learn what such a report holds.
            if let Some(r) = report.filter(|_| finger.notes > 0) {
                finger.notes -= 1;
                info!(
                    "touch: a report without a finger: {:#04x} {:#04x} {:#04x} {:#04x} {:#04x} {:#04x} {:#04x} {:#04x}",
                    r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7]
                );
            }
        }
    }
    finger.at = point.map(|p| (p.x, p.y));
    true
}

/// display-ui-lab-ribbon: the ribbon is drawn by the firmware (see
/// agar-mini-ui-lab/src/ribbon.rs). The frame buffer then holds the screen
/// WITHOUT the ribbon; it is mixed in while a row goes out to the panel.
#[cfg(feature = "display-ui-lab-ribbon")]
const RIBBON_STRANDS: u8 = 22;
/// The ribbon moves at most this often (15 frames per second).
#[cfg(feature = "display-ui-lab-ribbon")]
const RIBBON_FRAME: Duration = Duration::from_millis(67);
/// If the ribbon's next frame is due within this time, the loop waits for it
/// instead of starting a pass for something else (the LED strip, a timer of
/// the screen): such a pass takes about 16 ms, and the ribbon's frame would
/// be late by what is left of it. Seen on the board 2026-12-06: with a ribbon
/// frame of 62 ms a strip-only pass slipped into every gap, and the ribbon
/// came every 80 ms.
#[cfg(feature = "display-ui-lab-ribbon")]
const RIBBON_WAIT: Duration = Duration::from_millis(20);

/// The windows to send for what Slint, the ribbon and the LED strips changed:
/// boxes that overlap become one, the others go out each by itself (a box
/// around the ribbon and the far-away strip would send all that lies between).
fn windows<const N: usize>(mut boxes: [Option<Dirty>; N]) -> [Option<Dirty>; N] {
    let overlap = |a: Dirty, b: Dirty| {
        !(a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y)
    };
    // N boxes: N - 1 passes are enough for every chain of overlaps.
    for _ in 1..N {
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                if let (Some(a), Some(b)) = (boxes[i], boxes[j]) {
                    if overlap(a, b) {
                        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                        let right = (a.x + a.width).max(b.x + b.width);
                        let bottom = (a.y + a.height).max(b.y + b.height);
                        boxes[i] = Some(Dirty { x, y, width: right - x, height: bottom - y });
                        boxes[j] = None;
                    }
                }
            }
        }
    }
    boxes
}
const IDLE_MAX: Duration = Duration::from_secs(1);

/// A changed setting is stored once nothing has changed for this long.
const SAVE_AFTER: Duration = Duration::from_secs(3);

/// The frame rate is logged this often (only if anything was drawn).
const STATS_PERIOD: Duration = Duration::from_secs(5);

/// The parts of one pass of the loop. Each is timed by itself, and the
/// sampler of `bench.rs` is told which one is running.
mod part {
    #![allow(dead_code)] // which ones are used depends on the features
    /// Waiting for the next pass (nothing is charged to it).
    pub const IDLE: usize = 1;
    /// The loop's own work: state, settings, brightness.
    pub const OTHER: usize = 2;
    /// Slint's timers and animations.
    pub const TIMERS: usize = 3;
    /// Slint redrawing what changed into the frame buffer.
    pub const RENDER: usize = 4;
    /// Reading from the screen what the ribbon looks like now.
    pub const LOOK: usize = 5;
    /// Drawing the ribbon into its coverage map.
    pub const UPDATE: usize = 6;
    /// Window and write commands to the panel.
    pub const WINDOW: usize = 7;
    /// (Until 2026-12-06: copying a row of the frame buffer out of the PSRAM.
    /// That is now part of `MIX`.)
    pub const READ: usize = 8;
    /// Reading the row from the frame buffer (PSRAM), mixing the ribbon in,
    /// byte order for the panel.
    pub const MIX: usize = 9;
    /// The row going out to the panel.
    pub const SEND: usize = 10;
    /// `bench` builds: `RENDER` for the frame in which a sheet opens, kept
    /// apart so that the sampler shows what that one frame is made of.
    pub const OPEN: usize = 11;
    pub const COUNT: usize = 12;
    pub const NAMES: [&str; COUNT] =
        ["", "idle", "other", "timers", "render", "look", "update", "window", "read", "mix", "send", "open"];
}

/// Time, and (`bench` builds) accesses and misses of the cache in front of
/// the flash and the PSRAM. The cache's counters are for both cores.
#[derive(Clone, Copy, Default)]
struct Cost {
    us: u32,
    accesses: u32,
    misses: u32,
}

#[inline(always)]
fn cache_counts() -> (u32, u32) {
    #[cfg(feature = "bench")]
    return crate::bench::xip_counts();
    #[cfg(not(feature = "bench"))]
    (0, 0)
}

/// Charges the time between two calls of `next` to a part.
struct Lap {
    at: Instant,
    counts: (u32, u32),
    part: usize,
}

impl Lap {
    fn start(part: usize) -> Self {
        #[cfg(feature = "bench")]
        crate::bench::set_phase(part as u8);
        Self { at: Instant::now(), counts: cache_counts(), part }
    }

    /// What has passed since the last call belongs to the part named then;
    /// `part` begins now.
    #[inline(always)]
    fn next(&mut self, costs: &mut [Cost; part::COUNT], part: usize) {
        let now = Instant::now();
        let counts = cache_counts();
        let cost = &mut costs[self.part];
        cost.us += (now - self.at).as_micros() as u32;
        let accesses = counts.0.wrapping_sub(self.counts.0);
        cost.accesses += accesses;
        cost.misses += accesses.wrapping_sub(counts.1.wrapping_sub(self.counts.1));
        (self.at, self.counts, self.part) = (now, counts, part);
        #[cfg(feature = "bench")]
        crate::bench::set_phase(part as u8);
    }
}

/// What the frames of one `STATS_PERIOD` cost.
struct Stats {
    since: Instant,
    frames: u32,
    /// Of passes that sent a frame.
    costs: [Cost; part::COUNT],
    all_us: u32,
    worst_ms: u32,
    pixels: u32,
    rows: u32,
    /// Frames in which the ribbon was drawn anew.
    ribbon_frames: u32,
    /// Frames in which the screen itself (Slint) redrew something, what
    /// those frames took from start to end, and the longest of them.
    slint_frames: u32,
    slint_frames_us: u32,
    slint_frame_worst_ms: u32,
    /// The last box the screen itself redrew.
    screen_box: Option<Dirty>,
    /// The last boxes Slint and the ribbon reported: x, y, width, height.
    slint_box: Option<Dirty>,
    ribbon_box: Option<Dirty>,
    /// Sums of `Ribbon::profile` over the frames.
    #[cfg(all(feature = "bench", feature = "display-ui-lab-ribbon"))]
    ribbon: ribbon::Profile,
}

impl Stats {
    fn new() -> Self {
        #[cfg(feature = "bench")]
        crate::bench::xip_counts_clear();
        Self {
            since: Instant::now(),
            frames: 0,
            costs: [Cost::default(); part::COUNT],
            all_us: 0,
            worst_ms: 0,
            pixels: 0,
            rows: 0,
            ribbon_frames: 0,
            slint_frames: 0,
            slint_frames_us: 0,
            slint_frame_worst_ms: 0,
            screen_box: None,
            slint_box: None,
            ribbon_box: None,
            #[cfg(all(feature = "bench", feature = "display-ui-lab-ribbon"))]
            ribbon: ribbon::Profile::default(),
        }
    }
}

/// What the frames of `Stats` were measured under (`bench` builds; otherwise
/// only the first).
const MODES: [&str; 3] = ["", " [core 0 parked]", ""];

impl Stats {
    /// `sent`, `ribbon`: frames of all modes in the period, and those of
    /// them in which the ribbon was drawn anew.
    fn log(&self, mode: usize, sent: u32, ribbon_sent: u32) {
        let Some(per) = self.all_us.checked_div(self.frames) else {
            return;
        };
        let n = self.frames;
        let us = |part: usize| self.costs[part].us / n;
        let slint = us(part::TIMERS) + us(part::RENDER);
        let ribbon = us(part::LOOK) + us(part::UPDATE);
        let tenths = sent * 10 / STATS_PERIOD.as_secs() as u32;
        let ribbon_tenths = ribbon_sent * 10 / STATS_PERIOD.as_secs() as u32;
        if mode == 0 {
            info!(
                "ui-lab: {}.{} frames/s, the ribbon {}.{}; a frame {} ms (Slint {}, ribbon {}, panel {}), worst {} ms; {} % of the screen per frame; heap used {}",
                tenths / 10,
                tenths % 10,
                ribbon_tenths / 10,
                ribbon_tenths % 10,
                per / 1000,
                slint / 1000,
                ribbon / 1000,
                per.saturating_sub(slint + ribbon) / 1000,
                self.worst_ms,
                self.pixels / n * 100 / PIXELS as u32,
                HEAP.used()
            );
        }
        let (sw, sh, sx, sy) = boxed(self.slint_box);
        let (rw, rh, rx, ry) = boxed(self.ribbon_box);
        info!(
            "ui-lab:{} {} frames of {} us: other {}, timers {}, render {}, look {}, update {}, window {}, read {}, mix {}, send {}; {} rows; last boxes: Slint {}x{}+{}+{}, ribbon {}x{}+{}+{}",
            MODES[mode],
            n,
            per,
            us(part::OTHER),
            us(part::TIMERS),
            us(part::RENDER),
            us(part::LOOK),
            us(part::UPDATE),
            us(part::WINDOW),
            us(part::READ),
            us(part::MIX),
            us(part::SEND),
            self.rows / n,
            sw, sh, sx, sy,
            rw, rh, rx, ry
        );
        if let Some(per) = self.slint_frames_us.checked_div(self.slint_frames) {
            let (w, h, x, y) = boxed(self.screen_box);
            info!(
                "ui-lab:{} the screen itself redrew in {} frames: {} ms a frame from start to end, the longest {} ms; last box {}x{}+{}+{}",
                MODES[mode],
                self.slint_frames,
                per / 1000,
                self.slint_frame_worst_ms,
                w, h, x, y
            );
        }
        #[cfg(feature = "bench")]
        {
            if mode == 0 {
                let (used, size) = super::core1_stack_used();
                info!("ui-lab: core 1 stack used {} of {} bytes", used, size);
            }
            #[cfg(feature = "display-ui-lab-ribbon")]
            info!(
                "ui-lab:{} ribbon update, per frame: clear {} us, strands {} us, rest {} us; {} lines, {} pixels plotted",
                MODES[mode],
                self.ribbon.clear / n,
                self.ribbon.strands / n,
                self.ribbon.rest / n,
                self.ribbon.lines / n,
                self.ribbon.plots / n
            );
            for part in part::OTHER..part::COUNT {
                let cost = self.costs[part];
                info!(
                    "ui-lab:{} cache, per frame: {}: {} us, {} accesses, {} misses",
                    MODES[mode],
                    part::NAMES[part],
                    cost.us / n,
                    cost.accesses / n,
                    cost.misses / n
                );
            }
        }
    }
}

/// Width, height, x and y of a box for the log; all zero for none.
fn boxed(dirty: Option<Dirty>) -> (u16, u16, u16, u16) {
    dirty.map_or((0, 0, 0, 0), |d| (d.width, d.height, d.x, d.y))
}

/// Make atomics work on memory in the PSRAM, for the core that calls this.
///
/// Slint counts references with atomics (`VRc`, `SharedString`, ...), which
/// on this CPU are exclusive load / store pairs. embassy-rp sets
/// ACTLR.EXTEXCLALL on both cores, so that every exclusive access is checked
/// by the bus's global monitor: that is what makes atomics safe between the
/// cores. The PSRAM window never confirms an exclusive access, so the store
/// fails every time and the retry loop never ends. Seen on the board on
/// 2026-12-06: `LabWindow::new()` did not come back, and the sampler of
/// `bench.rs` found core 1 in `ldaex / adds / stlex / cmp / bne`.
///
/// Here: internal SRAM becomes a shareable region in this core's MPU, so
/// its exclusive accesses still go to the global monitor (atomics shared
/// with core 0 stay correct); then EXTEXCLALL is cleared, and everything
/// outside that region (the PSRAM) is checked by the core's own monitor
/// only. That is enough as long as only this core touches the heap: the
/// local monitor is cleared by every exception, so interrupts are covered.
/// Returns (MPU regions the core has, ACTLR before, ACTLR after).
fn local_exclusives_outside_sram() -> (u32, u32, u32) {
    const ACTLR: *mut u32 = 0xE000_E008 as *mut u32;
    const MPU_TYPE: *const u32 = 0xE000_ED90 as *const u32;
    const MPU_CTRL: *mut u32 = 0xE000_ED94 as *mut u32;
    const MPU_RNR: *mut u32 = 0xE000_ED98 as *mut u32;
    const MPU_RBAR: *mut u32 = 0xE000_ED9C as *mut u32;
    const MPU_RLAR: *mut u32 = 0xE000_EDA0 as *mut u32;
    const MPU_MAIR0: *mut u32 = 0xE000_EDC0 as *mut u32;
    // SAFETY: this core's own system registers. The MPU is not used by
    // embassy-rp on this chip (the stack guard is MSPLIM). The region gives
    // the same access as the default map (read, write, execute: the flash
    // helper runs from RAM), plus the shareable attribute.
    unsafe {
        let regions = (MPU_TYPE.read_volatile() >> 8) & 0xff;
        let before = ACTLR.read_volatile();
        MPU_MAIR0.write_volatile(0xFF); // attribute 0: normal memory
        MPU_RNR.write_volatile(0);
        // base 0x2000_0000, inner shareable (3 << 3), read/write for all (1 << 1), executable
        MPU_RBAR.write_volatile(0x2000_0000 | (3 << 3) | (1 << 1));
        // limit 0x2008_1FFF (the whole 520 KiB), attribute 0, enabled
        MPU_RLAR.write_volatile(0x2008_1FE0 | 1);
        MPU_CTRL.write_volatile(0b101); // on, default map everywhere else
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        ACTLR.write_volatile(before & !(1 << 29));
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        (regions, before, ACTLR.read_volatile())
    }
}

pub async fn run(mut panel: Panel, mut touch: TouchPanel, psram: Option<PsramRegion>) -> ! {
    let Some(psram) = psram.filter(|p| p.size >= FRAME_BYTES + HEAP_SIZE) else {
        error!("ui-lab: no PSRAM, the screen cannot run");
        // Say so on the panel too: text drawn row by row, without Slint.
        let mut row = [0u8; WIDTH * 2];
        panel
            .set_window(0, 0, WIDTH as u16 - 1, HEIGHT as u16 - 1)
            .await;
        panel.begin_pixels().await;
        for y in 0..HEIGHT {
            agar_mini_ui_lab::notice::row(&agar_mini_ui_lab::notice::NO_PSRAM, y, &mut row);
            panel.pixels(&row).await;
        }
        panel.end_pixels().await;
        loop {
            Timer::after_secs(3600).await;
        }
    };
    // SAFETY: the PSRAM is mapped and used by nothing else; the two areas do
    // not overlap; the base is 4-byte aligned. Called once.
    // Marks through the start-up (2026-12-06): on the board this task went
    // silent somewhere between here and "ui-lab: started".
    let (regions, before, after) = local_exclusives_outside_sram();
    info!(
        "ui-lab: core 1 MPU has {} regions; ACTLR {:#010x} -> {:#010x} (bit 29 cleared: exclusives outside SRAM are local)",
        regions,
        before,
        after
    );
    // An atomic on the PSRAM, the thing that used to spin for ever.
    {
        // SAFETY: inside the mapped PSRAM, aligned, used by nothing yet.
        let counter = unsafe { &*((psram.base + FRAME_BYTES) as *const core::sync::atomic::AtomicU32) };
        counter.store(41, core::sync::atomic::Ordering::Relaxed);
        let was = counter.fetch_add(1, core::sync::atomic::Ordering::AcqRel);
        info!("ui-lab: atomic add on the PSRAM: {} -> {}", was, counter.load(core::sync::atomic::Ordering::Relaxed));
    }
    info!("ui-lab: PSRAM {} bytes at {:#010x}; first write", psram.size, psram.base);
    {
        let first = psram.base as *mut u32;
        let last = (psram.base + FRAME_BYTES + HEAP_SIZE - 4) as *mut u32;
        // SAFETY: inside the mapped PSRAM, 4-byte aligned, used by nothing yet.
        let (a, b) = unsafe {
            first.write_volatile(0xA5A5_5A5A);
            last.write_volatile(0x1234_5678);
            (first.read_volatile(), last.read_volatile())
        };
        info!("ui-lab: PSRAM read back {:#010x} (a5a55a5a) and {:#010x} (12345678)", a, b);
    }
    // The area the heap is about to get, tested as a heap uses it (2026-12-06).
    #[cfg(feature = "bench")]
    {
        let hash = |i: usize| (i as u32).wrapping_mul(0x9E37_79B9) ^ (i as u32 >> 7);
        let words = HEAP_SIZE / 4;
        let word = (psram.base + FRAME_BYTES) as *mut u32;
        let byte = word as *mut u8;
        // SAFETY (all of this block): inside the mapped PSRAM, used by nothing yet.
        let mark = Instant::now();
        for i in 0..words {
            unsafe { word.add(i).write_volatile(hash(i)) };
        }
        info!("ui-lab: PSRAM test, {} words written in {} ms", words, mark.elapsed().as_millis());
        let check_words = |from: usize, label: &str| {
            let mark = Instant::now();
            let (mut bad, mut first) = (0u32, usize::MAX);
            for i in from..words {
                if unsafe { word.add(i).read_volatile() } != hash(i) {
                    bad += 1;
                    first = first.min(i * 4);
                }
            }
            info!(
                "ui-lab: PSRAM test, words {}: {} wrong of {} (first at offset {:#x}), read in {} ms",
                label,
                bad,
                words - from,
                first,
                mark.elapsed().as_millis()
            );
        };
        check_words(0, "at once");
        Timer::after_secs(2).await;
        check_words(0, "2 s later");
        // Single bytes over the first 256 KiB.
        let n = 256 * 1024;
        for i in 0..n {
            unsafe { byte.add(i).write_volatile((hash(i) >> 11) as u8) };
        }
        let bad = (0..n).filter(|&i| unsafe { byte.add(i).read_volatile() } != (hash(i) >> 11) as u8).count();
        info!("ui-lab: PSRAM test, single bytes: {} wrong of {}", bad, n);
        // Copies of 61 bytes at every alignment, as a heap's users make them.
        let mut chunk = [0u8; 61];
        let mut at = 0;
        while at + 61 <= n {
            for (j, b) in chunk.iter_mut().enumerate() {
                *b = (hash(at + j) >> 5) as u8;
            }
            unsafe { core::ptr::copy_nonoverlapping(chunk.as_ptr(), byte.add(at), 61) };
            at += 61;
        }
        let bad = (0..at).filter(|&i| unsafe { byte.add(i).read_volatile() } != (hash(i) >> 5) as u8).count();
        info!("ui-lab: PSRAM test, copies of 61 bytes: {} wrong of {}", bad, at);
        // What lies above the 256 KiB must be as it was.
        check_words(n / 4, "above the byte tests");
    }
    // The ribbon's coverage map: 172 800 bytes of internal RAM (every pixel
    // of a line is a write; the PSRAM is too slow for that).
    #[cfg(feature = "display-ui-lab-ribbon")]
    let coverage = {
        static mut COVERAGE: [u8; ribbon::COVERAGE_LEN] = [0; ribbon::COVERAGE_LEN];
        // SAFETY: `run` is called once, and nothing else names COVERAGE.
        unsafe { &mut *core::ptr::addr_of_mut!(COVERAGE) }
    };
    // What moving data between the two memories costs (both are still free).
    #[cfg(all(feature = "bench", feature = "display-ui-lab-ribbon"))]
    crate::bench::memory_check(psram.base as *mut u8, coverage.as_mut_ptr());
    let frame = unsafe {
        HEAP.init(psram.base + FRAME_BYTES, HEAP_SIZE);
        core::slice::from_raw_parts_mut(psram.base as *mut Rgb565Pixel, PIXELS)
    };
    // sheet-slide: room for `SLIDE_PICTURES` pictures of the sheet's box, in
    // the PSRAM behind the heap (the frame and the heap take 4.4 of its
    // 8 MB; these take 1.8).
    #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
    let mut kept: Option<&mut [Rgb565Pixel]> = {
        let pixels = SLIDE_BOX.1 * SLIDE_BOX.2 * SLIDE_PICTURES;
        (psram.size >= FRAME_BYTES + HEAP_SIZE + pixels * 2).then(|| unsafe {
            // SAFETY: inside the PSRAM (checked), behind the frame and the
            // heap, used by nothing else; made once.
            core::slice::from_raw_parts_mut((psram.base + FRAME_BYTES + HEAP_SIZE) as *mut Rgb565Pixel, pixels)
        })
    };
    // sheet-slide: the settings each sheet's picture was drawn for (`None`:
    // no picture); which sheet is open; and whether the frame buffer shows
    // it on its first page with nobody pulling it, and for which settings,
    // as of the last pass.
    #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
    let mut remembered: [Option<agar_mini_ui_lab::Settings>; SLIDE_PICTURES] = [None; SLIDE_PICTURES];
    #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
    let (mut sheet_slot, mut sheet_clean, mut sheet_settings) = (0usize, false, None::<agar_mini_ui_lab::Settings>);
    // sheet-slide: what the screen has redrawn in the box since the picture
    // of what is shown was last brought up to date (left, top, right,
    // bottom), and: the home screen's picture has been whole once.
    #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
    let (mut kept_behind, mut home_kept) = (None::<(usize, usize, usize, usize)>, false);
    let mark = Instant::now();
    frame.fill(Rgb565Pixel(0));
    info!("ui-lab: frame of {} bytes cleared in {} ms", FRAME_BYTES, mark.elapsed().as_millis());

    let mark = Instant::now();
    let mut ui = Ui::new(|| Instant::now().as_millis());
    info!("ui-lab: screen built in {} ms", mark.elapsed().as_millis());
    // Colours for the case this firmware was built for.
    #[cfg(feature = "case-pink")]
    ui.set_theme(1);
    info!(
        "ui-lab: started, heap used {} of {} bytes",
        HEAP.used(),
        HEAP_SIZE
    );

    #[cfg(feature = "display-ui-lab-ribbon")]
    let (mut ribbon, mut ribbon_drawn) = (Ribbon::new(coverage), Instant::MIN);
    // The layer's number was moving in the pass before this one.
    #[cfg(feature = "display-ui-lab-ribbon")]
    let mut layer_was_moving = false;
    #[cfg(all(feature = "bench", feature = "display-ui-lab-ribbon"))]
    ribbon.set_clock(|| Instant::now().as_micros());

    let mut finger = Finger { at: None, read: Instant::now(), down: Instant::now(), notes: 20, fresh: false };
    // sheet-slide: a sheet was open when the last pass looked.
    #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
    let mut sheet_open = false;
    // One row, as the panel wants it: RGB565 with the high byte first. Two of
    // them: while one goes out to the panel, the next row is made in the other.
    let mut row_a = [0u8; WIDTH * 2];
    let mut row_b = [0u8; WIDTH * 2];
    // The brightness the panel was last told (0 = display off).
    let mut panel_level: Option<u8> = None;
    // `bench` builds measure some frames under other conditions, each kept
    // apart: see `MODES`.
    let mut stats = [Stats::new(), Stats::new(), Stats::new()];
    #[cfg(feature = "bench")]
    let mut passes = 0u32;
    // `bench` builds act for the hands (see the loop): which step of the
    // script is running, and a finger that is down and has to come up.
    #[cfg(feature = "bench")]
    let (mut script_step, mut script_finger) = (u32::MAX, None::<(u16, u16)>);
    #[cfg(feature = "bench")]
    let mut script_opening = false;
    // What storage holds, as far as this side knows, and a change that is
    // waiting to be written: settings are stored once they have been left
    // alone for a while, so that a dragged slider is one write, not hundreds.
    let mut stored = saved::encode(&ui.settings());
    let mut unsaved: Option<(Stored, Instant)> = None;
    loop {
        // Once, shortly after start-up: what was set before the power went.
        if let Some(read) = crate::settings::take_read() {
            let restored = saved::decode(&read, ui.settings());
            ui.apply(&restored);
            stored = saved::encode(&ui.settings());
            unsaved = None;
        }
        #[cfg(not(feature = "bench"))]
        ui.set_state(screen_state::snapshot());
        // Measurement builds: nobody is at the board, so a script acts for
        // the hands, a step every 3 s, to see what each costs: the layer
        // changes; a tap on the first card (its sheet slides in); a tap on
        // the sheet's close button; the trackball rolls for a second.
        #[cfg(feature = "bench")]
        {
            let now = Instant::now().as_millis();
            let step = (now / SCRIPT_STEP_MS) as u32;
            let mut state = screen_state::snapshot();
            state.layer = (step / 4 % 4) as u8;
            ui.set_state(state);
            if let Some((x, y)) = script_finger.take() {
                ui.touch(Touch::Up { x, y });
                finger.fresh = true;
                script_opening = step % 4 == 1;
            } else if step != script_step {
                let tap = match step % 4 {
                    // The BALL card and the LED card in turn: the LED sheet has
                    // a strip that moves, so the screen redraws all the time.
                    1 => Some(if step / 4 % 2 == 0 { (80, 395) } else { (380, 390) }),
                    2 => Some((426, 135)),
                    _ => None,
                };
                if let Some((x, y)) = tap {
                    ui.touch(Touch::Down { x, y });
                    finger.fresh = true;
                    script_finger = Some((x, y));
                }
            }
            script_step = step;
            if step % 4 == 3 && now % SCRIPT_STEP_MS < 1000 {
                ui.trackball_moved(30, 12);
            }
        }
        // What the hands did since the last pass: the ribbon answers the
        // encoders and the trackball, and any of it keeps the panel lit.
        let input = screen_state::take_input();
        for _ in 0..input.encoder_left.unsigned_abs() {
            ui.left_encoder_turned(input.encoder_left.signum() as i8);
        }
        for _ in 0..input.encoder_center.unsigned_abs() {
            ui.encoder_turned(input.encoder_center.signum() as i8);
        }
        if input.ball != (0, 0) {
            ui.trackball_moved(input.ball.0, input.ball.1);
        }
        if input.key_pressed {
            ui.activity();
        }
        // Keys from Vial's User tab that change the Trackball sheet's settings.
        for _ in 0..input.cpi_keys.unsigned_abs() {
            ui.cpi_key(input.cpi_keys > 0);
        }
        if input.scroll_toggles % 2 != 0 {
            ui.toggle_scroll_ball();
        }
        if input.auto_mouse_toggles % 2 != 0 {
            ui.toggle_auto_mouse();
        }
        // One pass in six with core 0 parked (`bench.rs` says why).
        #[cfg(feature = "bench")]
        let mode = {
            passes += 1;
            match passes % 6 {
                3 if crate::bench::park_core0() => 1,
                _ => 0,
            }
        };
        #[cfg(not(feature = "bench"))]
        let mode = 0;
        let started = Instant::now();
        let mut costs = [Cost::default(); part::COUNT];
        let mut lap = Lap::start(part::OTHER);

        // The screen's display settings and the idle time decide the panel's
        // brightness: dimmed after a while, off after a longer while.
        let level = ui.panel_level();
        if panel_level != Some(level) {
            if level == 0 {
                panel.display_on(false).await;
            } else {
                panel.set_brightness(level).await;
                if panel_level == Some(0) {
                    panel.display_on(true).await;
                }
            }
            panel_level = Some(level);
        }
        screen_state::set_screen_resting(ui.resting());
        // The key LEDs follow the screen's Light studio, the trackball its
        // Trackball sheet.
        let set = ui.settings();
        crate::pointing_mode::set_preferences(set.cpi, set.scroll_ball, set.invert_y, set.scroll_divisor(), set.pan);
        // The mouse layer: RMK's runner reads these at each motion.
        rmk::keyboard::set_auto_mouse_enabled(set.auto_mouse);
        rmk::keyboard::set_auto_mouse_timeout(Some(embassy_time::Duration::from_millis(set.auto_mouse_wait_ms() as u64)));
        // The scroll and mouse layers: the Display sheet's Layers tab. While
        // the scroll layer is up the mouse layer stays down.
        crate::pointing_mode::set_layers(set.scroll_layer, set.mouse_layer);
        rmk::keyboard::set_auto_mouse_layer(Some(set.mouse_layer));
        rmk::keyboard::set_auto_mouse_exclude_layers(Some(set.scroll_layer.as_slice()));
        let now = saved::encode(&set);
        if now == stored {
            unsaved = None;
        } else if unsaved.is_none_or(|(waiting, _)| waiting != now) {
            unsaved = Some((now, Instant::now()));
        } else if unsaved.is_some_and(|(_, since)| since.elapsed() >= SAVE_AFTER) {
            crate::settings::write(now);
            stored = now;
            unsaved = None;
        }
        let led = |light: agar_mini_ui_lab::LedLight| agar_mini_led::Settings {
            effect: light.effect,
            palette: light.palette,
            tint: light.rgb,
            brightness: light.brightness,
            speed: light.speed,
            flow: light.flow,
            tint_from: light.tint_from,
        };
        crate::led::set_lights(
            led(set.keys()),
            set.side.own.then(|| led(set.side.light)),
            set.ball.own.then(|| led(set.ball.light)),
        );

        let mut ribbon_moving = false;
        // Nothing is drawn while the panel is off; what changed meanwhile is
        // drawn when it wakes.
        if !ui.asleep() {
            // sheet-slide: has a sheet just been opened or closed? Then it slides,
            // and if the picture for it is at hand it slides AT ONCE, before the
            // screen has drawn anything (that is what made a sheet wait 0.24 to
            // 0.29 s before it moved, measured 2026-12-07):
            // - closing: the sheet is still in the frame buffer, and the home
            //   screen as it was before the sheet opened is picture 0. Eight
            //   pictures, the sheet lower each time. Then the screen draws
            //   the home screen.
            // - opening: if the sheet's picture was drawn for the settings as
            //   they are now, eight pictures of it coming up. Then the screen
            //   draws the sheet. Without such a picture the screen draws
            //   first and the slide follows (`slow_open`, further down).
            // The pictures themselves are kept up to date at the end of every
            // pass, further down.
            // Either way the frame the screen draws goes out last, as always:
            // it sets right whatever a kept picture had wrong (a card's value
            // after a setting was changed) and brings or takes the dimming
            // round the sheet.
            #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
            let slow_open = {
                let panel_now = ui.panel() as usize;
                let open = panel_now != 0;
                let (opened, closed) = (open && !sheet_open, !open && sheet_open);
                sheet_open = open;
                let (x0, width, rows) = SLIDE_BOX;
                let size = width * rows;
                let mut slow_open = opened;
                if let Some(kept) = kept.as_deref_mut().filter(|_| opened || closed) {
                    let begun = Instant::now();
                    let mut shown = 0u32;
                    if opened {
                        sheet_slot = panel_now.min(SLIDE_PICTURES - 1);
                        if remembered[sheet_slot] == Some(ui.settings()) {
                            slow_open = false;
                            // The LED sheet's preview strip is not in its
                            // picture (it is not in the frame buffer either):
                            // it is drawn now, as the sheet is going to show
                            // it, and laid over the picture's rows.
                            ui.update_sheet_strip();
                            let sheet = &kept[sheet_slot * size..(sheet_slot + 1) * size];
                            for step in 1..=SLIDE_FRAMES {
                                // Fast at first, slower as it arrives.
                                let left = (SLIDE_FRAMES - step) as usize;
                                let top = SHEET_TOP + rows * left * left / (SLIDE_FRAMES * SLIDE_FRAMES) as usize;
                                let y0 = top & !1;
                                panel
                                    .set_window(x0 as u16, y0 as u16, (x0 + width - 1) as u16, (HEIGHT - 1) as u16)
                                    .await;
                                panel.begin_pixels().await;
                                // Above the sheet's edge (one row at most: the
                                // window starts on an even row) the home screen
                                // as the panel shows it: the frame buffer's row
                                // WITH the ribbon and the strip. (Sent bare, as
                                // it was at first, that row lost its ribbon: the
                                // user saw the line, 2026-12-07.)
                                macro_rules! slide_row {
                                    ($y:expr, $out:expr) => {{
                                        let y: usize = $y;
                                        if y < top {
                                            let pixels = &frame[y * WIDTH + x0..y * WIDTH + x0 + width];
                                            ribbon.compose_row(y, x0, pixels, $out);
                                            ui.strip_over_row(y, x0, $out);
                                        } else {
                                            let from = (y - top) * width;
                                            for (px, bytes) in sheet[from..from + width].iter().zip($out.chunks_exact_mut(2)) {
                                                bytes.copy_from_slice(&px.0.to_be_bytes());
                                            }
                                            ui.sheet_strip_over_row(SHEET_TOP + y - top, x0, $out);
                                        }
                                    }};
                                }
                                slide_row!(y0, &mut row_a[..width * 2]);
                                for y in (y0..HEIGHT).step_by(2) {
                                    {
                                        let sending = panel.pixels_start(&row_a[..width * 2]);
                                        slide_row!(y + 1, &mut row_b[..width * 2]);
                                        sending.await;
                                    }
                                    {
                                        let sending = panel.pixels_start(&row_b[..width * 2]);
                                        if y + 2 < HEIGHT {
                                            slide_row!(y + 2, &mut row_a[..width * 2]);
                                        }
                                        sending.await;
                                    }
                                }
                                panel.end_pixels().await;
                                shown += 1;
                                Timer::at(begun + SLIDE_TIME * step / SLIDE_FRAMES).await;
                            }
                            info!(
                                "ui-lab: a sheet slid in from its picture: {} pictures in {} ms; the screen draws it now",
                                shown,
                                begun.elapsed().as_millis()
                            );
                        }
                    } else if home_kept {
                        // The home screen's rows go out mixed with the ribbon and
                        // the strip as every row does: both as they are without a
                        // sheet in front.
                        ui.update_strip();
                        let look = ui.ribbon_look(Instant::now().as_millis(), RIBBON_STRANDS);
                        ribbon.update(&look);
                        // (Not a later time than the pass's own: the loop takes
                        // `started - ribbon_drawn` further down.)
                        ribbon_drawn = started;
                        {
                            let home = &kept[..size];
                            for step in 1..=SLIDE_FRAMES {
                                // Slow at first, then faster; gone with the last.
                                let gone = step as usize;
                                let top = SHEET_TOP + rows * gone * gone / (SLIDE_FRAMES * SLIDE_FRAMES) as usize;
                                let y0 = SHEET_TOP & !1;
                                panel
                                    .set_window(x0 as u16, y0 as u16, (x0 + width - 1) as u16, (HEIGHT - 1) as u16)
                                    .await;
                                panel.begin_pixels().await;
                                // The row above the box (the window starts on an
                                // even row) from the frame buffer, with the ribbon
                                // as every row of it has it on the panel; the home
                                // screen down to the sheet's edge, with the ribbon
                                // and the strip; below it the sheet, from its
                                // first row on, bare.
                                macro_rules! slide_row {
                                    ($y:expr, $out:expr) => {{
                                        let y: usize = $y;
                                        if y < SHEET_TOP {
                                            let pixels = &frame[y * WIDTH + x0..y * WIDTH + x0 + width];
                                            ribbon.compose_row(y, x0, pixels, $out);
                                        } else if y < top {
                                            let pixels = &home[(y - SHEET_TOP) * width..(y - SHEET_TOP + 1) * width];
                                            ribbon.compose_row(y, x0, pixels, $out);
                                            ui.strip_over_row(y, x0, $out);
                                        } else {
                                            let from = (SHEET_TOP + y - top) * WIDTH + x0;
                                            for (px, bytes) in frame[from..from + width].iter().zip($out.chunks_exact_mut(2)) {
                                                bytes.copy_from_slice(&px.0.to_be_bytes());
                                            }
                                            // (The LED sheet's preview strip, as
                                            // it was when the sheet was last sent.)
                                            ui.sheet_strip_over_row(SHEET_TOP + y - top, x0, $out);
                                        }
                                    }};
                                }
                                slide_row!(y0, &mut row_a[..width * 2]);
                                for y in (y0..HEIGHT).step_by(2) {
                                    {
                                        let sending = panel.pixels_start(&row_a[..width * 2]);
                                        slide_row!(y + 1, &mut row_b[..width * 2]);
                                        sending.await;
                                    }
                                    {
                                        let sending = panel.pixels_start(&row_b[..width * 2]);
                                        if y + 2 < HEIGHT {
                                            slide_row!(y + 2, &mut row_a[..width * 2]);
                                        }
                                        sending.await;
                                    }
                                }
                                panel.end_pixels().await;
                                shown += 1;
                                Timer::at(begun + SLIDE_TIME * step / SLIDE_FRAMES).await;
                            }
                        }
                        info!(
                            "ui-lab: a sheet slid out at once: {} pictures in {} ms; the screen draws the home screen now",
                            shown,
                            begun.elapsed().as_millis()
                        );
                    }
                    // Another screen from here on: what was still to be copied
                    // of the last one (a pressed button, mostly) is dropped.
                    kept_behind = None;
                }
                // What the frame buffer will show of the open sheet after this
                // pass: its first page, unpulled? And for which settings?
                if open {
                    sheet_clean = ui.sheet_plain() && !ui.sheet_pulled();
                    sheet_settings = Some(ui.settings());
                }
                slow_open
            };
            // sheet-slide: no finger is down as the screen draws this pass, so
            // nothing in it shows as pressed.
            #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
            let steady = finger.at.is_none();
            #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon", feature = "bench"))]
            let steady = steady && script_finger.is_none();
            lap.next(&mut costs, part::TIMERS);
            ui.advance();
            // (`bench`: the pass after the scripted finger left a card is the
            // one in which the sheet opens.)
            #[cfg(feature = "bench")]
            lap.next(&mut costs, if core::mem::take(&mut script_opening) { part::OPEN } else { part::RENDER });
            #[cfg(not(feature = "bench"))]
            lap.next(&mut costs, part::RENDER);
            let from_slint = ui.render(frame);
            // The LED strip of the home screen: drawn apart from the screen
            // (it moves all the time), laid over its box as the rows go out.
            #[cfg(feature = "display-ui-lab-ribbon")]
            let from_strip = ui.update_strip().then_some(agar_mini_ui_lab::STRIP);
            #[cfg(not(feature = "display-ui-lab-ribbon"))]
            let from_strip = None;
            // The same for the preview strip of the LED sheet, while that
            // sheet is open on its first page.
            #[cfg(feature = "display-ui-lab-ribbon")]
            let from_sheet_strip = ui.update_sheet_strip().then_some(agar_mini_ui_lab::SHEET_STRIP);
            #[cfg(not(feature = "display-ui-lab-ribbon"))]
            let from_sheet_strip = None;
            lap.next(&mut costs, part::LOOK);

            #[cfg(feature = "display-ui-lab-ribbon")]
            let (from_ribbon, moving) = {
                // While the layer's number moves, and in the pass in which it
                // arrives, the ribbon rests: its frames are left out and it
                // stands still (`Ui::rest_ribbon`), then goes on from where it
                // stood. Measured 2026-12-08 (N-105, N-106): with a ribbon
                // frame in every pass a frame of the number took 93-114 ms
                // (the screen 45, the ribbon 18, its rows most of 33): three
                // steps for the 245 ms of the movement. Without, 47-66 ms: 4
                // or 5 steps, and the ribbon stands for 0.25-0.3 s. In between
                // (the ribbon at half its pace) was tried too. The user, who
                // compared the three on one build: "かなり悩ましいですが、止める版で
                // 行きましょう".
                let layer_moving = ui.layer_moving();
                let rest = layer_moving || core::mem::replace(&mut layer_was_moving, layer_moving);
                ui.rest_ribbon(rest);
                let look = ui.ribbon_look(started.as_millis(), RIBBON_STRANDS);
                lap.next(&mut costs, part::UPDATE);
                // While it only moves, the ribbon keeps its own pace; a sheet
                // in front of it, the dimming behind one, another effect or
                // brightness show at once. (Until 2026-12-07 every pass in
                // which the screen redrew anything had a ribbon frame too: a
                // card that only showed itself pressed then took 81-112 ms
                // instead of the 40 or so of its own.)
                //
                // The pass after a finger has come down or gone up shows what
                // that did and nothing else: the ribbon's frame (17 ms, and 35
                // for its rows) waits for the next pass. Measured 2026-12-07:
                // the ribbon is due in nearly every pass, so without this the
                // pressed card always came with one.
                let hold = core::mem::take(&mut finger.fresh) || rest;
                let due = !look.moving
                    || ribbon.must_follow(&look)
                    || (!hold && started - ribbon_drawn >= RIBBON_FRAME);
                if due {
                    ribbon_drawn = started;
                    (ribbon.update(&look), look.moving)
                } else {
                    (None, look.moving)
                }
            };
            #[cfg(not(feature = "display-ui-lab-ribbon"))]
            let (from_ribbon, moving) = (None, false);
            ribbon_moving = moving;
            // The pass is a third done (or far more, if the screen drew a
            // sheet): a finger that has come down meanwhile is taken now.
            serve_touch(&mut touch, &mut ui, &mut finger, false, started).await;
            // sheet-slide, an opening for which no picture was at hand (the first
            // since start-up, or the settings have changed since the sheet was
            // last closed):
            // the screen has just drawn the open sheet into the frame buffer and
            // none of it is on the panel yet. It goes there lower at first: the
            // rows of the sheet's box, from the sheet's place on, are sent to
            // where its top edge is for now, seven times; the eighth picture is
            // the frame itself, sent below as every frame is. Above the edge
            // nothing is sent: the home screen stays as it is on the panel.
            #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
            if slow_open {
                let begun = Instant::now();
                let mut shown = 0u32;
                for step in 1..SLIDE_FRAMES {
                    if ui.panel() == 0 {
                        break; // closed again by a touch during the slide
                    }
                    // Fast at first, slower as it arrives; an even row (the
                    // panel's windows start on one).
                    let left = (SLIDE_FRAMES - step) as usize;
                    let top = (SHEET_TOP + (HEIGHT - SHEET_TOP) * left * left / (SLIDE_FRAMES * SLIDE_FRAMES) as usize + 1) & !1;
                    let (x0, width) = (8usize, 464usize);
                    panel
                        .set_window(x0 as u16, top as u16, (x0 + width - 1) as u16, (HEIGHT - 1) as u16)
                        .await;
                    panel.begin_pixels().await;
                    macro_rules! slide_row {
                        ($y:expr, $out:expr) => {{
                            let from = (SHEET_TOP + $y - top) * WIDTH + x0;
                            for (px, bytes) in frame[from..from + width].iter().zip($out.chunks_exact_mut(2)) {
                                bytes.copy_from_slice(&px.0.to_be_bytes());
                            }
                            ui.sheet_strip_over_row(SHEET_TOP + $y - top, x0, $out);
                        }};
                    }
                    slide_row!(top, &mut row_a[..width * 2]);
                    for y in (top..HEIGHT).step_by(2) {
                        {
                            let sending = panel.pixels_start(&row_a[..width * 2]);
                            slide_row!(y + 1, &mut row_b[..width * 2]);
                            sending.await;
                        }
                        {
                            let sending = panel.pixels_start(&row_b[..width * 2]);
                            if y + 2 < HEIGHT {
                                slide_row!(y + 2, &mut row_a[..width * 2]);
                            }
                            sending.await;
                        }
                    }
                    panel.end_pixels().await;
                    shown += 1;
                    Timer::at(begun + SLIDE_TIME * step / SLIDE_FRAMES).await;
                    serve_touch(&mut touch, &mut ui, &mut finger, false, started).await;
                }
                info!(
                    "ui-lab: a sheet slid in with what is on it: {} pictures in {} ms, {} ms after the pass began; then the frame itself",
                    shown,
                    begun.elapsed().as_millis(),
                    (begun - started).as_millis()
                );
            }
            let mut sent = false;
            let (mut pixels, mut rows) = (0u32, 0u32);

            for dirty in windows([from_slint, from_ribbon, from_strip, from_sheet_strip]).into_iter().flatten() {
                lap.next(&mut costs, part::WINDOW);
                // The CO5300 takes windows with an even start and an odd end.
                let x0 = dirty.x as usize & !1;
                let x1 = ((dirty.x + dirty.width - 1) as usize | 1).min(WIDTH - 1);
                let y0 = dirty.y as usize & !1;
                let y1 = ((dirty.y + dirty.height - 1) as usize | 1).min(HEIGHT - 1);
                let width = x1 - x0 + 1;
                panel
                    .set_window(x0 as u16, y0 as u16, x1 as u16, y1 as u16)
                    .await;
                panel.begin_pixels().await;
                // Row `$y` of the frame buffer, as the panel wants it, into `$out`.
                macro_rules! make_row {
                    ($y:expr, $out:expr) => {{
                        // Straight from the frame buffer (PSRAM), read once.
                        lap.next(&mut costs, part::MIX);
                        let pixels = &frame[$y * WIDTH + x0..=$y * WIDTH + x1];
                        #[cfg(feature = "display-ui-lab-ribbon")]
                        {
                            ribbon.compose_row($y, x0, pixels, $out);
                            ui.strip_over_row($y, x0, $out);
                            ui.sheet_strip_over_row($y, x0, $out);
                        }
                        #[cfg(not(feature = "display-ui-lab-ribbon"))]
                        for (px, bytes) in pixels.iter().zip($out.chunks_exact_mut(2)) {
                            bytes.copy_from_slice(&px.0.to_be_bytes());
                        }
                        lap.next(&mut costs, part::SEND);
                    }};
                }
                // Each row is made while the one before it is still going
                // out: `row_a` holds the even rows of the window, `row_b` the
                // odd ones (the window starts on an even row and ends on an
                // odd one).
                make_row!(y0, &mut row_a[..width * 2]);
                for y in (y0..=y1).step_by(2) {
                    {
                        let sending = panel.pixels_start(&row_a[..width * 2]);
                        make_row!(y + 1, &mut row_b[..width * 2]);
                        sending.await;
                    }
                    {
                        let sending = panel.pixels_start(&row_b[..width * 2]);
                        if y + 2 <= y1 {
                            make_row!(y + 2, &mut row_a[..width * 2]);
                        }
                        sending.await;
                    }
                    // Every 16 rows (about 2 ms): is there a finger?
                    if (y - y0) % 16 == 14 {
                        serve_touch(&mut touch, &mut ui, &mut finger, false, started).await;
                    }
                }
                lap.next(&mut costs, part::WINDOW);
                panel.end_pixels().await;
                debug!(
                    "ui-lab: {}x{} sent, in all {} ms, heap used {}",
                    width,
                    y1 - y0 + 1,
                    started.elapsed().as_millis(),
                    HEAP.used()
                );
                pixels += (width * (y1 - y0 + 1)) as u32;
                rows += (y1 - y0 + 1) as u32;
                sent = true;
            }
            // sheet-slide: the picture of what is on the screen (the home screen,
            // or the open sheet) follows it: what the screen redrew of the box
            // in this pass is copied, together with what was left over from
            // passes that could not be used. A pass can be used if no finger
            // was down when the screen drew (nothing pressed in it) and, for a
            // sheet, if it shows its first page and nobody pulls it; what a
            // finger changed while it was down is copied in the first pass after
            // it has gone. After the rows have gone out, so that nobody waits
            // for it (the whole box takes about 65 ms, once after a sheet has
            // opened or closed).
            //
            // The home screen waits for a pass in which the screen redrew
            // nothing: copied after every redraw, the four frames of a layer
            // change came 13 to 60 ms further apart (measured 2026-12-07: the
            // longest 279-305 ms from start to end instead of some 180). An
            // open sheet is copied at once: what is redrawn on one is small.
            // (The LED sheet's preview strip is in none of these pictures, as
            // it is not in the frame buffer: the slides lay it over the rows.)
            #[cfg(all(feature = "sheet-slide", feature = "display-ui-lab-ribbon"))]
            if let Some(kept) = kept.as_deref_mut() {
                let (x0, width, rows) = SLIDE_BOX;
                let redrawn = from_slint.and_then(|d| {
                    let (left, top) = ((d.x as usize).max(x0), (d.y as usize).max(SHEET_TOP));
                    let right = ((d.x + d.width) as usize).min(x0 + width);
                    let bottom = ((d.y + d.height) as usize).min(HEIGHT);
                    (left < right && top < bottom).then_some((left, top, right, bottom))
                });
                let due = match (kept_behind, redrawn) {
                    (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
                    (a, b) => a.or(b),
                };
                if steady && if sheet_open { sheet_clean } else { from_slint.is_none() } {
                    let slot = if sheet_open { sheet_slot } else { 0 };
                    if let Some((left, top, right, bottom)) = due {
                        for y in top..bottom {
                            let to = slot * width * rows + (y - SHEET_TOP) * width + (left - x0);
                            kept[to..to + (right - left)].copy_from_slice(&frame[y * WIDTH + left..y * WIDTH + right]);
                        }
                        if !sheet_open && (left, top, right, bottom) == (x0, SHEET_TOP, x0 + width, HEIGHT) {
                            home_kept = true;
                        }
                    }
                    kept_behind = None;
                    if sheet_open {
                        remembered[slot] = sheet_settings;
                    }
                } else {
                    kept_behind = due;
                }
            }
            lap.next(&mut costs, part::OTHER);
            if sent {
                let all = started.elapsed();
                let stats = &mut stats[mode];
                stats.pixels += pixels;
                stats.rows += rows;
                stats.frames += 1;
                for (sum, cost) in stats.costs.iter_mut().zip(costs.iter()) {
                    sum.us += cost.us;
                    sum.accesses += cost.accesses;
                    sum.misses += cost.misses;
                }
                stats.all_us += all.as_micros() as u32;
                stats.worst_ms = stats.worst_ms.max(all.as_millis() as u32);
                stats.ribbon_frames += from_ribbon.is_some() as u32;
                if let Some(redrawn) = from_slint {
                    // Each of them by itself: which step of the script, the
                    // box, and where its time went.
                    #[cfg(feature = "bench")]
                    info!(
                        "ui-lab: step {}: screen {}x{}+{}+{}, {} ms: render {}, ribbon {}, rows {}",
                        script_step % 4,
                        redrawn.width,
                        redrawn.height,
                        redrawn.x,
                        redrawn.y,
                        all.as_millis(),
                        (costs[part::RENDER].us + costs[part::OPEN].us) / 1000,
                        costs[part::UPDATE].us / 1000,
                        (costs[part::MIX].us + costs[part::SEND].us + costs[part::WINDOW].us) / 1000
                    );
                    stats.slint_frames += 1;
                    stats.slint_frames_us += all.as_micros() as u32;
                    stats.slint_frame_worst_ms = stats.slint_frame_worst_ms.max(all.as_millis() as u32);
                    stats.screen_box = Some(redrawn);
                }
                stats.slint_box = from_slint.or(from_strip).or(from_sheet_strip).or(stats.slint_box);
                stats.ribbon_box = from_ribbon.or(stats.ribbon_box);
                #[cfg(all(feature = "bench", feature = "display-ui-lab-ribbon"))]
                if from_ribbon.is_some() {
                    let last = ribbon.profile();
                    stats.ribbon.clear += last.clear;
                    stats.ribbon.strands += last.strands;
                    stats.ribbon.rest += last.rest;
                    stats.ribbon.lines += last.lines;
                    stats.ribbon.plots += last.plots;
                }
            }
        }
        #[cfg(feature = "bench")]
        if mode != 0 {
            crate::bench::release_core0();
        }
        // How fast the screen really is, at the level that every kind of log
        // shows: frames sent to the panel in the last period, and where the
        // time of an average frame went.
        if stats[0].since.elapsed() >= STATS_PERIOD {
            let sent = stats.iter().map(|stats| stats.frames).sum();
            let ribbon_sent = stats.iter().map(|stats| stats.ribbon_frames).sum();
            for (mode, stats) in stats.iter().enumerate() {
                stats.log(mode, sent, ribbon_sent);
            }
            stats = [Stats::new(), Stats::new(), Stats::new()];
        }
        lap.next(&mut costs, part::IDLE);

        let mut sleep = match ui.idle_time() {
            Some(d) if d.is_zero() => ANIMATION_TICK,
            Some(d) => Duration::from_millis(d.as_millis() as u64).min(IDLE_MAX),
            None => IDLE_MAX,
        };
        if ribbon_moving || ui.light_changing() {
            sleep = sleep.min(ANIMATION_TICK);
        }
        // The typing speed on its way down is shown in steps (wpm.rs).
        if crate::wpm::falling() {
            sleep = sleep.min(Duration::from_millis(crate::wpm::STEP_MS as u64));
        }
        if ui.asleep() {
            // Only the idle time, touch and the keyboard matter now.
            sleep = IDLE_MAX;
        }
        // (`bench`: the scripted finger comes up in the next pass, not a second later.)
        #[cfg(feature = "bench")]
        if script_finger.is_some() {
            sleep = sleep.min(TOUCH_POLL);
        }
        if finger.at.is_some() {
            sleep = sleep.min(TOUCH_POLL);
        }
        // A frame that took longer than its slot must not starve the touch
        // panel: the next wait is never skipped, only shortened.
        let sleep = sleep
            .checked_sub(started.elapsed())
            .unwrap_or(Duration::from_millis(1))
            .max(Duration::from_millis(1));
        // The ribbon's next frame is near: wait for it (see `RIBBON_WAIT`).
        // Touch and new state still end the wait at once.
        #[cfg(feature = "display-ui-lab-ribbon")]
        let sleep = match (ribbon_drawn + RIBBON_FRAME).checked_duration_since(Instant::now()) {
            Some(until_due) if ribbon_moving && !ui.asleep() && until_due <= RIBBON_WAIT => {
                until_due.max(Duration::from_millis(1))
            }
            _ => sleep,
        };

        // What INT has said since the last look within the pass. Asked
        // before the wait below: the wait itself forgets INT's edges.
        if !serve_touch(&mut touch, &mut ui, &mut finger, false, started).await {
            let touched = matches!(
                select3(
                    Timer::after(sleep),
                    screen_state::CHANGED.wait(),
                    touch.wait_for_touch()
                )
                .await,
                Either3::Third(())
            );
            if touched || finger.at.is_some() {
                serve_touch(&mut touch, &mut ui, &mut finger, true, started).await;
                // If INT stays low without a report, do not spin on the bus.
                Timer::after_millis(5).await;
            }
        }
    }
}
