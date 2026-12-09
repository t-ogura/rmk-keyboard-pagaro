//! CO5300 AMOLED controller, 480 x 480, over a 4-wire "QSPI" pixel bus made
//! with PIO0 (D0..D3 = GP20..GP23, CLK = GP24) and DMA. CS (GP25) and RESET
//! (GP26) are plain GPIOs.
//!
//! Sources (docs/firmware_research_2026-11-20.md in the hardware folder):
//! - framing: command phase on D0 only, `02 00 CMD 00` + parameters; pixels
//!   `32 00 2C 00` then data on four lines;
//! - PIO program: Waveshare RP2350-Touch-AMOLED-1.75 (`out pins, 4 side 0` /
//!   `nop side 1`);
//! - init table: Waveshare ESP32-S3-Touch-AMOLED-2.16 (same 480 x 480 CO5300
//!   + CST9220 combination).
//!
//! NOT CONFIRMED FOR THIS PANEL (ask the seller): its own init table, the
//! power-up order and timing, AVDD_EN polarity, the maximum clock. Nothing
//! here has been run. `AVDD_EN` (GP28) is deliberately not driven.

use embassy_rp::Peri;
use embassy_rp::dma;
use embassy_rp::gpio::{Level, Output};
use embassy_rp::pio::program::{Assembler, OutDestination, SideSet};
use embassy_rp::pio::{
    Common, Config, Direction, FifoJoin, Instance, PioPin, ShiftConfig, ShiftDirection, StateMachine,
};
use embassy_time::Timer;

pub const WIDTH: u16 = 480;
pub const HEIGHT: u16 = 480;

/// SCLK = clk_sys / (2 * CLOCK_DIVIDER). 4 -> 18.75 MHz at 150 MHz: slow on
/// purpose for bring-up. The Waveshare RP2350 board runs divider 1 (75 MHz).
#[cfg(not(any(feature = "panel-37mhz", feature = "panel-75mhz")))]
const CLOCK_DIVIDER: u16 = 4;
/// 37.5 MHz. Not tried on the board.
#[cfg(all(feature = "panel-37mhz", not(feature = "panel-75mhz")))]
const CLOCK_DIVIDER: u16 = 2;
/// 75 MHz, the Waveshare RP2350 board's setting. Not tried on the board.
#[cfg(feature = "panel-75mhz")]
const CLOCK_DIVIDER: u16 = 1;

pub struct Co5300<'d, P: Instance, const S: usize> {
    sm: StateMachine<'d, P, S>,
    dma: dma::Channel<'d, embassy_rp::mode::Async>,
    cs: Output<'d>,
    reset: Output<'d>,
}

