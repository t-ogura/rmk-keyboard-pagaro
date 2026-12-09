#!/usr/bin/env python3
"""Compare src/pins.rs with the hardware's pin tables (CSV).

Usage:  python3 tools/check_pins.py [folder with the CSV files]

Without an argument it reads the copies in ../hardware/ (see the README
there). Read-only. Exit status 0 = identical, 1 = differences (printed).
"""
import csv
import re
import sys
from pathlib import Path

DEFAULT_DATA = Path(__file__).resolve().parent.parent / "hardware"
# Nets the firmware deliberately does not take as GPIO (see src/pins.rs).
NOT_IN_FIRMWARE = {"PSRAM_CS"} | {f"SPARE_GP{n}" for n in range(11, 18)}

here = Path(__file__).resolve().parent.parent
data = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_DATA
errors = []

# --- firmware side ---------------------------------------------------------
text = (here / "src" / "pins.rs").read_text(encoding="utf-8")
macro = {m[1].upper(): int(m[2]) for m in re.finditer(r"^\s*(\w+): \$p\.PIN_(\d+),", text, re.M)}
struct = {m[1].upper(): int(m[2]) for m in re.finditer(r"pub (\w+): Peri<'static, PIN_(\d+)>", text)}
if macro != struct:
    errors.append(f"pins.rs: take_pins! and struct Pins disagree: {sorted(set(macro.items()) ^ set(struct.items()))}")

# --- hardware side ---------------------------------------------------------
gpio = {}
with open(data / "pga2350_gpio_frozen_v1.csv", encoding="utf-8-sig", newline="") as f:
    for row in csv.DictReader(f):
        gpio[row["Net"]] = int(row["GPIO"].removeprefix("GP"))

if len(set(gpio.values())) != len(gpio):
    errors.append("GPIO CSV: one GPIO is assigned to two nets")

expected = {net: n for net, n in gpio.items() if net not in NOT_IN_FIRMWARE}
for net in sorted(set(expected) | set(macro)):
    a, b = expected.get(net), macro.get(net)
    if a != b:
        errors.append(f"{net}: CSV = {'GP%d' % a if a is not None else 'absent'}, pins.rs = {'GP%d' % b if b is not None else 'absent'}")

# The 40-pin interface must name the same GPIO for every net that crosses it.
def check_interface(path, net_col):
    with open(path, encoding="utf-8-sig", newline="") as f:
        for row in csv.DictReader(f):
            target = row["PGA2350_Target"]
            if not re.fullmatch(r"GP\d+", target):
                continue
            net = row[net_col]
            if gpio.get(net) != int(target[2:]):
                errors.append(f"{path.name}: {row['Connector']}.{row['Pin']} {net} -> {target}, GPIO CSV says {gpio.get(net)}")

check_interface(data / "interface_40pin_frozen_v1.csv", "Net")
check_interface(data / "interface_40pin_additions_v1.1.csv", "Net")

# Matrix size and the positions without a switch.
with open(data / "matrix_4x10_frozen_v1.csv", encoding="utf-8-sig", newline="") as f:
    cells = list(csv.DictReader(f))
rows = 1 + max(int(c["Row"]) for c in cells)
cols = 1 + max(int(c["Col"]) for c in cells)
keymap = (here / "src" / "keymap.rs").read_text(encoding="utf-8")
for name, value in (("ROW", rows), ("COL", cols)):
    m = re.search(rf"const {name}: usize = (\d+);", keymap)
    if not m or int(m[1]) != value:
        errors.append(f"keymap.rs: {name} is {m[1] if m else 'missing'}, matrix CSV has {value}")
for c in cells:
    if c["DiodeDirection"] not in ("DIODE_A_COL_K_ROW", ""):
        errors.append(f"matrix CSV: unexpected diode direction at {c['Row']},{c['Col']}")

if errors:
    print("MISMATCH")
    for e in errors:
        print(" -", e)
    sys.exit(1)
print(f"OK: {len(macro)} pins in src/pins.rs match the CSVs ({rows} x {cols} matrix); "
      f"not taken as GPIO: {', '.join(sorted(NOT_IN_FIRMWARE))}")
