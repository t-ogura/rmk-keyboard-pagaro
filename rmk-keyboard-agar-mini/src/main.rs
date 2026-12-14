//! Agar Mini compatible keyboard, wired MCU board: Pimoroni PGA2350 (RP2350B).
//!
//! NOTHING HERE HAS RUN ON HARDWARE YET. "Builds" is all that is verified.

#![no_main]
#![no_std]

#[macro_use]
mod fmt;

#[cfg(feature = "bench")]
mod bench;
#[cfg(feature = "_display")]
mod display;
mod keymap;
mod led;
#[cfg(feature = "_ui")]
mod paced_matrix;
mod pins;
mod pointing_mode;
#[cfg(feature = "_ui")]
mod screen_state;
#[cfg(feature = "display-ui-lab")]
mod settings;
mod trackball;
#[cfg(feature = "usb-log")]
mod usb_log;
mod vial;
mod wpm;

#[cfg(feature = "swd-log")]
use defmt_rtt as _;
use embassy_executor::Spawner;
use embassy_rp::block::ImageDef;
use embassy_rp::flash::Flash;
use embassy_rp::gpio::{Flex, Input, Level, Output, Pull};
use embassy_rp::mode::Async;
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, DMA_CH2, PIO1, PIO2, USB};
use embassy_rp::pio::Pio;
use embassy_rp::pio_programs::ws2812::{PioWs2812, PioWs2812Program};
use embassy_rp::usb::{Driver, InterruptHandler};
use embassy_rp::{bind_interrupts, dma};
#[cfg(not(feature = "_ui"))]
use keymap::{COL, ROW};
#[cfg(feature = "swd-log")]
use panic_probe as _;
use rmk::config::{BehaviorConfig, DeviceConfig, PositionalConfig, RmkConfig, StorageConfig, VialConfig};
#[cfg(not(feature = "_ui"))]
use rmk::debounce::default_debouncer::DefaultDebouncer;
use rmk::host::HostService;
use rmk::input_device::paw3222::{BitBangSpiBus, Paw3222, Paw3222Config};
use rmk::input_device::pointing::{PointingDevice, PointingProcessor, PointingProcessorConfig};
use rmk::input_device::rotary_encoder::{ResolutionPhase, RotaryEncoder};
use rmk::keyboard::Keyboard;
#[cfg(not(feature = "_ui"))]
use rmk::matrix::Matrix;
use rmk::processor::builtin::wpm::WpmProcessor;
use rmk::usb::UsbTransport;
use rmk::{KeymapData, initialize_keymap_and_storage, run_all};
use trackball::{SdioPin, SlowClock};
use vial::{VIAL_KEYBOARD_DEF, VIAL_KEYBOARD_ID};

#[cfg(not(feature = "_display"))]
bind_interrupts!(pub struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
    // CH0: flash (RMK storage). CH1: key LEDs. CH2: trackball LED.
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>, dma::InterruptHandler<DMA_CH1>, dma::InterruptHandler<DMA_CH2>;
    PIO1_IRQ_0 => embassy_rp::pio::InterruptHandler<PIO1>;
    PIO2_IRQ_0 => embassy_rp::pio::InterruptHandler<PIO2>;
});

// With the display: DMA channel 3, PIO0 and I2C1 as well. Their drivers
// are created on core 1, which is where these interrupts then run.
#[cfg(feature = "_display")]
bind_interrupts!(pub struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>, dma::InterruptHandler<DMA_CH1>, dma::InterruptHandler<DMA_CH2>,
        dma::InterruptHandler<embassy_rp::peripherals::DMA_CH3>;
    PIO0_IRQ_0 => embassy_rp::pio::InterruptHandler<embassy_rp::peripherals::PIO0>;
    PIO1_IRQ_0 => embassy_rp::pio::InterruptHandler<PIO1>;
    PIO2_IRQ_0 => embassy_rp::pio::InterruptHandler<PIO2>;
    I2C1_IRQ => embassy_rp::i2c::InterruptHandler<embassy_rp::peripherals::I2C1>;
});

