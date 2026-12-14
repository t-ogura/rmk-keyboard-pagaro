//! Default keymap. Everything here can be changed from Vial afterwards; this
//! is only what a freshly flashed board types.
//!
//! Matrix positions follow data/matrix_4x10_frozen_v1.csv:
//!   (3,1) = left encoder push, (3,4) = centre encoder push,
//!   (3,7) and (3,8) = no switch (trackball).
//! Physical arrangement (hardware scripts/gen_main_pcb.py, mirrored in
//! vial.json): rows 0..2 are 13U wide, five 1U keys, a 3U gap for the MCU
//! board, five 1U keys. Row 3 is 10.5U wide and starts 1.25U in: (3,0) is
//! 1.75U, (3,1)..(3,6) are 1U, then the 1.75U trackball cell, then (3,9) 1U.
//!
//! Rows 0..2 and the four thumb keys are the Aerogu34 keymap
//! (~/workspace/aerogu34/rmk-keyboard-aerogu34/keyboard.toml), layer for
//! layer, read in physical order left to right (the Aerogu34 matrix numbers
//! its left half from the inside; this board does not). Its thumb keys sit on
//! (3,2) (3,3) | (3,5) (3,6) here. Differences, on purpose:
//!   - (3,0) left end: Left Shift (provisional);
//!   - (3,9) right end: hold for layer 5, kept for LED settings (empty so far);
//!   - (3,1) / (3,4) encoder pushes: the Aerogu34 has no such keys;
//!   - scroll layer, top-left five keys: Bluetooth profile keys on the
//!     Aerogu34. Here Q W E R send F21..F24, which a kb_bridge with the
//!     host-keys patch takes as "switch to host 1..4" and does not pass on
//!     (handoff docs/kb_bridge_host_keys_design.md, blockers N-113); wired
//!     straight to a PC they are plain F21..F24. The fifth key stays empty
//!     (the kb_bridge has four hosts), and the two combos are left out.
//! The OS is expected to be set to a JIS keyboard, as with the Aerogu34.

use rmk::types::action::{EncoderAction, KeyAction};
use rmk::types::modifier::ModifierCombination as M;
use rmk::{a, encoder, k, layer, lt, mo, mt, shifted, wm};

pub(crate) const COL: usize = 10;
pub(crate) const ROW: usize = 4;
pub(crate) const NUM_LAYER: usize = 8;
/// 0 = left (GP1 / GP0), 1 = centre (GP37 / GP40).
pub(crate) const NUM_ENCODER: usize = 2;

/// Layers by what they are for, at first: the screen's Layers tab can give
/// both roles to other layers (pointing_mode.rs). The keys below that bring
/// layer 3 up stay as they are; Vial changes them.
pub(crate) const LAYER_SCROLL: u8 = 3;
pub(crate) const LAYER_MOUSE: u8 = 4;

const T: KeyAction = a!(Transparent);
const N: KeyAction = a!(No);

// Keys the combos refer to: a combo matches on the key action, so the keymap
// and the combo table must use the very same value.
//
// Every tap-hold key (`mt!`, `lt!`) uses the default profile, which Vial's
// QMK Settings change (main.rs `configure_behavior`).
pub(crate) const KEY_S: KeyAction = k!(S);
pub(crate) const KEY_D: KeyAction = lt!(3, D);
pub(crate) const KEY_F: KeyAction = k!(F);
pub(crate) const KEY_Z: KeyAction = mt!(Z, M::LSHIFT);
pub(crate) const KEY_X: KeyAction = mt!(X, M::LGUI);
pub(crate) const KEY_C: KeyAction = mt!(C, M::LALT);
pub(crate) const KEY_COMMA: KeyAction = mt!(Comma, M::RALT);
pub(crate) const KEY_DOT: KeyAction = mt!(Dot, M::RGUI);
pub(crate) const KEY_SLASH: KeyAction = mt!(Slash, M::RSHIFT);

// JIS symbols as the US keycodes that produce them (Aerogu34 `[aliases]`).
const JP_COLON: KeyAction = k!(Quote);
const JP_LPAREN: KeyAction = shifted!(Kc8);
const JP_RPAREN: KeyAction = shifted!(Kc9);
const JP_LBRACKET: KeyAction = k!(RightBracket);
const JP_RBRACKET: KeyAction = k!(Backslash);
const JP_UNDER: KeyAction = shifted!(International1);
const JP_YEN: KeyAction = k!(International3);
const JP_AT: KeyAction = k!(LeftBracket);
const JP_PLUS: KeyAction = shifted!(Semicolon);
const EXCL: KeyAction = shifted!(Kc1);
const QMARK: KeyAction = shifted!(Slash);

const GUI_CTRL: M = M::LGUI.with_left_ctrl(true);

