//! Feature `bench`: for builds that are written, measured through the log and
//! replaced, without anyone at the board.
//!
//! - [`cpu_check`] times a busy loop of a known number of CPU cycles on the
//!   core that calls it. Added because two trivial polling loops on core 1
//!   took about a hundred cycles a turn on 2026-12-06, unexplained.
//! - The sampler interrupts core 1 every 10 ms and keeps where it was and
//!   which part of a frame it was in ([`set_phase`]); [`run`] logs that as a
//!   table at the end. Look the addresses up in the ELF of the same build
//!   (`tools/bench_pcs.py`).
//! - [`run`] logs how the flash and the PSRAM are read (QMI registers) and
//!   goes back to the boot loader after [`RUN_SECONDS`].

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use embassy_time::{Instant, Timer};

// ---- Where is core 1? ------------------------------------------------------
// TIMER0 alarm 3 (embassy-rp's time driver uses alarm 0 only) interrupts the
// core that called `start_sampler` every 10 ms. The handler keeps the pc of
// the interrupted code and the phase it was in, once the screen's loop has
// named a phase.
const SAMPLES_MAX: usize = 4096;
static mut SAMPLE_PCS: [u32; SAMPLES_MAX] = [0; SAMPLES_MAX];
static mut SAMPLE_PHASES: [u8; SAMPLES_MAX] = [0; SAMPLES_MAX];
static SAMPLES: AtomicU32 = AtomicU32::new(0);
static SAMPLING: AtomicBool = AtomicBool::new(true);
/// What core 1 is doing (0 = the screen's loop has not begun). The numbers
/// are the screen's own: see `display/ui_lab.rs`.
static PHASE: AtomicU8 = AtomicU8::new(0);

#[inline(always)]
pub fn set_phase(phase: u8) {
    PHASE.store(phase, Ordering::Relaxed);
}

const TIMER0: usize = 0x400b_0000;
const ALARM3: *mut u32 = (TIMER0 + 0x1c) as *mut u32;
const TIMERAWL: *const u32 = (TIMER0 + 0x28) as *const u32;
const INTR: *mut u32 = (TIMER0 + 0x3c) as *mut u32;
const INTE_SET: *mut u32 = (TIMER0 + 0x40 + 0x2000) as *mut u32;
const NVIC_ISER0: *mut u32 = 0xE000_E100 as *mut u32;
const SAMPLE_EVERY_US: u32 = 10_000;

// The exception frame is at sp on entry: r0-r3, r12, lr, pc, xpsr.
core::arch::global_asm!(
    ".section .text.TIMER0_IRQ_3, \"ax\"",
    ".global TIMER0_IRQ_3",
    ".type TIMER0_IRQ_3,%function",
    ".thumb_func",
    "TIMER0_IRQ_3:",
    "mov r0, sp",
    "b {sample}",
    sample = sym sample,
);

extern "C" fn sample(frame: *const u32) {
    // SAFETY: the frame the CPU has just pushed; plain timer registers; the
    // sample arrays are written here only, and read once `SAMPLING` is off.
    unsafe {
        let phase = PHASE.load(Ordering::Relaxed);
        let n = SAMPLES.load(Ordering::Relaxed) as usize;
        if phase != 0 && n < SAMPLES_MAX && SAMPLING.load(Ordering::Relaxed) {
            (*core::ptr::addr_of_mut!(SAMPLE_PCS))[n] = *frame.add(6);
            (*core::ptr::addr_of_mut!(SAMPLE_PHASES))[n] = phase;
            SAMPLES.store(n as u32 + 1, Ordering::Relaxed);
        }
        write_volatile(INTR, 1 << 3);
        write_volatile(ALARM3, read_volatile(TIMERAWL).wrapping_add(SAMPLE_EVERY_US));
    }
}

