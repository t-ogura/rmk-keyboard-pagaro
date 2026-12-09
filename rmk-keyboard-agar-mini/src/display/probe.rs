//! `panel-probe`: what each signal pin of the panel connector (J3) does when
//! nothing drives it.
//!
//! Written 2026-12-06, after the first power-up with the panel gave a dark
//! screen and a touch controller that held `TP_INT` low and did not answer.
//! The question is whether the plug's pins land on the pads they were designed
//! for, and that is answered without driving anything: every pin is read once
//! on the pad's weak pull-up and once on its weak pull-down (tens of
//! kilohms). A pin that follows both pulls has nothing strong on it; a pin
//! that reads low on the pull-up is held low from outside (a ground pin of
//! the panel landing there would do that); high on the pull-down, held high.
//!
//! The 3.3 V pads of J3 are always powered (that is the board). The panel
//! supply (`OLED_PWR_EN`) stays off, except for 0.3 s in the first round.
//! The whole survey repeats every 6 s so that it can be read whenever the
//! serial port is opened. Readings follow `read_on_pull` in mod.rs (input
//! buffer on only for the instant of reading, RP2350-E9).

use embassy_rp::gpio::{Flex, Pull};
use core::future::Future;

use embassy_time::{Instant, Timer};

use super::{DisplayResources, read_on_pull};

struct Line {
    name: &'static str,
    /// Panel pin = pad of J3.
    panel_pin: u8,
    gpio: usize,
    pin: Flex<'static>,
}