#[rustfmt::skip]
pub const fn get_default_keymap() -> [[[KeyAction; COL]; ROW]; NUM_LAYER] {
    [
        // 0 base
        layer!([
            [k!(Q), k!(W), k!(E), k!(R), k!(T), k!(Y), k!(U), k!(I), k!(O), k!(P)],
            [mt!(A, M::LCTRL), KEY_S, KEY_D, KEY_F, k!(G), k!(H), k!(J), lt!(3, K), k!(L), mt!(Minus, M::RCTRL)],
            [KEY_Z, KEY_X, KEY_C, k!(V), k!(B), k!(N), k!(M), KEY_COMMA, KEY_DOT, KEY_SLASH],
            [k!(LShift), k!(AudioMute), lt!(1, Space), lt!(3, Grave), k!(MouseBtn3), k!(Backspace), lt!(2, Enter), N, N, mo!(5)]
        ]),
        // 1 function
        layer!([
            [k!(F1), k!(F2), k!(F3), k!(F4), k!(F5), k!(F6), k!(F7), k!(F8), k!(F9), k!(F10)],
            [JP_COLON, EXCL, k!(Slash), JP_LPAREN, JP_LBRACKET, JP_UNDER, k!(MouseBtn1), k!(Up), k!(MouseBtn2), k!(F11)],
            [k!(Semicolon), QMARK, JP_YEN, JP_RPAREN, JP_RBRACKET, JP_AT, k!(Left), k!(Down), k!(Right), k!(F12)],
            [T, T, T, T, T, T, T, N, N, T]
        ]),
        // 2 num
        layer!([
            [k!(Tab), k!(Kc7), k!(Kc8), k!(Kc9), k!(Minus), k!(RightBracket), T, k!(MouseBtn3), T, k!(Escape)],
            [k!(Dot), k!(Kc4), k!(Kc5), k!(Kc6), JP_PLUS, shifted!(Kc0), k!(MouseBtn1), k!(Up), k!(MouseBtn2), shifted!(Semicolon)],
            [k!(Kc0), k!(Kc1), k!(Kc2), k!(Kc3), k!(Equal), shifted!(RightBracket), k!(Left), k!(Down), k!(Right), k!(Slash)],
            [T, T, k!(Escape), k!(Delete), T, k!(Language1), T, N, N, T]
        ]),
        // 3 scroll
        layer!([
            [k!(F21), k!(F22), k!(F23), k!(F24), T, wm!(Left, GUI_CTRL), wm!(Tab, M::LGUI), k!(MouseBtn3), T, wm!(Right, GUI_CTRL)],
            [T, T, T, T, T, k!(MouseBtn4), k!(MouseBtn1), k!(Up), k!(MouseBtn2), k!(MouseBtn5)],
            [T, T, T, T, T, T, k!(Left), k!(Down), k!(Right), T],
            [T, T, T, T, T, T, T, N, N, T]
        ]),
        // 4 mouse: raised by the trackball (auto mouse layer, main.rs)
        layer!([
            [T, T, T, T, T, T, T, k!(MouseBtn3), T, T],
            [T, T, T, T, T, T, k!(MouseBtn1), T, k!(MouseBtn2), T],
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, N, N, T]
        ]),
        // 5 LED settings: held from (3,9). The keys do nothing here yet; the
        // encoders set the LEDs through the screen (see the encoder map).
        layer!([
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, N, N, T]
        ]),
        // 6, 7 spare (the layer count is fixed at build time)
        layer!([
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, N, N, T]
        ]),
        layer!([
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, T, T, T],
            [T, T, T, T, T, T, T, N, N, T]
        ]),
    ]
}

/// The layer on which the encoders belong to the keyboard itself.
pub(crate) const LAYER_LED: usize = 5;

/// `encoder!(clockwise, counter-clockwise)` per encoder: left = volume,
/// centre = wheel. What an encoder sends to the computer is decided here and
/// in Vial, nowhere else; the screen only watches.
const ENCODERS: [EncoderAction; NUM_ENCODER] = [
    encoder!(k!(KbVolumeUp), k!(KbVolumeDown)),
    encoder!(k!(MouseWheelDown), k!(MouseWheelUp)),
];

/// On the LED settings layer the encoders send nothing: there the screen
/// takes their turns for the LEDs (left = speed, centre = brightness). With
/// a firmware that has no screen they simply do nothing on that layer.
const ENCODERS_FREE: [EncoderAction; NUM_ENCODER] = [encoder!(N, N), encoder!(N, N)];

pub const fn get_default_encoder_map() -> [[EncoderAction; NUM_ENCODER]; NUM_LAYER] {
    let mut map = [ENCODERS; NUM_LAYER];
    map[LAYER_LED] = ENCODERS_FREE;
    map
}
