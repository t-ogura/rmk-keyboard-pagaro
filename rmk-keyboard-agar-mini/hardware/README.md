# Pin tables

Copies of the hardware's pin tables, for `tools/check_pins.py`, which
compares them with `src/pins.rs` before every build (`tools/uf2.sh`).

| File | What it is |
|---|---|
| `pga2350_gpio_frozen_v1.csv` | Which net each GPIO of the PGA2350 (RP2350B) carries |
| `interface_40pin_frozen_v1.csv` | The 40-pin connector between the MCU board and the main board |
| `interface_40pin_additions_v1.1.csv` | Nets added to that connector later |
| `matrix_4x10_frozen_v1.csv` | The key matrix: 4 rows x 10 columns, and the places without a switch |

These are the frozen v1 tables of the hardware design. Do not edit them
here: when the hardware changes, a new version replaces them, and
`src/pins.rs` is changed to match.