pub async fn run(res: DisplayResources) -> ! {
    // GP19 as a `Flex`: an output for the supply, and released for the test
    // in `released_level`.
    let mut supply = Flex::new(res.oled_pwr_en);
    supply.set_low();
    supply.set_as_output();
    let mut lines = [
        Line { name: "TP_INT", panel_pin: 2, gpio: 29, pin: Flex::new(res.tp_int) },
        Line { name: "I2C_SDA", panel_pin: 3, gpio: 38, pin: Flex::new(res.i2c_sda) },
        Line { name: "I2C_SCL", panel_pin: 4, gpio: 39, pin: Flex::new(res.i2c_scl) },
        Line { name: "TP_RST", panel_pin: 6, gpio: 30, pin: Flex::new(res.tp_rst) },
        Line { name: "AVDD_EN", panel_pin: 11, gpio: 28, pin: Flex::new(res.avdd_en) },
        Line { name: "LCD_RST", panel_pin: 14, gpio: 26, pin: Flex::new(res.lcd_rst) },
        Line { name: "QSPI_CS", panel_pin: 15, gpio: 25, pin: Flex::new(res.qspi_cs) },
        Line { name: "QSPI_D0", panel_pin: 16, gpio: 20, pin: Flex::new(res.qspi_d0) },
        Line { name: "QSPI_D1", panel_pin: 17, gpio: 21, pin: Flex::new(res.qspi_d1) },
        Line { name: "QSPI_CLK", panel_pin: 19, gpio: 24, pin: Flex::new(res.qspi_clk) },
        Line { name: "QSPI_D2", panel_pin: 21, gpio: 22, pin: Flex::new(res.qspi_d2) },
        Line { name: "QSPI_D3", panel_pin: 22, gpio: 23, pin: Flex::new(res.qspi_d3) },
        Line { name: "LCD_TE", panel_pin: 23, gpio: 27, pin: Flex::new(res.lcd_te) },
    ];
    for line in lines.iter_mut() {
        line.pin.set_as_input();
        super::pad_buffer(line.gpio, false);
        line.pin.set_pull(Pull::None);
    }
    // Time for the serial port to be opened.
    Timer::after_secs(4).await;
    let mut round = 0u32;
    loop {
        info!("probe: round {}, panel supply off (I2C_SDA / I2C_SCL have 4.7k to 3.3 V on the board)", round);
        survey(&mut lines, "off").await;
        if round == 0 {
            supply.set_high();
            Timer::after_millis(300).await;
            info!("probe: panel supply ON for this pass only");
            survey(&mut lines, "ON").await;
            supply.set_low();
            info!("probe: panel supply off again");
        }
        // 2026-12-06: the regulator's enable (R8, towards C2) measured 0 V while
        // the firmware held GP19 high. Is GP19 connected to that net at all?
        // R8 is 100k to ground: a pin that is connected to it falls at once when
        // released; a pin that is not stays where it was left.
        let enable = released_level(&mut supply, 19).await;
        supply.set_low();
        supply.set_as_output();
        info!(
            "probe: OLED_PWR_EN (GP19) driven high, released, read 5 ms later: {} -> {}",
            if enable { "H" } else { "L" },
            if enable { "NOT pulled down: no connection to R8 / the regulator" } else { "pulled down: connected to R8" }
        );
        // The same on a pin known to have nothing pulling it (QSPI_CS, an input of
        // the panel or open): it must stay high, or the test proves nothing.
        let control = released_level(&mut lines[6].pin, lines[6].gpio).await;
        lines[6].pin.set_as_input();
        info!("probe: control, {} (GP{}) treated the same way: {} (H expected)", lines[6].name, lines[6].gpio, if control { "H" } else { "L" });
        // 2026-12-06: the touch controller answers on no address (hardware I2C,
        // 100 kHz), although it is alive (INT and RST held high, INT low on a
        // touch). The reference driver (SensorLib TouchDrvCST92xx) uses 0x5A and
        // talks 30 ms after a reset. Is it the two lines? The I2C peripheral
        // cannot exchange SDA and SCL, so both ways are tried bit by bit here.
        touch_bus(&mut lines, "as it is").await;
        // The controller's own reset (driver timing: low 10 ms, then 30 ms).
        lines[3].pin.set_low();
        lines[3].pin.set_as_output();
        Timer::after_millis(10).await;
        lines[3].pin.set_as_input();
        Timer::after_millis(30).await;
        touch_bus(&mut lines, "30 ms after a touch reset").await;
        Timer::after_millis(300).await;
        touch_bus(&mut lines, "0.3 s after a touch reset").await;
        round += 1;
        // A diagnosis build is written, read once and replaced. After two rounds
        // it goes back to the boot loader on its own, so that the next build can
        // be written without anyone pressing BOOT + RESET.
        if round == 1 {
            // (Kept from the search for the 10-bit addressing mistake.)
            // Bit-banged at about 20 kHz the controller answers at 0x5A; through
            // the I2C peripheral at 100 kHz and 400 kHz it did not. How fast do
            // the lines rise, and at which speed does the peripheral get through?
            rise_time(&mut lines[1]).await;
            rise_time(&mut lines[2]).await;
        }
        if round == 2 {
            hardware_i2c().await;
            info!("probe: two rounds done, going to the boot loader (the RP2350 drive appears)");
            Timer::after_millis(800).await;
            embassy_rp::rom_data::reset_to_usb_boot(0, 0);
        }
        Timer::after_secs(6).await;
    }
}

/// Drive the pin high for 20 ms, release it with no pull and the input buffer
/// off, and read it 5 ms later. Leaves the pin released (input, no pull).
async fn released_level(pin: &mut Flex<'static>, gpio: usize) -> bool {
    pin.set_pull(Pull::None);
    pin.set_high();
    pin.set_as_output();
    Timer::after_millis(20).await;
    super::pad_buffer(gpio, false);
    pin.set_as_input();
    super::pad_buffer(gpio, false);
    Timer::after_millis(5).await;
    super::pad_buffer(gpio, true);
    Timer::after_micros(50).await;
    let high = pin.is_high();
    super::pad_buffer(gpio, false);
    high
}