#[unsafe(link_section = ".start_block")]
#[used]
pub static IMAGE_DEF: ImageDef = ImageDef::secure_exe();

#[unsafe(link_section = ".bi_entries")]
#[used]
pub static PICOTOOL_ENTRIES: [embassy_rp::binary_info::EntryAddr; 4] = [
    embassy_rp::binary_info::rp_program_name!(c"Pagaro (RMK)"),
    embassy_rp::binary_info::rp_program_description!(c"Pagaro, an Agar Mini compatible keyboard: wired MCU board (PGA2350)"),
    embassy_rp::binary_info::rp_cargo_version!(),
    embassy_rp::binary_info::rp_program_build_attribute!(),
];

/// PGA2350: 16 MB of flash. RMK's storage takes the last two 4 KiB sectors
/// (memory.x keeps the program out of the last 64 KiB).
const FLASH_SIZE: usize = 16 * 1024 * 1024;

/// A matrix output that is ACTIVE LOW at the pin, and a matrix input that
/// reads "pressed" when the pin is LOW.
///
/// RMK's `Matrix` drives a line high to select it and takes a high input as a
/// pressed key. This board is the other way round (hardware data: diode anode
/// on COL, cathode on ROW; the selected ROW is driven low, COLs are pulled
/// up), so both directions are inverted in the RP2350's pad logic. RMK then
/// sees its usual polarity, and no internal pull-down is used anywhere
/// (erratum RP2350-E9).
fn matrix_row<'d>(pin: embassy_rp::Peri<'d, impl embassy_rp::gpio::Pin>) -> Output<'d> {
    // `Level::High` before the inversion is switched on = high at the pin;
    // after `set_inversion(true)` the logical level is set to "not selected",
    // which is again high at the pin. The row is never driven low here.
    let mut out = Output::new(pin, Level::High);
    out.set_inversion(true);
    out.set_low();
    out
}

