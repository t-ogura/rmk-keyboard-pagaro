//! Display and touch. Two uses, chosen by feature:
//! - `display-test`: bring-up test (fill the screen, log raw touch reports);
//! - `display-ui`: the Slint status screen (`ui.rs`);
//! - `display-ui-lab`: TRIAL of the screen designed in ../ui-lab (`ui_lab.rs`).
//!
//! Without any of these features the firmware never switches the panel supply on
//! and never drives a panel pin.
//!
//! Both run on CORE 1 with its own executor: the keyboard (RMK, USB,
//! flash storage) stays on core 0. embassy-rp requires flash writes to come
//! from core 0 and pauses core 1 for their duration, so drawing stops for a
//! moment whenever RMK saves a setting; that is the expected cost.

#![cfg_attr(feature = "panel-probe", allow(dead_code, unused_imports))]

pub mod co5300;
pub mod cst9220;
#[cfg(feature = "panel-probe")]
mod probe;
#[cfg(feature = "display-ui")]
mod ui;
#[cfg(feature = "display-ui-lab")]
mod ui_lab;

#[cfg(all(feature = "display-ui", feature = "display-ui-lab"))]
compile_error!("`display-ui` and `display-ui-lab` are two different screens: enable one of them");

use embassy_executor::Executor;
use embassy_rp::Peri;
use embassy_rp::gpio::{Flex, Input, Level, Output, Pull};
use embassy_rp::i2c::{self, I2c};
use embassy_rp::multicore::{Stack, spawn_core1};
use embassy_rp::peripherals::*;
use embassy_rp::pio::Pio;
use embassy_time::Timer;
use static_cell::StaticCell;

use crate::Irqs;

/// Everything the display side owns. Built on core 0 from `Pins`, moved to
/// core 1 whole; the drivers are created there so that their interrupts
/// (PIO0, DMA channel 3, I2C1) are enabled on core 1.
pub struct DisplayResources {
    pub pio: Peri<'static, PIO0>,
    pub dma: Peri<'static, DMA_CH3>,
    pub i2c: Peri<'static, I2C1>,
    pub oled_pwr_en: Peri<'static, PIN_19>,
    pub qspi_d0: Peri<'static, PIN_20>,
    pub qspi_d1: Peri<'static, PIN_21>,
    pub qspi_d2: Peri<'static, PIN_22>,
    pub qspi_d3: Peri<'static, PIN_23>,
    pub qspi_clk: Peri<'static, PIN_24>,
    pub qspi_cs: Peri<'static, PIN_25>,
    pub lcd_rst: Peri<'static, PIN_26>,
    pub lcd_te: Peri<'static, PIN_27>,
    pub avdd_en: Peri<'static, PIN_28>,
    pub tp_int: Peri<'static, PIN_29>,
    pub tp_rst: Peri<'static, PIN_30>,
    pub i2c_sda: Peri<'static, PIN_38>,
    pub i2c_scl: Peri<'static, PIN_39>,
    /// The PSRAM, initialised on core 0; `None` if it did not answer.
    #[cfg(feature = "display-ui-lab")]
    pub psram: Option<PsramRegion>,
}

/// Where the PSRAM is mapped.
#[cfg(feature = "display-ui-lab")]
#[derive(Clone, Copy)]
pub struct PsramRegion {
    pub base: usize,
    pub size: usize,
}

/// Slint's renderer needs far more stack than the fill test. 64 KiB is a
/// generous first value, to be trimmed once the real use has been measured.
// 2026-12-06: with 64 KiB the status screen stopped the whole board right
// after the panel init (no log, no restart, keys dead). Nothing guards the
// memory below this stack, so an overflow overwrites other statics
// silently. Doubled, and measured (`core1_stack_used`).
#[cfg(feature = "_ui")]
const CORE1_STACK_SIZE: usize = 128 * 1024;
#[cfg(not(feature = "_ui"))]
const CORE1_STACK_SIZE: usize = 16 * 1024;