/// Scan with the lines as designed (pad 3 = SDA, pad 4 = SCL) and exchanged.
async fn touch_bus(lines: &mut [Line], when: &'static str) {
    let (head, tail) = lines.split_at_mut(2);
    let pad3 = &mut head[1]; // I2C_SDA, GP38
    let pad4 = &mut tail[0]; // I2C_SCL, GP39
    for line in [&mut *pad3, &mut *pad4] {
        line.pin.set_pull(Pull::None);
        line.pin.set_low(); // the output latch: driven = low, released = the board's 4.7k
        line.pin.set_as_input();
        super::pad_buffer(line.gpio, true);
    }
    Timer::after_millis(2).await;
    info!(
        "probe i2c ({}): idle levels pad 3 {} / pad 4 {}",
        when,
        if pad3.pin.is_high() { "H" } else { "L" },
        if pad4.pin.is_high() { "H" } else { "L" }
    );
    scan(&mut pad3.pin, &mut pad4.pin, when, "as designed: pad 3 = SDA, pad 4 = SCL").await;
    scan(&mut pad4.pin, &mut pad3.pin, when, "EXCHANGED: pad 4 = SDA, pad 3 = SCL").await;
    for line in [pad3, pad4] {
        line.pin.set_as_input();
        super::pad_buffer(line.gpio, false);
    }
}

/// How long a line takes to read high after being released from low.
async fn rise_time(line: &mut Line) {
    line.pin.set_pull(Pull::None);
    line.pin.set_low();
    line.pin.set_as_input();
    super::pad_buffer(line.gpio, true);
    // What one turn of the waiting loop costs.
    let started = Instant::now();
    let mut turns = 0u32;
    while turns < 200_000 {
        if line.pin.is_low() {
            core::hint::spin_loop();
        }
        turns += 1;
    }
    let ns_per_turn = (started.elapsed().as_micros() * 1000 / 200_000) as u32;
    let mut worst = 0u32;
    for _ in 0..5 {
        line.pin.set_as_output();
        Timer::after_millis(1).await;
        line.pin.set_as_input();
        let mut waited = 0u32;
        while line.pin.is_low() && waited < 2_000_000 {
            waited += 1;
        }
        worst = worst.max(waited);
        Timer::after_millis(1).await;
    }
    info!(
        "probe rise: {} reads high {} loop turns after release (worst of 5), a turn is about {} ns -> about {} ns",
        line.name,
        worst,
        ns_per_turn,
        worst * ns_per_turn
    );
    super::pad_buffer(line.gpio, false);
}

/// The touch controller through the I2C peripheral (I2C1, as the firmware
/// uses it), at four speeds. Runs last: it takes the two pins away from the
/// `Flex` handles in `lines`, which are not used again afterwards.
async fn hardware_i2c() {
    use embassy_rp::i2c::{self, I2c};
    use embassy_rp::peripherals::{I2C1, PIN_38, PIN_39};
    for hz in [20_000u32, 100_000] {
        let mut config = i2c::Config::default();
        config.frequency = embassy_rp::time::Hertz(hz);
        // SAFETY: nothing else uses I2C1 or these two pins from here on; the
        // board reboots into the boot loader right after this function.
        let mut bus = unsafe { I2c::new(I2C1::steal(), PIN_39::steal(), PIN_38::steal(), crate::Irqs, config) };
        // Start the transfer (one poll loads the FIFO; the peripheral then runs
        // on its own), and watch the two pads meanwhile: SDA is noted at every
        // rising edge of SCL. Expected for address 0x5A, write: 1 0 1 1 0 1 0 0
        // and then the acknowledge bit (0 = the controller answers).
        let mut bits = [2u8; 12];
        let mut edges = 0usize;
        let mut scl_low = 0u32;
        let mut sda_low = 0u32;
        let written = {
            let mut transfer = core::pin::pin!(bus.write(0x5Au8, &[0xD0, 0x00]));
            let mut early = None;
            core::future::poll_fn(|cx| {
                if let core::task::Poll::Ready(result) = transfer.as_mut().poll(cx) {
                    early = Some(result);
                }
                core::task::Poll::Ready(())
            })
            .await;
            let mut last_scl = true;
            let started = Instant::now();
            let mut turns = 0u32;
            while turns < 4_000_000 {
                // SIO GPIO_HI_IN: bit 6 = GP38 (SDA), bit 7 = GP39 (SCL).
                // SAFETY: reading an input register.
                let pads = unsafe { core::ptr::read_volatile(0xd000_0008 as *const u32) };
                let sda = pads & (1 << 6) != 0;
                let scl = pads & (1 << 7) != 0;
                if !scl {
                    scl_low += 1;
                }
                if !sda {
                    sda_low += 1;
                }
                if scl && !last_scl && edges < bits.len() {
                    bits[edges] = sda as u8;
                    edges += 1;
                }
                last_scl = scl;
                turns += 1;
                if turns & 0xfff == 0 && started.elapsed().as_micros() > 3000 {
                    break;
                }
            }
            info!(
                "probe i2c1 at {} Hz, pads during the address: {} samples, SCL low in {}, SDA low in {}, SDA at the first SCL rising edges {:?} (2 = no edge)",
                hz, turns, scl_low, sda_low, bits
            );
            match early {
                Some(result) => result,
                None => transfer.await,
            }
        };
        let mut report = [0u8; 15];
        let read = bus.write_read(0x5Au8, &[0xD0, 0x00], &mut report).await;
        info!(
            "probe i2c1 at {} Hz: write D0 00 -> {:?}; write D0 00 + read 15 -> {:?} {:02x?}",
            hz, written, read, report
        );
        drop(bus);
        Timer::after_millis(20).await;
    }
}

