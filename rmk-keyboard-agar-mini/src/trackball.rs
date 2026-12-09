//! Pins for the PAW3222 trackball sensor (GP43 CS, GP44 MOTION, GP45 SDIO,
//! GP46 SCLK). The sensor driver itself is `rmk::input_device::paw3222` from
//! the t-ogura/rmk fork, in use on the Aerogu34 (nRF52840). What is new here
//! is only the RP2350 side of its bit-banged bus.

use core::convert::Infallible;

use embassy_rp::gpio::{Flex, Output, Pull};
use embedded_hal::digital::{ErrorType, InputPin, OutputPin};
use rmk::driver::flex_pin::FlexPin;

/// SDIO: one wire, driven by the MCU for the address byte and by the sensor
/// for the data byte.
///
/// RMK has this for `embassy_rp::gpio::Flex` only behind its `rp2040`
/// feature, and that version turns the internal pull-down on while reading.
/// No pull here: the sensor drives the line whenever it is read, and RP2350
/// pull-downs are the subject of erratum RP2350-E9.
pub struct SdioPin<'d>(Flex<'d>);

impl<'d> SdioPin<'d> {
    pub fn new(mut pin: Flex<'d>) -> Self {
        pin.set_pull(Pull::None);
        pin.set_as_input();
        Self(pin)
    }
}

impl ErrorType for SdioPin<'_> {
    type Error = Infallible;
}

impl InputPin for SdioPin<'_> {
    fn is_high(&mut self) -> Result<bool, Infallible> {
        Ok(self.0.is_high())
    }
    fn is_low(&mut self) -> Result<bool, Infallible> {
        Ok(self.0.is_low())
    }
}

impl OutputPin for SdioPin<'_> {
    fn set_high(&mut self) -> Result<(), Infallible> {
        self.0.set_high();
        Ok(())
    }
    fn set_low(&mut self) -> Result<(), Infallible> {
        self.0.set_low();
        Ok(())
    }
}

impl FlexPin for SdioPin<'_> {
    fn set_as_input(&mut self) {
        self.0.set_as_input();
    }
    fn set_as_output(&mut self) {
        self.0.set_as_output();
    }
}

/// SCLK with a guaranteed minimum time after each edge.
///
/// RMK's `BitBangSpiBus` spaces its edges with a 12-iteration spin loop that
/// was sized for a 64 MHz Cortex-M4. At 150 MHz that loop is too short to be
/// sure of the PAW3222's limits (2 MHz clock, 250 ns hold), so every edge
/// made here is followed by `EDGE_HOLD_CYCLES` CPU cycles.
///
/// NOT MEASURED: check SCLK with a scope or logic analyser on the real board.
pub struct SlowClock<'d>(Output<'d>);

/// 60 cycles at 150 MHz = 400 ns per half period -> SCLK at most 1.25 MHz.
const EDGE_HOLD_CYCLES: u32 = 60;

impl<'d> SlowClock<'d> {
    pub fn new(pin: Output<'d>) -> Self {
        Self(pin)
    }
}

impl ErrorType for SlowClock<'_> {
    type Error = Infallible;
}

impl OutputPin for SlowClock<'_> {
    fn set_high(&mut self) -> Result<(), Infallible> {
        self.0.set_high();
        cortex_m::asm::delay(EDGE_HOLD_CYCLES);
        Ok(())
    }
    fn set_low(&mut self) -> Result<(), Infallible> {
        self.0.set_low();
        cortex_m::asm::delay(EDGE_HOLD_CYCLES);
        Ok(())
    }
}
