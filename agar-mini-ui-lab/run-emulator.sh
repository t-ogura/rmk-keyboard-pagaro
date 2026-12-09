#!/bin/bash
# The screen emulator (examples/emulator.rs), shown in a browser.
#   run-emulator.sh own [--open]    ribbon drawn by src/ribbon.rs  (http://localhost:4827/)
#   run-emulator.sh path [--open]   the screen's own ribbon        (http://localhost:4828/)
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")" || exit 1
kind=$1; shift
case "$kind" in
  own)  exec cargo run --offline --release --features own-ribbon --example emulator -- "$@" ;;
  path) exec cargo run --offline --release --example emulator -- "$@" ;;
  *)    echo "usage: $0 own|path [--open]"; exit 2 ;;
esac