const HALF_BIT_US: u64 = 25; // about 20 kHz

fn drive(pin: &mut Flex<'static>, low: bool) {
    if low {
        pin.set_as_output();
    } else {
        pin.set_as_input();
    }
}

/// Address every 7-bit address for writing and log the ones that acknowledge.
async fn scan(sda: &mut Flex<'static>, scl: &mut Flex<'static>, when: &'static str, how: &'static str) {
    let mut found = 0u32;
    for address in 0x08u8..0x78 {
        // start
        drive(sda, true);
        Timer::after_micros(HALF_BIT_US).await;
        drive(scl, true);
        Timer::after_micros(HALF_BIT_US).await;
        let byte = address << 1; // write
        for bit in (0..8).rev() {
            drive(sda, byte & (1 << bit) == 0);
            Timer::after_micros(HALF_BIT_US).await;
            drive(scl, false);
            Timer::after_micros(HALF_BIT_US).await;
            drive(scl, true);
        }
        // acknowledge bit
        drive(sda, false);
        Timer::after_micros(HALF_BIT_US).await;
        drive(scl, false);
        Timer::after_micros(HALF_BIT_US).await;
        let ack = sda.is_low();
        drive(scl, true);
        // stop
        drive(sda, true);
        Timer::after_micros(HALF_BIT_US).await;
        drive(scl, false);
        Timer::after_micros(HALF_BIT_US).await;
        drive(sda, false);
        Timer::after_micros(4 * HALF_BIT_US).await;
        if ack {
            info!("probe i2c ({}, {}): ANSWER at {:#04x}", when, how, address);
            found += 1;
        }
    }
    info!("probe i2c ({}, {}): {} address(es) answered", when, how, found);
}

async fn survey(lines: &mut [Line], supply: &'static str) {
    for line in lines.iter_mut() {
        let up = read_on_pull(&mut line.pin, line.gpio, Pull::Up).await;
        let down = read_on_pull(&mut line.pin, line.gpio, Pull::Down).await;
        line.pin.set_pull(Pull::None);
        let verdict = match (up, down) {
            (true, false) => "follows the pulls",
            (false, false) => "HELD LOW",
            (true, true) => "held high",
            (false, true) => "inconsistent",
        };
        info!(
            "probe [{}] pin {} {}: pull-up {} / pull-down {} -> {}",
            supply,
            line.panel_pin,
            line.name,
            if up { "H" } else { "L" },
            if down { "H" } else { "L" },
            verdict
        );
    }
}
