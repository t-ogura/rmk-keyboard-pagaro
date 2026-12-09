//! Pin map of the wired MCU board (PGA2350 = RP2350B).
//!
//! Every line below is `net_name: $p.PIN_n`, where the field name is the net
//! name of the hardware CSVs in lower case. `tools/check_pins.py` compares
//! this file with
//!   data/pga2350_gpio_frozen_v1.csv            (GPIO of each net)
//!   data/interface_40pin_frozen_v1.csv         (what crosses J1 / J2)
//!   data/interface_40pin_additions_v1.1.csv    (J2.13 = TB_LED_DATA)
//! and fails on any difference, so do not write a pin number anywhere else:
//! take it from `Pins`.
//!
//! Not listed on purpose:
//! - GP47 (`PSRAM_CS`): claimed by the PSRAM driver, never as a GPIO.
//! - GP11..GP17 (`SPARE_GP11..17`): breakout pads TP7..TP13, no function yet.

/// Take the board's pins out of `embassy_rp::Peripherals`.
///
/// A macro rather than a function so that the rest of `p` (USB, FLASH, PIO,
/// DMA, I2C ...) stays usable at the call site.
macro_rules! take_pins {
    ($p:ident) => {
        $crate::pins::Pins {
            // --- J1 (keyboard left) ---
            enc_left_b: $p.PIN_0,
            enc_left_a: $p.PIN_1,
            row3: $p.PIN_2,
            row2: $p.PIN_3,
            row1: $p.PIN_4,
            row0: $p.PIN_5,
            col4: $p.PIN_6,
            col3: $p.PIN_7,
            col2: $p.PIN_8,
            col1: $p.PIN_9,
            col0: $p.PIN_10,
            // --- MCU board only ---
            tb_led_data: $p.PIN_18,
            oled_pwr_en: $p.PIN_19,
            qspi_d0: $p.PIN_20,
            qspi_d1: $p.PIN_21,
            qspi_d2: $p.PIN_22,
            qspi_d3: $p.PIN_23,
            qspi_clk: $p.PIN_24,
            qspi_cs: $p.PIN_25,
            lcd_rst: $p.PIN_26,
            lcd_te: $p.PIN_27,
            avdd_en: $p.PIN_28,
            tp_int: $p.PIN_29,
            tp_rst: $p.PIN_30,
            status_led: $p.PIN_31,
            // --- J2 (keyboard right) ---
            col5: $p.PIN_32,
            col6: $p.PIN_33,
            col7: $p.PIN_34,
            col8: $p.PIN_35,
            col9: $p.PIN_36,
            enc_center_a: $p.PIN_37,
            i2c_sda: $p.PIN_38,
            i2c_scl: $p.PIN_39,
            enc_center_b: $p.PIN_40,
            led_data: $p.PIN_41,
            led_en: $p.PIN_42,
            tb_cs: $p.PIN_43,
            tb_motion: $p.PIN_44,
            tb_sdio: $p.PIN_45,
            tb_sclk: $p.PIN_46,
        }
    };
}
pub(crate) use take_pins;

use embassy_rp::Peri;
use embassy_rp::peripherals::*;

/// The pins, typed, so that a PIO / I2C driver can check at compile time that
/// the pin can do what is asked of it.
#[allow(dead_code)] // display / touch pins are held but not driven yet
pub struct Pins {
    pub enc_left_b: Peri<'static, PIN_0>,
    pub enc_left_a: Peri<'static, PIN_1>,
    pub row3: Peri<'static, PIN_2>,
    pub row2: Peri<'static, PIN_3>,
    pub row1: Peri<'static, PIN_4>,
    pub row0: Peri<'static, PIN_5>,
    pub col4: Peri<'static, PIN_6>,
    pub col3: Peri<'static, PIN_7>,
    pub col2: Peri<'static, PIN_8>,
    pub col1: Peri<'static, PIN_9>,
    pub col0: Peri<'static, PIN_10>,
    pub tb_led_data: Peri<'static, PIN_18>,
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
    pub status_led: Peri<'static, PIN_31>,
    pub col5: Peri<'static, PIN_32>,
    pub col6: Peri<'static, PIN_33>,
    pub col7: Peri<'static, PIN_34>,
    pub col8: Peri<'static, PIN_35>,
    pub col9: Peri<'static, PIN_36>,
    pub enc_center_a: Peri<'static, PIN_37>,
    pub i2c_sda: Peri<'static, PIN_38>,
    pub i2c_scl: Peri<'static, PIN_39>,
    pub enc_center_b: Peri<'static, PIN_40>,
    pub led_data: Peri<'static, PIN_41>,
    pub led_en: Peri<'static, PIN_42>,
    pub tb_cs: Peri<'static, PIN_43>,
    pub tb_motion: Peri<'static, PIN_44>,
    pub tb_sdio: Peri<'static, PIN_45>,
    pub tb_sclk: Peri<'static, PIN_46>,
}