static CORE1_STACK: StaticCell<Stack<CORE1_STACK_SIZE>> = StaticCell::new();
static CORE1_EXECUTOR: StaticCell<Executor> = StaticCell::new();
/// Lowest address of core 1's stack (0 = not started).
static CORE1_STACK_BASE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// (bytes of core 1's stack that have been written to, its size). The stack
/// starts as zeros and grows downwards: everything below the lowest non-zero
/// byte has never been used. If the first number is close to the second, the
/// stack has probably overflowed.
#[allow(dead_code)] // the Slint screens log it
pub fn core1_stack_used() -> (usize, usize) {
    let base = CORE1_STACK_BASE.load(core::sync::atomic::Ordering::Relaxed);
    if base == 0 {
        return (0, CORE1_STACK_SIZE);
    }
    let mut untouched = 0;
    // SAFETY: reads inside the stack's own memory, which lives for ever.
    while untouched < CORE1_STACK_SIZE && unsafe { core::ptr::read_volatile((base + untouched) as *const u8) } == 0 {
        untouched += 1;
    }
    (CORE1_STACK_SIZE - untouched, CORE1_STACK_SIZE)
}

pub fn start_on_core1(core1: Peri<'static, CORE1>, res: DisplayResources) {
    let stack = CORE1_STACK.init(Stack::new());
    CORE1_STACK_BASE.store(stack.mem.as_ptr() as usize, core::sync::atomic::Ordering::Relaxed);
    spawn_core1(core1, stack, move || {
        let executor = CORE1_EXECUTOR.init(Executor::new());
        executor.run(|spawner| spawner.spawn(display_task(res).unwrap()))
    });
}

type Panel = co5300::Co5300<'static, PIO0, 0>;
type TouchPanel = cst9220::Cst9220<'static>;

#[embassy_executor::task]
async fn display_task(res: DisplayResources) {
    #[cfg(feature = "panel-probe")]
    probe::run(res).await;
    #[cfg(not(feature = "panel-probe"))]
    run_display(res).await;
}

async fn run_display(res: DisplayResources) {
    #[cfg(feature = "display-ui-lab")]
    let psram = res.psram;
    let (panel, touch) = bring_up(res).await;
    #[cfg(feature = "bench")]
    crate::bench::cpu_check(1);
    #[cfg(feature = "bench")]
    crate::bench::start_sampler();
    #[cfg(feature = "display-ui")]
    ui::run(panel, touch).await;
    #[cfg(all(feature = "display-ui-lab", not(feature = "display-ui")))]
    ui_lab::run(panel, touch, psram).await;
    #[cfg(not(feature = "_ui"))]
    fill_test(panel, touch).await;
}