impl<'d, P: Instance, const S: usize> Co5300<'d, P, S> {
    #[allow(clippy::too_many_arguments)]
    pub fn new<D: dma::ChannelInstance>(
        common: &mut Common<'d, P>,
        mut sm: StateMachine<'d, P, S>,
        dma: Peri<'d, D>,
        irq: impl embassy_rp::interrupt::typelevel::Binding<D::Interrupt, dma::InterruptHandler<D>> + 'd,
        d0: Peri<'d, impl PioPin>,
        d1: Peri<'d, impl PioPin>,
        d2: Peri<'d, impl PioPin>,
        d3: Peri<'d, impl PioPin>,
        clk: Peri<'d, impl PioPin>,
        cs: Output<'d>,
        reset: Output<'d>,
    ) -> Self {
        // .wrap_target
        //     out pins, 4   side 0    ; next nibble out, clock low
        //     nop           side 1    ; clock high: the panel samples
        // .wrap
        let mut a: Assembler<32> = Assembler::new_with_side_set(SideSet::new(false, 1, false));
        let mut wrap_target = a.label();
        let mut wrap_source = a.label();
        a.bind(&mut wrap_target);
        a.out_with_side_set(OutDestination::PINS, 4, 0);
        a.nop_with_side_set(1);
        a.bind(&mut wrap_source);
        let program = common.load_program(&a.assemble_with_wrap(wrap_source, wrap_target));

        let d0 = common.make_pio_pin(d0);
        let d1 = common.make_pio_pin(d1);
        let d2 = common.make_pio_pin(d2);
        let d3 = common.make_pio_pin(d3);
        let clk = common.make_pio_pin(clk);

        let mut cfg = Config::default();
        cfg.use_program(&program, &[&clk]);
        // Must be four consecutive GPIOs, lowest first (GP20..GP23).
        cfg.set_out_pins(&[&d0, &d1, &d2, &d3]);
        cfg.clock_divider = CLOCK_DIVIDER.into();
        cfg.fifo_join = FifoJoin::TxOnly;
        // One byte per FIFO entry, high nibble first. A byte written to the
        // FIFO by 8-bit DMA is replicated over the 32-bit word by the bus, so
        // it is also present in the top byte, where a left shift starts.
        cfg.shift_out = ShiftConfig {
            auto_fill: true,
            threshold: 8,
            direction: ShiftDirection::Left,
        };
        sm.set_config(&cfg);
        sm.set_pin_dirs(Direction::Out, &[&d0, &d1, &d2, &d3, &clk]);
        sm.set_enable(true);

        Self {
            sm,
            dma: dma::Channel::new(dma, irq),
            cs,
            reset,
        }
    }

    /// One byte in the single-line phase: each bit becomes a nibble with the
    /// bit on D0, so a byte is four FIFO entries.
    async fn push_1wire(&mut self, byte: u8) {
        for pair in (0..4).rev() {
            let hi = (byte >> (pair * 2 + 1)) & 1;
            let lo = (byte >> (pair * 2)) & 1;
            let out = (hi << 4) | lo;
            self.sm.tx().wait_push((out as u32) << 24).await;
        }
    }

    /// Wait until everything queued has left the pins, so CS may rise.
    async fn flush(&mut self) {
        while !self.sm.tx().empty() {
            embassy_futures::yield_now().await;
        }
        // The last byte is still in the shift register: 8 clocks at most.
        // A blocking wait on purpose. The Slint screens call this through
        // `embassy_futures::block_on` (Slint hands each line over from a
        // synchronous callback), and an `embassy_time::Timer` polled there
        // panics: without the generic timer queue it only accepts wakers of
        // the embassy executor. That panic, on core 1 and inside the time
        // driver's critical section, froze the whole board on 2026-12-06.
        // Nothing reachable from `set_window`, `begin_pixels`, `pixels` and
        // `end_pixels` may use `Timer`.
        embassy_time::block_for(embassy_time::Duration::from_micros(10));
    }

    pub async fn command(&mut self, cmd: u8, params: &[u8]) {
        self.cs.set_low();
        for b in [0x02, 0x00, cmd, 0x00] {
            self.push_1wire(b).await;
        }
        for &b in params {
            self.push_1wire(b).await;
        }
        self.flush().await;
        self.cs.set_high();
    }

    /// Hardware reset, then the init sequence. The panel supply must already
    /// be on (`OLED_PWR_EN`) and settled.
    pub async fn init(&mut self) {
        // Waveshare RP2350 timing: 50 ms high, 50 ms low, 300 ms high.
        self.reset.set_high();
        Timer::after_millis(50).await;
        self.reset.set_low();
        Timer::after_millis(50).await;
        self.reset.set_high();
        Timer::after_millis(300).await;

        self.command(0x11, &[]).await; // sleep out
        Timer::after_millis(600).await;
        self.command(0xFE, &[0x20]).await; // manufacturer page
        self.command(0x19, &[0x10]).await;
        self.command(0x1C, &[0xA0]).await;
        self.command(0xFE, &[0x00]).await; // user page
        self.command(0xC4, &[0x80]).await; // QSPI pixel interface
        self.command(0x3A, &[0x55]).await; // RGB565
        self.command(0x35, &[0x00]).await; // TE on
        self.command(0x53, &[0x20]).await;
        self.command(0x51, &[0x40]).await; // brightness: a quarter for bring-up
        self.command(0x63, &[0xFF]).await;
        self.set_window(0, 0, WIDTH - 1, HEIGHT - 1).await;
        // Memory access control = the picture's orientation. The Waveshare
        // table has 0xA0 (row / column exchange + mirror: a quarter turn) for
        // the way that board mounts its panel. Here, with the panel's flex
        // edge towards the keyboard front, 0xA0 showed the status screen a
        // quarter turn to the left (user, 2026-12-06; the text was readable,
        // so the controller does apply the exchange bit). 0x00 = no turn.
        // NOT YET SEEN ON THE BOARD: if it comes out upside down, 0xC0.
        self.command(0x36, &[0x00]).await;
        self.command(0x29, &[]).await; // display on
        Timer::after_millis(600).await;
    }

