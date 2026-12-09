#!/bin/bash
# Build one configuration and put its UF2 into out/.
#
#   bash tools/uf2.sh                        -> out/pagaro-default.uf2
#   bash tools/uf2.sh display-test           -> out/pagaro-display-test.uf2
#   bash tools/uf2.sh usb-log                -> out/pagaro-usb-log.uf2
#   bash tools/uf2.sh usb-log,psram-probe    -> out/pagaro-usb-log+psram-probe.uf2
#
# The everyday firmware (what the Releases carry):
#   bash tools/uf2.sh usb-log,quiet-log,display-ui-lab-ribbon
#
# Several features: comma-separated, no spaces. With `usb-log` the log goes to
# a serial port on the USB cable instead of the debug probe (src/usb_log.rs).
#
# RMK_PATH=/path/to/rmk/rmk builds against a local copy of RMK instead of the
# commit named in Cargo.toml (a `[patch]` given to cargo on the command line).
#
# The file name says which configuration it is, so that the wrong one is not
# dragged onto the board. Stages and what to expect: docs/bringup_procedure.md
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
features="$1"
name="${features:-default}"
name="${name//,/+}"

flags=()
[ -n "$features" ] && flags+=(--features "$features")
# usb-log replaces the default swd-log; the two exclude each other.
case ",$features," in *,usb-log,*) flags+=(--no-default-features) ;; esac

config=()
if [ -n "$RMK_PATH" ]; then
    [ -f "$RMK_PATH/Cargo.toml" ] || { echo "RMK_PATH=$RMK_PATH has no Cargo.toml" >&2; exit 1; }
    config+=(--config "patch.'https://github.com/t-ogura/rmk'.rmk.path='$(cd "$RMK_PATH" && pwd)'")
    echo "RMK from $RMK_PATH"
fi

python3 tools/check_pins.py
mkdir -p out
cargo build --release "${config[@]}" "${flags[@]}"
rust-objcopy -O ihex target/thumbv8m.main-none-eabihf/release/rmk-keyboard-agar-mini "out/pagaro-$name.hex"
cargo hex-to-uf2 --input-path "out/pagaro-$name.hex" --output-path "out/pagaro-$name.uf2" --family rp2350-arm-s
rm "out/pagaro-$name.hex"
ls -l "out/pagaro-$name.uf2"
