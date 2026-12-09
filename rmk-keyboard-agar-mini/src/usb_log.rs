//! Feature `usb-log`: the two things the USB serial log cannot do by itself.
//!
//! On hardware since 2026-12 (handoff blockers N-115: a deliberate panic on
//! core 0, feature `stop-test`, was reported after the restart).
//!
//! 1. Lines logged before RMK's USB logger exists are lost (it is created
//!    when RMK's USB task first runs). [`boot_report`] says the start-up facts
//!    again once the logger is there. The logger keeps up to 1024 bytes until
//!    a program on the PC opens the serial port, so the report is still there
//!    when the port is opened late -- unless that much other text came first.
//!
//! 2. A panic cannot be printed: USB is served by the code that has just
//!    stopped. The panic handler here writes the message into RAM that is not
//!    cleared at start-up and resets the chip; the next boot reports it.
//!    The RP2350 keeps that RAM across the boot ROM restart used below
//!    (shown 2026-12-09 for a panic on core 0; one on core 1 not tried).
//!    If it ever does not, the message is simply missing (checked by a marker).
//!
//! 3. The status LED D2 shows a stop without the PC: lit by the stop
//!    handler, then flashing for the whole next run ([`stop_alarm`]).
//!    A panic that repeats at every start is a reset loop: the board never
//!    appears on USB. Hold BOOT and tap RESET to write another firmware.
//!
//! Not covered: anything that stops the firmware before USB is enumerated.

use core::fmt::{self, Write};
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, read_volatile, write_volatile};

use embassy_time::Timer;

// `quiet-log`: a build that says it is quiet must be. The level comes from a
// feature of the `log` crate that counts in release builds only, so a debug
// build with `quiet-log` stops here instead of logging the keys after all.
#[cfg(feature = "quiet-log")]
const _: () = assert!(log::STATIC_MAX_LEVEL as usize <= log::LevelFilter::Warn as usize);

const MARKER: u32 = 0x5354_4f50; // "STOP"
const TEXT_LEN: usize = 240;

#[repr(C)]
struct Saved {
    marker: u32,
    len: u32,
    text: [u8; TEXT_LEN],
}

// `.uninit`: cortex-m-rt neither zeroes nor loads this section.
#[unsafe(link_section = ".uninit.AGAR_MINI_STOP")]
static mut SAVED: MaybeUninit<Saved> = MaybeUninit::uninit();

fn saved() -> *mut Saved {
    addr_of_mut!(SAVED).cast()
}

struct SavedWriter(usize);

impl Write for SavedWriter {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for &byte in s.as_bytes() {
            if self.0 < TEXT_LEN {
                // SAFETY: inside `SAVED.text`; interrupts are off, and the
                // other core is not expected to be in here at the same time.
                unsafe { write_volatile(addr_of_mut!((*saved()).text).cast::<u8>().add(self.0), byte) };
                self.0 += 1;
            }
        }
        Ok(())
    }
}

/// The MCU board's status LED D2 (`STATUS_LED`, pins.rs `status_led`). Kept
/// as a number here because the stop handler cannot take the pin object.
const STATUS_LED_GPIO: u32 = 31;

/// Watchdog scratch register 0 = "the previous run stopped". It is kept
/// across the boot ROM restart below (the boot ROM uses scratch 4..7 only)
/// and cleared by a power-on, so it says nothing after unplugging. A second
/// sign next to the RAM marker, whose survival is still unproven.
const STOP_FLAG: u32 = 0x5354_4f50; // "STOP"

// RP2350 registers, plain addresses as above (embassy-rp keeps its PAC
// private): SIO GPIO_OUT_SET (bank 0) and WATCHDOG SCRATCH0. From rp-pac
// (rp235x/sio.rs: GPIO_OUT 0x10 + set 0x08; rp235x/mod.rs WATCHDOG
// 0x400d_8000, watchdog.rs SCRATCH0 0x0c).
const SIO_GPIO_OUT_SET: *mut u32 = 0xD000_0018 as *mut u32;
const WATCHDOG_SCRATCH0: *mut u32 = 0x400D_800C as *mut u32;

fn save_and_reset(what: fmt::Arguments) -> ! {
    cortex_m::interrupt::disable();
    // The status LED on at once: if the restart below fails, the board stays
    // frozen with D2 lit. The pin was made an output at start-up (main.rs);
    // this only sets its level. GP31 is in bank 0 (GPIO 0..31).
    // SAFETY: plain register writes; this core does nothing else any more.
    unsafe {
        write_volatile(SIO_GPIO_OUT_SET, 1 << STATUS_LED_GPIO);
        write_volatile(WATCHDOG_SCRATCH0, STOP_FLAG);
    }
    let mut writer = SavedWriter(0);
    let _ = writer.write_fmt(what);
    // SAFETY: plain writes into the static above.
    unsafe {
        write_volatile(addr_of_mut!((*saved()).len), writer.0 as u32);
        write_volatile(addr_of_mut!((*saved()).marker), MARKER);
    }
    // On core 1 (the screen): core 0 serves USB and is very likely still
    // alive, so let it say what happened right now (`boot_report` watches
    // the marker). Free the lock of the cross-core critical section first
    // (SIO SPINLOCK31, embassy-rp's `critical-section` implementation):
    // if this core held it, core 0 would wait for it for ever, as it did on
    // 2026-12-06. Then give core 0 a few seconds before the restart.
    // SAFETY: plain register access; this core does nothing else any more.
    if unsafe { read_volatile(0xD000_0000 as *const u32) } == 1 {
        unsafe { write_volatile(0xD000_017C as *mut u32, 1) };
        cortex_m::asm::delay(90_000_000);
    }
    // Restart through the boot ROM (watchdog, 10 ms): flags 0x100 = do not
    // return, reboot type 0 = normal. `SCB::sys_reset()` alone was not enough:
    // on 2026-12-06 a panic on core 1 left the whole board frozen instead of
    // restarting it (and, having happened inside a critical section, it kept
    // core 0 out for good). Whether the stop message survives this kind of
    // restart is as unproven as it was for SYSRESETREQ; the marker tells.
    embassy_rp::rom_data::reboot(0x100, 10, 0, 0);
    cortex_m::peripheral::SCB::sys_reset()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    save_and_reset(format_args!("{}", info))
}