/// Panel supply on, panel initialised, touch controller reset.
async fn bring_up(res: DisplayResources) -> (Panel, TouchPanel) {
    // Power: regulator on, then wait before touching the panel. 100 ms is a
    // placeholder for the seller's power-up timing.
    let mut oled_pwr_en = Output::new(res.oled_pwr_en, Level::Low);
    // AVDD_EN (panel pin 11, "Power Supply enabled", polarity not documented).
    // Never driven: only the pad's weak pulls (tens of kilohms) are used, which
    // cannot fight whatever the panel has on that pin. It rests on the weak
    // pull-down, so that it is not floating; what it reads is logged.
    let mut avdd_en = Flex::new(res.avdd_en);
    avdd_en.set_as_input();
    pad_buffer(AVDD_EN_GPIO, false);
    avdd_en.set_pull(Pull::Down);
    Timer::after_secs(2).await;
    let low = avdd_en_read(&mut avdd_en, Pull::Down).await;
    let high = avdd_en_read(&mut avdd_en, Pull::Up).await;
    let again = avdd_en_read(&mut avdd_en, Pull::Down).await;
    info!(
        "AVDD_EN, panel supply off: reads {} with pull-down, {} with pull-up, {} with pull-down again (true = high)",
        low, high, again
    );
    oled_pwr_en.set_high();
    Timer::after_millis(100).await;
    // The reads of AVDD_EN from here on are what moves the pin, so they stand
    // outside the log macros: the `log` crate does not evaluate the arguments
    // of a level that is compiled out. With `quiet-log` (no info lines) the
    // pull-up below was never set and the screen stayed dark, 2026-12-08.
    let supply_on = avdd_en_read(&mut avdd_en, Pull::Down).await;
    info!("AVDD_EN, panel supply on: reads {} with pull-down", supply_on);
    // Tried on the panel 2026-12-06: AVDD_EN low during reset and init and
    // raised 5 s later -> the screen stayed dark. The pin survey showed it to
    // be an input with nothing strong on it (it follows the weak pulls), and
    // the reference board with the same controller ties its enable to 3.3 V.
    // So: raise it before the panel is reset and initialised.
    let raised = avdd_en_read(&mut avdd_en, Pull::Up).await;
    info!("AVDD_EN: weak pull-up before reset and init, reads {}", raised);
    Timer::after_millis(100).await;

    let Pio {
        mut common, sm0, ..
    } = Pio::new(res.pio, Irqs);
    let mut panel = co5300::Co5300::new(
        &mut common,
        sm0,
        res.dma,
        Irqs,
        res.qspi_d0,
        res.qspi_d1,
        res.qspi_d2,
        res.qspi_d3,
        res.qspi_clk,
        co5300::idle_high(res.qspi_cs),
        // Held in reset until `init` releases it.
        Output::new(res.lcd_rst, Level::Low),
    );
    panel.init().await;
    info!("display: init sequence sent");
    // Bring-up test: the init sequence switches the tearing-effect output on
    // (command 0x35). Before it the controller holds TE low (seen in the pin
    // survey). Pulses on TE after init therefore mean that the commands sent
    // over the QSPI lines reach the controller, whatever the screen shows.
    #[cfg(not(feature = "_ui"))]
    {
        let te = Input::new(res.lcd_te, Pull::None);
        let mut edges = 0u32;
        let mut highs = 0u32;
        let mut last = te.is_high();
        for _ in 0..10_000 {
            let now = te.is_high();
            if now && !last {
                edges += 1;
            }
            if now {
                highs += 1;
            }
            last = now;
            Timer::after_micros(100).await;
        }
        info!("LCD_TE after init: {} rising edges, high in {} of 10000 samples (taken 0.1 ms apart)", edges, highs);
    }
    // (Reading it leaves it on the pull-up.)
    let after_init = avdd_en_read(&mut avdd_en, Pull::Up).await;
    info!("AVDD_EN, after init: reads {} on the pull-up", after_init);
    // Keep the pull as it is (dropping the pin would release it).
    core::mem::forget(avdd_en);
    // The panel supply must stay on after this function. `oled_pwr_en` used to
    // go out of scope here, and embassy-rp releases a pin when its `Output` is
    // dropped: R8 then pulled the regulator's enable low again. Found on the
    // board 2026-12-06: 0 V on the panel supply ten seconds after start, the
    // screen dark in every test. (Whoever wants to switch the supply off later,
    // for sleep, has to carry the pin along instead.)
    core::mem::forget(oled_pwr_en);

    // No external pull-ups are assumed here; whether the board has them on
    // I2C_SDA / I2C_SCL is a question for the schematic.
    let mut i2c_config = i2c::Config::default();
    // 100 kHz for now. The failures seen on the board on 2026-12-06 (at 400 kHz
    // and at 100 kHz) were the 10-bit addressing mistake in cst9220.rs, not the
    // speed; 400 kHz has not been tried since that was corrected.
    i2c_config.frequency = embassy_rp::time::Hertz(100_000);
    let i2c = I2c::new(res.i2c, res.i2c_scl, res.i2c_sda, Irqs, i2c_config);
    let mut touch = cst9220::Cst9220::new(
        i2c,
        Input::new(res.tp_int, Pull::Up),
        Output::new(res.tp_rst, Level::High),
    );
    #[cfg(not(feature = "_ui"))]
    touch.scan("before the touch reset").await;
    touch.reset().await;
    #[cfg(not(feature = "_ui"))]
    {
        touch.scan("50 ms after the touch reset").await;
        Timer::after_millis(500).await;
        touch.scan("0.6 s after the touch reset").await;
    }
    (panel, touch)
}

