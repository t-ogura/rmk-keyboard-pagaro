# rmk-keyboard-agar-mini

RMK firmware for Pagaro, an Agar Mini compatible keyboard: wired MCU board (Pimoroni PGA2350 = RP2350B).
How to write it and change it: the [README one folder up](../README.md) (Japanese).

`bash tools/uf2.sh [features]` builds one configuration into `out/pagaro-<features>.uf2`;
the everyday one is `bash tools/uf2.sh usb-log,quiet-log,display-ui-lab-ribbon`.
Bring-up on the real boards, stage by stage: [docs/bringup_procedure.md](docs/bringup_procedure.md);
early findings: [docs/feasibility_2026-11-21.md](docs/feasibility_2026-11-21.md) (both Japanese, partly out of date).

- Pin numbers live only in `src/pins.rs`; `tools/check_pins.py` compares them with the hardware's pin tables in `hardware/` before every build.
- RMK comes from the t-ogura fork at the commit in `Cargo.toml`. `RMK_PATH=/path/to/rmk/rmk bash tools/uf2.sh ...` builds against a local copy instead.
- `--features display-test` powers the AMOLED panel and runs a fill test on core 1.
- `--features psram-probe` logs the PSRAM size at boot.
- The key LEDs show the effect chosen on the screen (colours from `../agar-mini-led`); without a screen, its defaults. Every frame is scaled down to the LED rail's current budget in `src/led.rs`.
- The log goes to a debug probe (defmt, feature `swd-log`, default) or to a serial port on the keyboard's USB cable (`usb-log`; `tools/uf2.sh` then leaves out the default). Not both. See `src/usb_log.rs`. With `quiet-log` only warnings and errors are compiled in.
- With `usb-log`, the green status LED (D2) flashes twice every 2 s after the firmware stopped and restarted by itself; the log then tells why.