// A stack overflow ends here too (flip-link); the handler then has no stack
// of its own to work with and the chip locks up instead of resetting.
#[cortex_m_rt::exception]
unsafe fn HardFault(frame: &cortex_m_rt::ExceptionFrame) -> ! {
    save_and_reset(format_args!("HardFault, pc {:#010x}, lr {:#010x}", frame.pc(), frame.lr()))
}

/// Call once, first thing in `main`: whether the previous run ended in a
/// panic or a HardFault (watchdog scratch flag). Clears the flag, so the next
/// restart of any kind starts clean.
pub fn take_stop_flag() -> bool {
    // SAFETY: a plain register; nothing else uses scratch 0.
    unsafe {
        let stopped = read_volatile(WATCHDOG_SCRATCH0) == STOP_FLAG;
        write_volatile(WATCHDOG_SCRATCH0, 0);
        stopped
    }
}

/// The status LED after a stop: two short flashes every two seconds until
/// the next restart. Short flashes, so that the 2.2 kΩ LED does not glare.
#[embassy_executor::task]
pub async fn stop_alarm(mut led: embassy_rp::gpio::Output<'static>) {
    loop {
        for _ in 0..2 {
            led.set_high();
            Timer::after_millis(60).await;
            led.set_low();
            Timer::after_millis(140).await;
        }
        Timer::after_millis(1600).await;
    }
}

/// Feature `stop-test`: one deliberate panic 20 s after a clean start, to see
/// the status LED and the stop report work. After the restart the flag is
/// set, so it does not stop again: the keyboard then runs with the LED
/// flashing.
#[cfg(feature = "stop-test")]
#[embassy_executor::task]
pub async fn stop_test() {
    Timer::after_secs(20).await;
    panic!("stop-test: a deliberate stop 20 s after start");
}

/// What stopped the previous run, if the marker says there is something.
pub struct PreviousStop {
    text: [u8; TEXT_LEN],
    len: usize,
}

impl PreviousStop {
    fn as_str(&self) -> &str {
        let bytes = &self.text[..self.len];
        match core::str::from_utf8(bytes) {
            Ok(text) => text,
            // Cut in the middle of a character.
            Err(e) => core::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or(""),
        }
    }
}

/// Call once, first thing in `main`. Clears the marker.
pub fn take_previous_stop() -> Option<PreviousStop> {
    // SAFETY: volatile reads of memory that may hold anything after power-on;
    // every bit pattern is a valid u32 / u8.
    unsafe {
        if read_volatile(addr_of_mut!((*saved()).marker)) != MARKER {
            return None;
        }
        write_volatile(addr_of_mut!((*saved()).marker), 0);
        let len = (read_volatile(addr_of_mut!((*saved()).len)) as usize).min(TEXT_LEN);
        let mut text = [0u8; TEXT_LEN];
        for (i, byte) in text.iter_mut().enumerate().take(len) {
            *byte = read_volatile(addr_of_mut!((*saved()).text).cast::<u8>().add(i));
        }
        Some(PreviousStop { text, len })
    }
}

// Which variants are built depends on the PSRAM features.
#[allow(dead_code)]
pub enum PsramReport {
    /// This configuration does not look for the PSRAM.
    NotProbed,
    NotFound,
    Found { size: usize, base: usize },
}

#[embassy_executor::task]
pub async fn boot_report(previous_stop: Option<PreviousStop>, stop_flag: bool, psram: PsramReport) {
    // RMK's logger sets the level when it registers itself; `Off` until then.
    while log::max_level() == log::LevelFilter::Off {
        Timer::after_millis(50).await;
    }
    log::info!("Agar Mini start (usb-log)");
    match psram {
        PsramReport::NotProbed => {}
        PsramReport::NotFound => log::warn!("PSRAM: not found"),
        PsramReport::Found { size, base } => log::info!("PSRAM: {} bytes at {:#010x}", size, base),
    }
    match &previous_stop {
        Some(stop) => log::error!("the previous run stopped: {}", stop.as_str()),
        None => log::info!("no stop recorded from the previous run"),
    }
    // Warning level, so that a `quiet-log` build says it too.
    if stop_flag {
        log::warn!("stop flag set: the previous run stopped; status LED flashing until the next restart");
    }
    // A stop on the other core while this one runs: say it at once.
    loop {
        Timer::after_millis(300).await;
        // SAFETY: as in `take_previous_stop`; the marker is left in place
        // for the next start.
        let stopped = unsafe { read_volatile(addr_of_mut!((*saved()).marker)) } == MARKER;
        if stopped {
            let mut stop = PreviousStop { text: [0; TEXT_LEN], len: 0 };
            unsafe {
                stop.len = (read_volatile(addr_of_mut!((*saved()).len)) as usize).min(TEXT_LEN);
                for i in 0..stop.len {
                    stop.text[i] = read_volatile(addr_of_mut!((*saved()).text).cast::<u8>().add(i));
                }
            }
            log::error!("the other core stopped: {}", stop.as_str());
            loop {
                Timer::after_secs(3600).await;
            }
        }
    }
}
