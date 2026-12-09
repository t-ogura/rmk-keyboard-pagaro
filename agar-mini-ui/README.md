# agar-mini-ui

Screen UI of the Agar Mini keyboard: Slint 1.19, software renderer, 480 x 480, `no_std`.
No hardware access; the firmware feeds it keyboard state and touch and receives pixel lines (`FrameSink`).

**Not run on hardware.** Verified on the PC only (2026-11-21): the screen renders through the same line-by-line path the firmware will use, an animation produces intermediate frames, a touch on the LED chip reaches the callback, and no frame is sent while nothing changes.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --target thumbv8m.main-none-eabihf      # the RP2350 build of the library
cargo run --release --example render -- /tmp/agar-ui          # draw on the PC ...
python3 tools/raw_to_png.py /tmp/agar-ui                      # ... and look at the frames
```

- The screen itself is `ui/main.slint`. Pictures of the current state: `docs/screens/`.
- Licence: Slint on a microcontroller is GPLv3 (or commercial), so firmware distributed with this crate linked in is GPLv3 as a whole.
- Not yet: linking into `rmk-keyboard-agar-mini` (heap, core 1 loop, CO5300 as `FrameSink`), partial updates, Japanese text (no Japanese font is embedded; the build uses DejaVu Sans from the build machine).