fn matrix_col<'d>(pin: embassy_rp::Peri<'d, impl embassy_rp::gpio::Pin>) -> Input<'d> {
    let mut input = Input::new(pin, Pull::Up);
    input.set_inversion(true);
    input
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    #[cfg(feature = "bench")]
    spawner.spawn(bench::run().unwrap());
    #[cfg(feature = "bench")]
    spawner.spawn(bench::park_task().unwrap());
    // `usb-log`: nothing is listening yet, so this line is lost; the boot
    // report below repeats it once the USB logger is up.
    info!("Agar Mini start");
    #[cfg(feature = "usb-log")]
    let previous_stop = usb_log::take_previous_stop();
    // Whether the previous run ended in a panic / HardFault: the status LED
    // then flashes for this whole run (usb_log::stop_alarm).
    #[cfg(feature = "usb-log")]
    let stop_flag = usb_log::take_stop_flag();
    let p = embassy_rp::init(Default::default());
    let pins = pins::take_pins!(p);

    // ---- Safe states first -------------------------------------------------
    // OLED regulator off (the board also pulls this down), key LED switch
    // off, and LED data held low while the LED rail is off: the level shifter
    // on the main board has no guarantee against being driven while unpowered
    // (blockers N-10).
    let led_en = Output::new(pins.led_en, Level::Low);
    // Status LED D2: lit while the board starts up, off once it runs. Made
    // an output this early so that the stop handler (usb_log.rs) can light
    // it for a stop at any later point, on either core.
    let mut status_led = Output::new(pins.status_led, Level::High);
    // The panel pins (QSPI, LCD_RST, LCD_TE, AVDD_EN, TP_INT, TP_RST) are left
    // untouched = inputs: nothing is driven into the unpowered panel. AVDD_EN
    // in particular has no confirmed polarity yet.
    #[cfg(not(feature = "_display"))]
    let _oled_pwr_en = Output::new(pins.oled_pwr_en, Level::Low);

    // ---- PSRAM (features `psram-probe`, `display-ui-lab`) -------------------
    // 8 MB APS6404L-class PSRAM on QMI CS1 = GP47 (`PSRAM_CS`, never a GPIO).
    // `psram-probe` only checks that it answers. `display-ui-lab` puts the
    // screen's frame buffer and heap in it, and so RELIES on its contents
    // surviving RMK's flash writes: the embassy-rp this builds against (git
    // rev 12b84e3, pinned in Cargo.toml) includes embassy PR #6006, which
    // restores the PSRAM's QMI settings after a flash erase / program. None
    // of this has been tried on hardware.
    #[cfg(any(feature = "psram-probe", feature = "display-ui-lab"))]
    let psram = match embassy_rp::psram::Psram::new(
        embassy_rp::qmi_cs1::QmiCs1::new(p.QMI_CS1, p.PIN_47),
        embassy_rp::psram::Config::aps6404l(),
    ) {
        Ok(psram) => {
            info!("PSRAM: {} bytes at {:#010x}", psram.size(), psram.base_address() as usize);
            Some(psram)
        }
        Err(_) => {
            warn!("PSRAM: not found");
            None
        }
    };
    // Kept for the life of `main` (never returns); `psram-probe` only logs.
    #[cfg(any(feature = "psram-probe", feature = "display-ui-lab"))]
    let _ = &psram;

    // `usb-log`: what happened before the USB logger existed, said again later.
    #[cfg(feature = "usb-log")]
    {
        #[cfg(any(feature = "psram-probe", feature = "display-ui-lab"))]
        let psram_report = match &psram {
            Some(psram) => usb_log::PsramReport::Found {
                size: psram.size(),
                base: psram.base_address() as usize,
            },
            None => usb_log::PsramReport::NotFound,
        };
        #[cfg(not(any(feature = "psram-probe", feature = "display-ui-lab")))]
        let psram_report = usb_log::PsramReport::NotProbed;
        spawner.spawn(usb_log::boot_report(previous_stop, stop_flag, psram_report).unwrap());
    }

    #[cfg(feature = "_display")]
    display::start_on_core1(
        p.CORE1,
        display::DisplayResources {
            pio: p.PIO0,
            dma: p.DMA_CH3,
            i2c: p.I2C1,
            oled_pwr_en: pins.oled_pwr_en,
            qspi_d0: pins.qspi_d0,
            qspi_d1: pins.qspi_d1,
            qspi_d2: pins.qspi_d2,
            qspi_d3: pins.qspi_d3,
            qspi_clk: pins.qspi_clk,
            qspi_cs: pins.qspi_cs,
            lcd_rst: pins.lcd_rst,
            lcd_te: pins.lcd_te,
            avdd_en: pins.avdd_en,
            tp_int: pins.tp_int,
            tp_rst: pins.tp_rst,
            i2c_sda: pins.i2c_sda,
            i2c_scl: pins.i2c_scl,
            #[cfg(feature = "display-ui-lab")]
            psram: psram.as_ref().map(|psram| display::PsramRegion {
                base: psram.base_address() as usize,
                size: psram.size(),
            }),
        },
    );

    // ---- LEDs --------------------------------------------------------------
    // Building the driver hands the data pin to the PIO program, which holds
    // it low until a frame is written; the task switches the rail on first.
    {
        let Pio { mut common, sm0, .. } = Pio::new(p.PIO1, Irqs);
        let program = PioWs2812Program::new(&mut common);
        let key_leds = PioWs2812::new(&mut common, sm0, pins.led_data, p.DMA_CH1, Irqs, &program);
        spawner.spawn(led::key_led_task(key_leds, led_en).unwrap());
    }
    {
        let Pio { mut common, sm0, .. } = Pio::new(p.PIO2, Irqs);
        let program = PioWs2812Program::new(&mut common);
        let tb_led = PioWs2812::new(&mut common, sm0, pins.tb_led_data, p.DMA_CH2, Irqs, &program);
        spawner.spawn(led::trackball_led_task(tb_led).unwrap());
    }
    // The ui-lab screen's settings: read from storage and written back.
    #[cfg(feature = "display-ui-lab")]
    spawner.spawn(settings::task().unwrap());

    // ---- USB ---------------------------------------------------------------
    let driver = Driver::new(p.USB, Irqs);

    // ---- Matrix: 4 rows driven, 10 columns read ----------------------------
    let row_pins = [
        matrix_row(pins.row0),
        matrix_row(pins.row1),
        matrix_row(pins.row2),
        matrix_row(pins.row3),
    ];
    let col_pins = [
        matrix_col(pins.col0),
        matrix_col(pins.col1),
        matrix_col(pins.col2),
        matrix_col(pins.col3),
        matrix_col(pins.col4),
        matrix_col(pins.col5),
        matrix_col(pins.col6),
        matrix_col(pins.col7),
        matrix_col(pins.col8),
        matrix_col(pins.col9),
    ];

    // ---- Storage (keymap, Vial edits) in the internal flash ----------------
    let flash = Flash::<Async, FLASH_SIZE>::new(p.FLASH, p.DMA_CH0, Irqs);

    let keyboard_device_config = DeviceConfig {
        // PLACEHOLDER ids, the same as the Aerogu34 firmware's. To be
        // replaced by ids of this project's own (pid.codes, handoff N-109);
        // vial.json has to carry the same two numbers.
        vid: 0x4f47,
        pid: 0xa9a2,
        manufacturer: "t-ogura",
        product_name: "Pagaro",
        ..DeviceConfig::default()
    };

    // Vial asks for these keys to be held before it unlocks "dangerous"
    // features: top-left and top-right.
    let vial_config = VialConfig::new(VIAL_KEYBOARD_ID, VIAL_KEYBOARD_DEF, &[(0, 0), (0, 9)]);

    let rmk_config = RmkConfig {
        device_config: keyboard_device_config,
        vial_config,
        ..Default::default()
    };

    let mut keymap_data = KeymapData::new_with_encoder(keymap::get_default_keymap(), keymap::get_default_encoder_map());
    let mut behavior_config = BehaviorConfig::default();
    configure_behavior(&mut behavior_config);
    let storage_config = StorageConfig::default();
    let per_key_config = PositionalConfig::default();
    let (keymap, mut storage) = initialize_keymap_and_storage(
        &mut keymap_data,
        flash,
        &storage_config,
        &mut behavior_config,
        &per_key_config,
    )
    .await;

    // The last parameter is COL2ROW: false = the ROW pins are the outputs.
    #[cfg(not(feature = "_ui"))]
    let mut matrix = Matrix::<_, _, _, ROW, COL, false>::new(row_pins, col_pins, DefaultDebouncer::new());
    let mut keyboard = Keyboard::new(&keymap);
    let host_service = HostService::new(&keymap, &rmk_config);

    // ---- Encoders: A / B to GND through the switch, so pulled up ----------
    // Alps EC11E09244AQ. 2 quadrature edges per click assumes 9 pulses and 18
    // detents per turn -- TO CONFIRM against the Alps datasheet / the part.
    const ENCODER_EDGES_PER_DETENT: u8 = 2;
    #[cfg_attr(feature = "_ui", allow(unused_mut))]
    let mut encoder_left = RotaryEncoder::with_phase(
        Input::new(pins.enc_left_a, Pull::Up),
        Input::new(pins.enc_left_b, Pull::Up),
        ResolutionPhase::new(ENCODER_EDGES_PER_DETENT, false),
        0,
    );
    #[cfg_attr(feature = "_ui", allow(unused_mut))]
    let mut encoder_center = RotaryEncoder::with_phase(
        Input::new(pins.enc_center_a, Pull::Up),
        Input::new(pins.enc_center_b, Pull::Up),
        ResolutionPhase::new(ENCODER_EDGES_PER_DETENT, false),
        1,
    );

    // With a screen: the matrix and the encoders, all looked at once a
    // millisecond, in a task of their own, so that core 0 sleeps in between
    // (paced_matrix.rs says why that matters).
    #[cfg(feature = "_ui")]
    spawner.spawn(
        paced_matrix::task(paced_matrix::PacedMatrix::new(row_pins, col_pins), encoder_left, encoder_center).unwrap(),
    );

    // ---- Trackball: PAW3222 on a bit-banged single-wire bus ----------------
    let trackball_bus = BitBangSpiBus::new(
        SlowClock::new(Output::new(pins.tb_sclk, Level::High)),
        SdioPin::new(Flex::new(pins.tb_sdio)),
    );
    let trackball_cs = Output::new(pins.tb_cs, Level::High);
    // MOTION is active low, open to the sensor's level otherwise.
    let trackball_motion = Input::new(pins.tb_motion, Pull::Up);
    let trackball_config = Paw3222Config {
        // No inversion at the sensor; the quarter turn is corrected in the
        // processor below.
        res_cpi: 800,
        ..Default::default()
    };
    let mut trackball = PointingDevice::<Paw3222<_, _, _>>::with_report_hz(
        0,
        trackball_bus,
        trackball_cs,
        Some(trackball_motion),
        trackball_config,
        125,
    );
    // The sensor sits a quarter turn from the Aerogu34's mounting. Measured on
    // the board 2026-12-06 with no correction: ball rolled up -> pointer left.
    // Taken as a pure rotation (ball right -> pointer up; that axis was not
    // reported), the correction is x' = -y, y' = x. The processor inverts
    // first and swaps second, so: invert Y, then swap.
    // Done here and not in the sensor's MOUSE_OPTION register because the
    // order of its swap and invert bits has not been checked. Consequence:
    // what reads the raw PointingEvent (screen_state.rs, the ribbon on the
    // screen) still sees the uncorrected axes.
    let trackball_processor_config = PointingProcessorConfig {
        invert_y: true,
        swap_xy: true,
        ..Default::default()
    };
    let mut trackball_processor = PointingProcessor::new(&keymap, trackball_processor_config);
    // Raises the mouse layer while the ball moves (configure_behavior).
    let mut auto_mouse_layer = rmk::AutoMouseLayerRunner::new(&keymap);
    // The ball scrolls while the scroll layer is held; the trackball's User keys.
    let mut pointing_mode = pointing_mode::PointingModeController::new();

    let mut usb_transport = UsbTransport::new(driver, rmk_config.device_config).with_host_service(&host_service);
    let mut wpm_processor = WpmProcessor::new();

    status_led.set_low();
    // After a stop the LED flashes for this whole run; otherwise it stays
    // off (and `status_led` stays here, keeping the pin an output for the
    // stop handler).
    #[cfg(feature = "usb-log")]
    if stop_flag {
        spawner.spawn(usb_log::stop_alarm(status_led).unwrap());
    }
    #[cfg(feature = "stop-test")]
    if !stop_flag {
        spawner.spawn(usb_log::stop_test().unwrap());
    }

    #[cfg(not(feature = "_ui"))]
    run_all!(
        matrix,
        encoder_left,
        encoder_center,
        trackball,
        trackball_processor,
        auto_mouse_layer,
        pointing_mode,
        storage,
        usb_transport,
        wpm_processor,
        keyboard
    )
    .await;

    // The same, plus the processor that copies layer / lock / WPM changes to
    // where the screen on core 1 reads them.
    #[cfg(feature = "_ui")]
    {
        let mut screen_state = screen_state::ScreenState::new();
        run_all!(
            trackball,
            trackball_processor,
            auto_mouse_layer,
            pointing_mode,
            storage,
            usb_transport,
            wpm_processor,
            screen_state,
            keyboard
        )
        .await;
    }
}

