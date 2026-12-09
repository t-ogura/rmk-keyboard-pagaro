//! CST9220 capacitive touch controller: I2C1 (SDA GP38, SCL GP39), address
//! 0x5A, INT GP29, RST GP30.
//!
//! Protocol as recorded in the hardware folder's firmware research (from
//! lewisxhe SensorLib `TouchDrvCST92xx`): write `D0 00`, read 15 bytes,
//! acknowledge with `D0 00 AB`; the report is valid when byte 6 is 0xAB; up
//! to two points.
//!
//! The byte layout inside a report (`parse`) is written FROM MEMORY of that
//! library and has NOT been checked against it or against a real panel:
//! treat coordinates as unverified until the raw bytes have been looked at
//! (they are logged by the display test).

use embassy_rp::gpio::{Input, Output};
use embassy_rp::i2c::{Error, I2c};
use embassy_rp::mode::Async;
use embassy_time::{Duration, Instant, Timer, with_timeout};

// What is done when reads fail (added 2026-12-06, after the panel's
// connection was handled with the power on and every read then failed with
// `Abort(ArbitrationLoss)` until the cable was unplugged):
/// Failed reads in a row from which on the controller is reset.
const RESET_AFTER: u32 = 3;
/// A transfer that has not ended by then counts as failed (a clock line held
/// low would otherwise stop the screen's loop for good). A report and its
/// acknowledgement take about 2.5 ms at 100 kHz.
const TRANSFER_MAX: Duration = Duration::from_millis(50);
/// From the first reset to the read that follows it. A guess, as in `reset`.
const AFTER_RESET: Duration = Duration::from_millis(100);
/// While resetting has not helped: one reset and one read per this.
const RETRY_EVERY: Duration = Duration::from_secs(1);

/// 7-bit address. It must reach embassy-rp as a `u8`: its `Address` is built
/// `From<u8>` as a 7-bit and `From<u16>` as a 10-BIT address. This driver used
/// to pass `ADDRESS as u16`; on the wire that is the 10-bit header 0xF0 (seen
/// on the pads 2026-12-06), which no device answers.
pub const ADDRESS: u8 = 0x5A;
pub const REPORT_LEN: usize = 15;

#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "swd-log", derive(defmt::Format))]
// `display-test` only prints it, and rustc does not count `Debug` as a use.
#[cfg_attr(not(feature = "swd-log"), allow(dead_code))]
pub struct TouchPoint {
    pub x: u16,
    pub y: u16,
}

pub struct Cst9220<'d> {
    i2c: I2c<'d, Async>,
    int: Input<'d>,
    reset: Output<'d>,
    /// Reads that failed since the last one that worked.
    failed: u32,
    /// No transfer before this (the wait after a reset).
    quiet_until: Instant,
}

impl<'d> Cst9220<'d> {
    pub fn new(i2c: I2c<'d, Async>, int: Input<'d>, reset: Output<'d>) -> Self {
        Self { i2c, int, reset, failed: 0, quiet_until: Instant::from_ticks(0) }
    }

    /// Hardware reset (also the only way out of the controller's sleep).
    /// Timing is a guess in the absence of the panel's own data.
    pub async fn reset(&mut self) {
        self.reset.set_low();
        Timer::after_millis(10).await;
        self.reset.set_high();
        Timer::after_millis(50).await;
    }

    /// Bring-up aid: log every 7-bit address that acknowledges a one-byte
    /// read, and the level of INT. Added 2026-12-06, when 0x5A did not answer.
    #[allow(dead_code)] // the bring-up test only
    pub async fn scan(&mut self, when: &'static str) {
        let mut found = 0u32;
        // Reads that did not end (2026-12-06: a scan without this limit never
        // came back, and with it the screen never started).
        let mut stuck = 0u32;
        for address in 0x08u8..0x78 {
            let mut byte = [0u8; 1];
            match with_timeout(TRANSFER_MAX, self.i2c.read(address, &mut byte)).await {
                Ok(Ok(())) => {
                    info!("i2c scan ({}): answer at {:#04x}", when, address);
                    found += 1;
                }
                Ok(Err(_)) => {}
                Err(_) => {
                    if stuck == 0 {
                        let (sda, scl) = bus_levels();
                        warn!("i2c scan ({}): the read at {:#04x} did not end in {} ms; SDA high: {}, SCL high: {}", when, address, TRANSFER_MAX.as_millis(), sda, scl);
                    }
                    stuck += 1;
                }
            }
        }
        let (sda, scl) = bus_levels();
        info!(
            "i2c scan ({}): {} address(es) answered, {} read(s) did not end; INT is {}, SDA high: {}, SCL high: {}",
            when,
            found,
            stuck,
            if self.int.is_high() { "high" } else { "low" },
            sda,
            scl
        );
    }

    /// Wait for the controller to signal a report (INT low). While the
    /// controller is being reset because reads failed, it returns when the
    /// next read is due instead, whatever INT says: that read is how the
    /// driver learns that the controller answers again.
    pub async fn wait_for_touch(&mut self) {
        Timer::at(self.quiet_until).await;
        if self.failed < RESET_AFTER {
            self.int.wait_for_low().await;
        }
    }