    /// 0..=255.
    #[allow(dead_code)] // not used by the bring-up test
    pub async fn set_brightness(&mut self, level: u8) {
        self.command(0x51, &[level]).await;
    }

    /// Display off / on (0x28 / 0x29). The panel keeps its picture memory
    /// while off, so nothing has to be sent again afterwards. The panel
    /// supply stays on. NOT TRIED ON THE PANEL.
    #[allow(dead_code)] // not used by the bring-up test
    pub async fn display_on(&mut self, on: bool) {
        self.command(if on { 0x29 } else { 0x28 }, &[]).await;
    }

    /// The CO5300 wants an even start and an odd end on both axes.
    pub async fn set_window(&mut self, x0: u16, y0: u16, x1: u16, y1: u16) {
        let (x0, x1) = (x0 & !1, x1 | 1);
        let (y0, y1) = (y0 & !1, y1 | 1);
        self.command(0x2A, &[(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8])
            .await;
        self.command(0x2B, &[(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8])
            .await;
    }

    /// Start a pixel write into the current window. Follow with `pixels`
    /// (any number of calls) and then `end_pixels`.
    pub async fn begin_pixels(&mut self) {
        self.cs.set_low();
        for b in [0x32, 0x00, 0x2C, 0x00] {
            self.push_1wire(b).await;
        }
    }

    /// RGB565, high byte first, on four lines, by DMA.
    pub async fn pixels(&mut self, data: &[u8]) {
        self.sm.tx().dma_push(&mut self.dma, data, false).await;
    }

    /// The same, without waiting: the transfer has begun when this returns,
    /// and the returned future is done when the last byte has been handed to
    /// the PIO. `data` goes out while the caller prepares the next row
    /// (dropping the future instead of awaiting it aborts the transfer).
    #[cfg_attr(not(feature = "display-ui-lab"), allow(dead_code))] // the ui-lab screen's loop only
    pub fn pixels_start<'a>(&'a mut self, data: &'a [u8]) -> dma::Transfer<'a> {
        self.sm.tx().dma_push(&mut self.dma, data, false)
    }

    pub async fn end_pixels(&mut self) {
        self.flush().await;
        self.cs.set_high();
    }

    /// Whole screen in one RGB565 colour, one line buffer (960 bytes) at a time.
    #[cfg_attr(feature = "_ui", allow(dead_code))] // used by the fill test only
    pub async fn fill(&mut self, rgb565: u16) {
        let mut line = [0u8; WIDTH as usize * 2];
        for px in line.chunks_exact_mut(2) {
            px.copy_from_slice(&rgb565.to_be_bytes());
        }
        self.set_window(0, 0, WIDTH - 1, HEIGHT - 1).await;
        self.begin_pixels().await;
        for _ in 0..HEIGHT {
            self.pixels(&line).await;
        }
        self.end_pixels().await;
    }
}

/// Convenience for callers that only have levels to give.
pub fn idle_high<'d>(pin: Peri<'d, impl embassy_rp::gpio::Pin>) -> Output<'d> {
    Output::new(pin, Level::High)
}