/// Tap-hold timing, combos and the auto mouse layer: the Aerogu34 settings
/// (`[behavior.*]` in its keyboard.toml), written out by hand because this
/// chip has no keyboard.toml support. The thumbs differ: they share the
/// home row's timing, so that Vial's settings reach every tap-hold key.
fn configure_behavior(behavior: &mut BehaviorConfig) {
    use embassy_time::Duration;
    use keymap::{KEY_C, KEY_COMMA, KEY_D, KEY_DOT, KEY_F, KEY_S, KEY_SLASH, KEY_X, KEY_Z};
    use rmk::config::AutoMouseLayerConfig;
    use rmk::keyboard::combo::Combo;
    use rmk::types::combo::Combo as ComboConfig;
    use rmk::types::keycode::{HidKeyCode, KeyCode};
    use rmk::types::modifier::ModifierCombination;
    use rmk::types::morse::{MorseMode, MorseProfile};
    use rmk::{k, wm};

    // Every tap-hold key of the default keymap uses the default profile, the
    // one Vial's QMK Settings change (tapping term, permissive hold, hold on
    // other key press, quick tap term): permissive hold (ZMK "balanced"),
    // 300 ms. To give a key a judgement of its own, push a profile here and
    // write the key with `mtp!` / `ltp!` and its index; Vial keeps that
    // profile when the key is rebound there.
    let permissive = MorseProfile::new(None, Some(MorseMode::PermissiveHold), Some(300), Some(300));
    behavior.morse.enable_flow_tap = false;
    behavior.morse.default_profile = permissive;
    behavior.morse.profiles.clear();

    behavior.combo.timeout = Duration::from_millis(50);
    let combos = [
        // S+D -> Tab (base layer only), D+F -> Shift+Tab
        ComboConfig::new([KEY_S, KEY_D], k!(Tab), Some(0)),
        ComboConfig::new([KEY_D, KEY_F], wm!(Tab, ModifierCombination::LSHIFT), None),
        // Z+X -> Gui, Z+C -> Alt; /+. -> Gui, /+, -> Alt
        ComboConfig::new([KEY_Z, KEY_X], k!(LGui), None),
        ComboConfig::new([KEY_Z, KEY_C], k!(LAlt), None),
        ComboConfig::new([KEY_SLASH, KEY_DOT], k!(RGui), None),
        ComboConfig::new([KEY_SLASH, KEY_COMMA], k!(RAlt), None),
    ];
    for (slot, combo) in behavior.combo.combos.iter_mut().zip(combos) {
        *slot = Some(Combo::new(combo));
    }

    // Move the ball: mouse layer, dropped 1 s after the motion stops, or at
    // once by a key that is no mouse key (user, 2026-12-07; the Aerogu34
    // has only the timeout). Not while the scroll layer is held. On / off
    // and the wait: the screen's Trackball sheet, Auto tab; the layer and
    // the scroll layer: its Display sheet, Layers tab (ui_lab.rs). These
    // are the keymap's, for a firmware without that screen.
    const EXCLUDE: &[u8] = &[keymap::LAYER_SCROLL];
    // The list's size is fixed at build time by rmk-constants.toml
    // (`[rmk] max_auto_mouse_layers`); with no room the push below would
    // fail, and the board would simply have no mouse layer.
    const _: () = assert!(rmk::types::constants::MAX_AUTO_MOUSE_LAYERS >= 1);
    // Keys that do NOT drop the layer besides the mouse keys: the
    // modifiers, so that Ctrl / Shift / Alt / Gui + click still work (my
    // choice; the request said "any key that is no mouse key"). This
    // covers the hold side of the home-row keys as well; their tap drops
    // the layer like any letter. A held layer key alone does not drop it
    // (RMK cannot classify it); the next key pressed on that layer does.
    const KEEP: &[KeyCode] = &[
        KeyCode::Hid(HidKeyCode::LCtrl),
        KeyCode::Hid(HidKeyCode::LShift),
        KeyCode::Hid(HidKeyCode::LAlt),
        KeyCode::Hid(HidKeyCode::LGui),
        KeyCode::Hid(HidKeyCode::RCtrl),
        KeyCode::Hid(HidKeyCode::RShift),
        KeyCode::Hid(HidKeyCode::RAlt),
        KeyCode::Hid(HidKeyCode::RGui),
    ];
    // Key actions go to two subscribers: this runner (it panics at start-up
    // without a slot) and the trackball's User keys (pointing_mode.rs);
    // rmk-constants.toml, `[event.action]`.
    const _: () = assert!(rmk::types::constants::ACTION_EVENT_SUB_SIZE >= 2);
    let _ = behavior.auto_mouse_layer.push(
        AutoMouseLayerConfig::new(Some(0), keymap::LAYER_MOUSE, Duration::from_millis(1000), 1)
            .with_exclude_layers(EXCLUDE)
            .with_deactivate_on_key(KEEP),
    );
}