/// Call on the core to be watched.
pub fn start_sampler() {
    // SAFETY: alarm 3 and its interrupt are used by nothing else.
    unsafe {
        write_volatile(INTE_SET, 1 << 3);
        write_volatile(NVIC_ISER0, 1 << 3); // TIMER0_IRQ_3 is interrupt 3
        write_volatile(ALARM3, read_volatile(TIMERAWL).wrapping_add(SAMPLE_EVERY_US));
    }
}

// ---- And core 0? -------------------------------------------------------------
// The same with alarm 2, for the core that runs the keyboard: every 19 ms
// (not a multiple of anything the keyboard does), while the screen's loop runs.
const CORE0_SAMPLES_MAX: usize = 2048;
static mut CORE0_PCS: [u32; CORE0_SAMPLES_MAX] = [0; CORE0_SAMPLES_MAX];
static CORE0_SAMPLES: AtomicU32 = AtomicU32::new(0);
const ALARM2: *mut u32 = (TIMER0 + 0x18) as *mut u32;
const CORE0_SAMPLE_EVERY_US: u32 = 19_000;

core::arch::global_asm!(
    ".section .text.TIMER0_IRQ_2, \"ax\"",
    ".global TIMER0_IRQ_2",
    ".type TIMER0_IRQ_2,%function",
    ".thumb_func",
    "TIMER0_IRQ_2:",
    "mov r0, sp",
    "b {sample}",
    sample = sym sample_core0,
);

extern "C" fn sample_core0(frame: *const u32) {
    // SAFETY: as `sample`.
    unsafe {
        let n = CORE0_SAMPLES.load(Ordering::Relaxed) as usize;
        if PHASE.load(Ordering::Relaxed) != 0 && n < CORE0_SAMPLES_MAX && SAMPLING.load(Ordering::Relaxed) {
            (*core::ptr::addr_of_mut!(CORE0_PCS))[n] = *frame.add(6);
            CORE0_SAMPLES.store(n as u32 + 1, Ordering::Relaxed);
        }
        write_volatile(INTR, 1 << 2);
        write_volatile(ALARM2, read_volatile(TIMERAWL).wrapping_add(CORE0_SAMPLE_EVERY_US));
    }
}

fn start_core0_sampler() {
    // SAFETY: alarm 2 and its interrupt are used by nothing else.
    unsafe {
        write_volatile(INTE_SET, 1 << 2);
        write_volatile(NVIC_ISER0, 1 << 2); // TIMER0_IRQ_2 is interrupt 2
        write_volatile(ALARM2, read_volatile(TIMERAWL).wrapping_add(CORE0_SAMPLE_EVERY_US));
    }
}

// ---- What does core 0 cost core 1? -------------------------------------------
// Both cores fetch their code through one port (the cache in front of the
// flash), and a miss of one makes the other wait. To see how much of a
// frame's time that is, the screen's loop can have core 0 parked for a frame:
// in a loop in RAM, interrupts off, touching nothing behind the cache.
static PARK: AtomicU8 = AtomicU8::new(0);
const PARK_ASKED: u8 = 1;
const PARKED: u8 = 2;
/// The run is ending: core 0 is not parked any more.
const PARK_OVER: u8 = 3;

/// Core 1: park core 0. `false` if it did not get there within 20 ms.
pub fn park_core0() -> bool {
    if PARK.compare_exchange(0, PARK_ASKED, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return false;
    }
    let asked = Instant::now();
    while PARK.load(Ordering::Acquire) != PARKED {
        if asked.elapsed().as_millis() > 20 {
            // Take the request back; if core 0 took it just now, it is parked after all.
            return PARK.compare_exchange(PARK_ASKED, 0, Ordering::AcqRel, Ordering::Acquire).is_err();
        }
    }
    true
}

/// Core 1: let core 0 go on.
pub fn release_core0() {
    let _ = PARK.compare_exchange(PARKED, 0, Ordering::AcqRel, Ordering::Acquire);
}