    /// Has INT gone low since this was last asked (or is it low now)?
    ///
    /// For a loop that cannot wait on INT all the time: `wait_for_touch` sees
    /// the line only while it is being awaited, and a finger that comes and
    /// goes while the screen is being drawn would pass unseen. The pin's
    /// falling edge is latched by the chip whether anybody waits or not:
    /// IO_BANK0 INTR3 (GPIO 24..31; four bits a pin: level low, level high,
    /// edge low, edge high), bit 22 for GP29, cleared by writing a 1 to it.
    /// By address, as in `bus_levels`. (embassy-rp clears the same bit when
    /// a wait on the pin begins, so ask before `wait_for_touch`, not after.)
    #[cfg_attr(not(feature = "display-ui-lab"), allow(dead_code))] // the ui-lab screen's loop only
    pub fn take_int_edge(&mut self) -> bool {
        const INTR3: *mut u32 = 0x4002_823c as *mut u32;
        const GP29_EDGE_LOW: u32 = 1 << (5 * 4 + 2);
        // SAFETY: a status register of the pin bank; writing a 1 clears the
        // latched edge of this pin and nothing else.
        let seen = unsafe { core::ptr::read_volatile(INTR3) } & GP29_EDGE_LOW != 0;
        if seen {
            unsafe { core::ptr::write_volatile(INTR3, GP29_EDGE_LOW) };
        }
        seen || self.int.is_low()
    }

    /// Read one raw report and acknowledge it. `None`: there is none to use.
    ///
    /// Failures are dealt with here. From the `RESET_AFTER`th failed read in
    /// a row on, each failure pulses the reset pin and the bus is left alone
    /// until the next attempt (`AFTER_RESET`, then `RETRY_EVERY`), so a dead
    /// controller costs one reset and one read a second, with INT low or not.
    /// The log gets one line when failures begin and one when a read works
    /// again. A data line held low by the controller is freed by embassy-rp
    /// itself at the start of a transfer (nine clock pulses and a stop); only
    /// if that does not help does it arrive here, as `SDAHeldLow`.
    pub async fn read_raw(&mut self) -> Option<[u8; REPORT_LEN]> {
        if Instant::now() < self.quiet_until {
            return None;
        }
        // A transfer cut off by the time limit is aborted by the next one:
        // embassy-rp disables the peripheral before it sets the address.
        let result = with_timeout(TRANSFER_MAX, self.transfer()).await;
        if let Ok(Ok(report)) = result {
            if self.failed > 0 {
                info!(
                    "touch: reads work again, after {} failed and {} reset(s) of the controller",
                    self.failed,
                    self.failed.saturating_sub(RESET_AFTER - 1)
                );
                self.failed = 0;
            }
            return Some(report);
        }
        self.failed = self.failed.saturating_add(1);
        if self.failed == 1 {
            // The lines as they are just after the failure: one that reads
            // low here is held by something (the bus is idle).
            let level = |high| if high { "high" } else { "low" };
            let (sda, scl) = bus_levels();
            let (sda, scl, int) = (level(sda), level(scl), level(self.int.is_high()));
            match result {
                Ok(Err(e)) => warn!(
                    "touch: read failed: {:?}; after it SDA {}, SCL {}, INT {}; from {} failures in a row the controller is reset",
                    e, sda, scl, int, RESET_AFTER
                ),
                _ => warn!(
                    "touch: read not ended in {} ms; after it SDA {}, SCL {}, INT {}; from {} failures in a row the controller is reset",
                    TRANSFER_MAX.as_millis(),
                    sda,
                    scl,
                    int,
                    RESET_AFTER
                ),
            }
        }
        if self.failed >= RESET_AFTER {
            self.reset.set_low();
            Timer::after_millis(10).await;
            self.reset.set_high();
            let wait = if self.failed == RESET_AFTER { AFTER_RESET } else { RETRY_EVERY };
            self.quiet_until = Instant::now() + wait;
        }
        None
    }

    async fn transfer(&mut self) -> Result<[u8; REPORT_LEN], Error> {
        let mut buf = [0u8; REPORT_LEN];
        self.i2c.write_read(ADDRESS, &[0xD0, 0x00], &mut buf).await?;
        self.i2c.write(ADDRESS, &[0xD0, 0x00, 0xAB]).await?;
        Ok(buf)
    }
}

/// The levels of the bus lines at this instant, for the log: (SDA, SCL).
fn bus_levels() -> (bool, bool) {
    // SIO GPIO_HI_IN (0xd000_0008 on the RP2350): bit 6 = GP38 (SDA),
    // bit 7 = GP39 (SCL). By address, as in probe.rs: embassy-rp does not
    // export its PAC without `unstable-pac`.
    // SAFETY: reading an input register.
    let pads = unsafe { core::ptr::read_volatile(0xd000_0008 as *const u32) };
    (pads & (1 << 6) != 0, pads & (1 << 7) != 0)
}

// What a report looks like once the finger has gone (seen on the board
// 2026-12-07, ui-lab log): 0 in the low nibble of byte 0 instead of 6, the
// count still 1, and the finger's last place in bytes 1..=3
// (`00 1b 09 cc 00 01 ab 00` after a touch at 444,156). A read with nothing
// to report gives 0xff throughout. Not used: see blockers_and_validation.md
// N-91 (a tap taken from that report was written and taken out again).

/// First touch point of a report, if it holds one. UNVERIFIED layout.
pub fn parse(report: &[u8; REPORT_LEN]) -> Option<TouchPoint> {
    if report[6] != 0xAB {
        return None;
    }
    let count = report[5] & 0x7F;
    if count == 0 || count > 2 {
        return None;
    }
    // 0x06 in the low nibble of byte 0 = finger down.
    if report[0] & 0x0F != 0x06 {
        return None;
    }
    Some(TouchPoint {
        x: ((report[1] as u16) << 4) | (report[3] >> 4) as u16,
        y: ((report[2] as u16) << 4) | (report[3] & 0x0F) as u16,
    })
}