/// Input buffer of a pad (by GPIO number) on / off.
///
/// RP2350-E9 (seen on this board 2026-12-06: after one reading with the
/// pull-up, the pin kept reading high on the pull-down, with no panel
/// connected): while the input buffer is on, a pad that has been high is held
/// near 2.2 V by leakage that the weak pull-down cannot overcome. With the
/// buffer off the pulls behave. So the buffer is on only for the instant of
/// a reading.
fn pad_buffer(gpio: usize, on: bool) {
    // PADS_BANK0 (0x4003_8000), GPIOn = offset 0x04 + 4 * n, IE = bit 6
    // (rp-pac 7.0.0, rp235x). embassy-rp does not export its PAC without
    // `unstable-pac`, so the bit is written through the register's atomic
    // set (+0x2000) / clear (+0x3000) aliases.
    let pad = 0x4003_8000 + 0x04 + 4 * gpio;
    const IE: u32 = 1 << 6;
    let alias = if on { 0x2000 } else { 0x3000 };
    // SAFETY: a single-bit atomic write to the pad register of a pin this
    // task owns (the caller holds its `Flex`).
    unsafe { core::ptr::write_volatile((pad + alias) as *mut u32, IE) };
}

/// Put AVDD_EN on the given weak pull, let it settle with the input buffer
/// off, read it, and leave it on that pull with the buffer off again.
async fn avdd_en_read(pin: &mut Flex<'static>, pull: Pull) -> bool {
    read_on_pull(pin, AVDD_EN_GPIO, pull).await
}

const AVDD_EN_GPIO: usize = 28;

/// The same for any pin: weak pull, settle with the input buffer off, read,
/// buffer off again. The pull stays as given.
async fn read_on_pull(pin: &mut Flex<'static>, gpio: usize, pull: Pull) -> bool {
    pad_buffer(gpio, false);
    pin.set_pull(pull);
    Timer::after_millis(20).await;
    pad_buffer(gpio, true);
    Timer::after_micros(50).await;
    let high = pin.is_high();
    pad_buffer(gpio, false);
    high
}

#[cfg(not(feature = "_ui"))]
async fn fill_test(mut panel: Panel, mut touch: TouchPanel) -> ! {
    // Red, green, blue, white, then black; a touch changes the colour.
    const COLOURS: [u16; 5] = [0xF800, 0x07E0, 0x001F, 0xFFFF, 0x0000];
    let mut next = 0;
    loop {
        panel.fill(COLOURS[next]).await;
        info!("display: filled colour {}", next);
        next = (next + 1) % COLOURS.len();
        // The colour changes only when a report could be read: a controller
        // that does not answer must not make the panel flash through the colours.
        loop {
            touch.wait_for_touch().await;
            match touch.read_raw().await {
                #[cfg(feature = "swd-log")]
                Some(raw) => {
                    defmt::info!("touch raw {=[u8]:02x} -> {}", raw[..], cst9220::parse(&raw));
                    break;
                }
                #[cfg(not(feature = "swd-log"))]
                Some(raw) => {
                    info!("touch raw {:02x?} -> {:?}", &raw[..], cst9220::parse(&raw));
                    break;
                }
                // Logged by the driver, which also keeps off the bus then.
                None => {}
            }
        }
        Timer::after_millis(200).await;
    }
}