/// Core 0 waits here until released, at most about 0.4 s (a frame is 0.15 s).
#[unsafe(link_section = ".data.bench_park")]
#[inline(never)]
fn parked() {
    let mut turns = 0u32;
    while PARK.load(Ordering::Acquire) == PARKED && turns < 8_000_000 {
        turns += 1;
    }
    let _ = PARK.compare_exchange(PARKED, 0, Ordering::AcqRel, Ordering::Acquire);
}

#[embassy_executor::task]
pub async fn park_task() {
    loop {
        Timer::after_millis(4).await;
        if PARK.compare_exchange(PARK_ASKED, PARKED, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            // Interrupts off on this core only: the lock that both cores'
            // critical sections share stays free for core 1.
            cortex_m::interrupt::free(|_| parked());
        }
    }
}

// ---- The cache in front of the flash and the PSRAM ---------------------------
// XIP_CTRL counts every access through the cache and every hit (both cores,
// flash and PSRAM together); writing any value clears a counter.
const XIP_CTRL: usize = 0x400c_8000;
const CTR_HIT: *mut u32 = (XIP_CTRL + 0x0c) as *mut u32;
const CTR_ACC: *mut u32 = (XIP_CTRL + 0x10) as *mut u32;

/// (accesses, hits) since the counters were last cleared; they stop at 2^32 - 1.
#[inline(always)]
pub fn xip_counts() -> (u32, u32) {
    // SAFETY: read-only use of two counters.
    unsafe { (read_volatile(CTR_ACC), read_volatile(CTR_HIT)) }
}

pub fn xip_counts_clear() {
    // SAFETY: the counters are used for these measurements only.
    unsafe {
        write_volatile(CTR_ACC, 0);
        write_volatile(CTR_HIT, 0);
    }
}

/// How the two memories behind the cache are read: the QMI's registers.
fn log_qmi() {
    const QMI: usize = 0x400d_0000;
    let reg = |offset: usize| unsafe { read_volatile((QMI + offset) as *const u32) };
    info!(
        "bench: QMI flash (M0): TIMING {:#010x} RFMT {:#010x} RCMD {:#010x}; PSRAM (M1): TIMING {:#010x} RFMT {:#010x} RCMD {:#010x} WFMT {:#010x} WCMD {:#010x}; DIRECT_CSR {:#010x}; XIP_CTRL {:#010x}",
        reg(0x0c),
        reg(0x10),
        reg(0x14),
        reg(0x20),
        reg(0x24),
        reg(0x28),
        reg(0x2c),
        reg(0x30),
        reg(0x00),
        unsafe { read_volatile(XIP_CTRL as *const u32) }
    );
}

/// How long a measurement build runs before it returns to the boot loader.
pub const RUN_SECONDS: u64 = 60;
/// The samples are logged this long before the end.
const DUMP_SECONDS: u64 = 8;

/// The same loop as [`cpu_check`] times from flash, but placed in RAM
/// (`.data` is copied there at start-up; `asm::delay` is inlined into it).
#[unsafe(link_section = ".data.bench_ram_loop")]
#[inline(never)]
fn ram_loop(cycles: u32) {
    cortex_m::asm::delay(cycles);
}

#[inline(never)]
fn flash_loop(cycles: u32) {
    cortex_m::asm::delay(cycles);
}

/// `cortex_m::asm::delay(n)` loops n / 2 times over a subtract and a branch.
/// Run from flash and from RAM: on 2026-12-06 the RAM loop took 300 ms on
/// both cores (6 clock cycles a turn at 150 MHz) and the flash loop 362 ms
/// on core 0 and 502 ms on core 1.
pub fn cpu_check(core: u8) {
    let started = Instant::now();
    flash_loop(15_000_000);
    let from_flash = started.elapsed().as_millis();
    let started = Instant::now();
    ram_loop(15_000_000);
    let from_ram = started.elapsed().as_millis();
    info!(
        "bench: core {}: asm::delay(15_000_000) took {} ms from flash, {} ms from RAM",
        core, from_flash, from_ram
    );
}

/// Sum `words` 32-bit words from `from`: the loop is in RAM, so that nothing
/// but the data comes through the cache.
#[unsafe(link_section = ".data.bench_ram_sum")]
#[inline(never)]
fn ram_sum(from: *const u32, words: usize) -> u32 {
    let mut sum = 0u32;
    for i in 0..words {
        // SAFETY: the caller's.
        sum = sum.wrapping_add(unsafe { read_volatile(from.add(i)) });
    }
    sum
}

#[inline(never)]
fn flash_sum(from: *const u32, words: usize) -> u32 {
    let mut sum = 0u32;
    for i in 0..words {
        // SAFETY: the caller's.
        sum = sum.wrapping_add(unsafe { read_volatile(from.add(i)) });
    }
    sum
}

/// What moving data costs, on the core that calls it: `psram` and `ram` are
/// two areas of at least `LEN` bytes that nothing else uses right now.
/// Logged with the cache's counters: accesses and misses (both cores).
pub fn memory_check(psram: *mut u8, ram: *mut u8) {
    const LEN: usize = 64 * 1024;
    let timed = |label: &str, f: &mut dyn FnMut()| {
        xip_counts_clear();
        let started = Instant::now();
        f();
        let us = started.elapsed().as_micros();
        let (acc, hit) = xip_counts();
        info!(
            "bench: {} of 64 KiB: {} us; cache accesses {}, misses {}",
            label,
            us,
            acc,
            acc.wrapping_sub(hit)
        );
    };
    // SAFETY (all): the caller's two areas.
    unsafe {
        timed("copy RAM -> PSRAM", &mut || core::ptr::copy_nonoverlapping(ram, psram, LEN));
        timed("copy PSRAM -> RAM", &mut || core::ptr::copy_nonoverlapping(psram, ram, LEN));
        timed("copy PSRAM -> RAM again", &mut || core::ptr::copy_nonoverlapping(psram, ram, LEN));
        timed("copy RAM -> RAM", &mut || core::ptr::copy_nonoverlapping(ram, ram.add(LEN), LEN));
        timed("word sum of PSRAM, loop in RAM", &mut || {
            core::hint::black_box(ram_sum(psram as *const u32, LEN / 4));
        });
        timed("word sum of PSRAM, loop in flash", &mut || {
            core::hint::black_box(flash_sum(psram as *const u32, LEN / 4));
        });
        timed("word sum of RAM, loop in RAM", &mut || {
            core::hint::black_box(ram_sum(ram as *const u32, LEN / 4));
        });
        timed("word sum of RAM, loop in flash", &mut || {
            core::hint::black_box(flash_sum(ram as *const u32, LEN / 4));
        });
    }
}

/// Log the samples as "phase.pc.count", most frequent first within a phase.
async fn dump_samples() {
    SAMPLING.store(false, Ordering::Relaxed);
    Timer::after_millis(30).await;
    let n = SAMPLES.load(Ordering::Relaxed) as usize;
    // SAFETY: the handler no longer writes (see `sample`).
    let (pcs, phases) = unsafe { (&mut *core::ptr::addr_of_mut!(SAMPLE_PCS), &*core::ptr::addr_of!(SAMPLE_PHASES)) };
    // One sortable word per sample: the phase (4 bits), the pc's top digit
    // (0 ROM, 1 flash, 2 RAM; 2 bits) and its low 26 bits.
    for i in 0..n {
        pcs[i] = (phases[i] as u32 & 0xf) << 28 | (pcs[i] >> 28 & 3) << 26 | (pcs[i] & 0x03ff_ffff);
    }
    pcs[..n].sort_unstable();
    info!("bench: {} samples of core 1, 10 ms apart, as phase.pc.count", n);
    let mut line: heapless_line::Line = heapless_line::Line::new();
    let mut lines = 0u32;
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j < n && pcs[j] == pcs[i] {
            j += 1;
        }
        let word = pcs[i];
        let pc = (word >> 26 & 3) << 28 | (word & 0x03ff_ffff);
        line.push(word >> 28, pc, (j - i) as u32);
        if line.full() {
            info!("bench: pcs{}", line.as_str());
            line = heapless_line::Line::new();
            lines += 1;
            // The USB logger keeps 1024 bytes; give it time to send them.
            if lines % 2 == 0 {
                Timer::after_millis(12).await;
            }
        }
        i = j;
    }
    if !line.as_str().is_empty() {
        info!("bench: pcs{}", line.as_str());
    }
    info!("bench: end of samples");

    // Core 0, as phase f.
    let n = CORE0_SAMPLES.load(Ordering::Relaxed) as usize;
    // SAFETY: the handler no longer writes.
    let pcs = unsafe { &mut *core::ptr::addr_of_mut!(CORE0_PCS) };
    pcs[..n].sort_unstable();
    info!("bench: {} samples of core 0, 19 ms apart, as f.pc.count", n);
    let mut line: heapless_line::Line = heapless_line::Line::new();
    let mut lines = 0u32;
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j < n && pcs[j] == pcs[i] {
            j += 1;
        }
        line.push(0xf, pcs[i], (j - i) as u32);
        if line.full() {
            info!("bench: pcs{}", line.as_str());
            line = heapless_line::Line::new();
            lines += 1;
            if lines % 2 == 0 {
                Timer::after_millis(12).await;
            }
        }
        i = j;
    }
    if !line.as_str().is_empty() {
        info!("bench: pcs{}", line.as_str());
    }
    info!("bench: end of core 0's samples");
}

/// A line of text built without an allocator.
mod heapless_line {
    use core::fmt::Write;

    pub struct Line {
        text: [u8; 160],
        len: usize,
        entries: u8,
    }

    impl Line {
        pub fn new() -> Self {
            Self { text: [0; 160], len: 0, entries: 0 }
        }

        pub fn push(&mut self, phase: u32, pc: u32, count: u32) {
            let _ = write!(self, " {:x}.{:08x}.{}", phase, pc, count);
            self.entries += 1;
        }

        pub fn full(&self) -> bool {
            self.entries >= 8
        }

        pub fn as_str(&self) -> &str {
            core::str::from_utf8(&self.text[..self.len]).unwrap_or("")
        }
    }

    impl Write for Line {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let bytes = s.as_bytes();
            let room = self.text.len() - self.len;
            let n = bytes.len().min(room);
            self.text[self.len..self.len + n].copy_from_slice(&bytes[..n]);
            self.len += n;
            Ok(())
        }
    }
}

#[embassy_executor::task]
pub async fn run() {
    // Late enough for the USB log to exist.
    Timer::after_secs(6).await;
    cpu_check(0);
    log_qmi();
    start_core0_sampler();
    let mut left = RUN_SECONDS - 6;
    #[cfg(feature = "display-ui-lab")]
    let mut told = 0xff;
    while left > DUMP_SECONDS {
        let step = (left - DUMP_SECONDS).min(2);
        Timer::after_secs(step).await;
        left -= step;
        // How far the ui-lab screen came in building itself on core 1.
        #[cfg(feature = "display-ui-lab")]
        {
            let at = agar_mini_ui_lab::PROGRESS.load(core::sync::atomic::Ordering::Relaxed);
            if at != told {
                told = at;
                info!("bench: ui-lab `Ui::new` is at step {} (0 not begun, 1 window, 2 platform, 3 size, 4 LabWindow built, 5 shown)", at);
            }
        }
    }
    // From here on core 0 is left alone.
    PARK.store(PARK_OVER, Ordering::Release);
    let started = Instant::now();
    dump_samples().await;
    let spent = started.elapsed().as_millis();
    Timer::after_millis((DUMP_SECONDS * 1000).saturating_sub(spent)).await;
    info!("bench: {} s done, going to the boot loader (the RP2350 drive appears)", RUN_SECONDS);
    Timer::after_millis(500).await;
    embassy_rp::rom_data::reset_to_usb_boot(0, 0);
}
