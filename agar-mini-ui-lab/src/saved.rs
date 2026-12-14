//! The screen's settings as bytes, for the keyboard's storage: five slots of
//! at most 16 bytes each (RMK's `store_user_data`).
//!
//! Each slot starts with a version. A slot that is missing, too short or of
//! another version leaves its settings as they are; a value out of range is
//! pulled into range. So nothing read back can put the screen into a state
//! its own controls could not reach.

use crate::{EFFECT_MAX, LAYERS, LedLight, Settings, TINT_FROM_MAX, Zone, layer_roles_ok};

/// The most one slot may hold (RMK: `USER_DATA_MAX_SIZE`).
pub const SLOT_MAX: usize = 16;
/// 0: trackball and display, 1: the keys' light, 2: the side LEDs', 3: the
/// trackball's light, 4: the layers (2026-12-14; a board that never had it
/// keeps the defaults).
pub const SLOTS: usize = 5;

/// Slot 0. 2: the encoders' roles left the screen (2026-11-30). 3: scroll
/// speed, sideways scrolling and the mouse layer came (2026-12-12). 4: the
/// theme got a byte of its own, for more than two (2026-12-14).
const VERSION: u8 = 4;
/// Slot 0 before those: still read, so that an update keeps the rest.
/// In both the theme is bit 2 of the flags.
const VERSION_BEFORE_THEMES: u8 = 3;
const VERSION_BEFORE_SCROLL: u8 = 2;
/// Slot 1. 4: where the colour comes from came (2026-12-01).
const VERSION_KEYS: u8 = 4;
/// Slots 2 and 3. 2: the same.
const VERSION_ZONE: u8 = 2;
/// Slot 4: the scroll layer (or [`NO_LAYER`]), the mouse layer, then each
/// layer's name.
const VERSION_LAYERS: u8 = 1;
/// Slot 4's scroll layer when there is none.
const NO_LAYER: u8 = u8::MAX;

/// What goes to and comes from storage.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Stored {
    bytes: [[u8; SLOT_MAX]; SLOTS],
    lengths: [u8; SLOTS],
}

impl Stored {
    /// What slot `slot` holds; nothing for a slot nothing was stored in.
    pub fn slot(&self, slot: usize) -> &[u8] {
        match self.lengths.get(slot) {
            Some(&length) => &self.bytes[slot][..(length as usize).min(SLOT_MAX)],
            None => &[],
        }
    }

    /// What was read from a slot. Too long for a slot, or no such slot: ignored.
    pub fn set(&mut self, slot: usize, bytes: &[u8]) {
        if slot < SLOTS && bytes.len() <= SLOT_MAX {
            self.bytes[slot][..bytes.len()].copy_from_slice(bytes);
            self.lengths[slot] = bytes.len() as u8;
        }
    }

    /// From what was read: `None` for a slot nothing was ever stored in.
    pub fn from_slots(slots: [Option<&[u8]>; SLOTS]) -> Self {
        let mut stored = Self::default();
        for (slot, bytes) in slots.into_iter().enumerate() {
            if let Some(bytes) = bytes {
                stored.set(slot, bytes);
            }
        }
        stored
    }
}

fn zone_bytes(zone: &Zone) -> [u8; 11] {
    let l = zone.light;
    [VERSION_ZONE, zone.own as u8, l.effect, l.palette, l.rgb.0, l.rgb.1, l.rgb.2, l.brightness, l.speed, l.flow, l.tint_from]
}

fn zone_from(bytes: &[u8], zone: &mut Zone) {
    if let [VERSION_ZONE, own, effect, palette, r, g, b, brightness, speed, flow, tint_from] = *bytes {
        *zone = Zone {
            own: own != 0,
            light: LedLight {
                effect: effect.min(EFFECT_MAX),
                rgb: (r, g, b),
                tint_from: tint_from.min(TINT_FROM_MAX),
                brightness: brightness.min(100),
                speed: speed.min(100),
                palette: palette.min(5),
                flow: flow.min(3),
            },
        };
    }
}

pub fn encode(s: &Settings) -> Stored {
    let flags = s.scroll_ball as u8
        | (s.invert_y as u8) << 1
        | (s.pan as u8) << 3
        | (s.auto_mouse as u8) << 4;
    let (dim, off) = (s.dim_after_s.to_le_bytes(), s.off_after_s.to_le_bytes());
    let general = [
        VERSION,
        (s.cpi / 100) as u8,
        flags,
        s.screen_brightness,
        dim[0],
        dim[1],
        off[0],
        off[1],
        s.scroll_speed,
        s.auto_mouse_wait,
        s.theme,
    ];
    let keys = [
        VERSION_KEYS,
        s.led_effect,
        s.palette,
        s.led_rgb.0,
        s.led_rgb.1,
        s.led_rgb.2,
        s.led_brightness,
        s.led_speed,
        s.led_flow,
        s.led_tint_from,
    ];
    let mut layers = [0; 3 + LAYERS];
    layers[..3].copy_from_slice(&[VERSION_LAYERS, s.scroll_layer.unwrap_or(NO_LAYER), s.mouse_layer]);
    layers[3..].copy_from_slice(&s.layer_names);
    Stored::from_slots([
        Some(&general),
        Some(&keys),
        Some(&zone_bytes(&s.side)),
        Some(&zone_bytes(&s.ball)),
        Some(&layers),
    ])
}

/// `base` with whatever `stored` holds laid over it.
pub fn decode(stored: &Stored, base: Settings) -> Settings {
    let mut s = base;
    let general = match *stored.slot(0) {
        [VERSION, cpi, flags, screen, dim0, dim1, off0, off1, speed, wait, theme] => {
            s.pan = flags & 8 != 0;
            s.auto_mouse = flags & 16 != 0;
            s.scroll_speed = speed.clamp(1, 5);
            s.auto_mouse_wait = wait.min(4);
            // Past the last theme: `Ui::apply` takes the last.
            s.theme = theme;
            Some([cpi, flags, screen, dim0, dim1, off0, off1])
        }
        // Stored before those came: the rest still counts.
        [VERSION_BEFORE_THEMES, cpi, flags, screen, dim0, dim1, off0, off1, speed, wait] => {
            s.pan = flags & 8 != 0;
            s.auto_mouse = flags & 16 != 0;
            s.scroll_speed = speed.clamp(1, 5);
            s.auto_mouse_wait = wait.min(4);
            s.theme = (flags >> 2) & 1;
            Some([cpi, flags, screen, dim0, dim1, off0, off1])
        }
        [VERSION_BEFORE_SCROLL, cpi, flags, screen, dim0, dim1, off0, off1] => {
            s.theme = (flags >> 2) & 1;
            Some([cpi, flags, screen, dim0, dim1, off0, off1])
        }
        _ => None,
    };
    if let Some([cpi, flags, screen, dim0, dim1, off0, off1]) = general {
        s.cpi = (cpi as u16 * 100).clamp(200, 3200);
        s.scroll_ball = flags & 1 != 0;
        s.invert_y = flags & 2 != 0;
        s.screen_brightness = screen.clamp(5, 100);
        s.dim_after_s = u16::from_le_bytes([dim0, dim1]);
        s.off_after_s = u16::from_le_bytes([off0, off1]);
    }
    if let [VERSION_KEYS, effect, palette, r, g, b, brightness, speed, flow, tint_from] = *stored.slot(1) {
        s.led_effect = effect.min(EFFECT_MAX);
        s.led_tint_from = tint_from.min(TINT_FROM_MAX);
        s.palette = palette.min(5);
        s.led_rgb = (r, g, b);
        s.led_brightness = brightness.min(100);
        s.led_speed = speed.min(100);
        s.led_flow = flow.min(3);
    }
    zone_from(stored.slot(2), &mut s.side);
    zone_from(stored.slot(3), &mut s.ball);
    let layers = stored.slot(4);
    if layers.len() == 3 + LAYERS && layers[0] == VERSION_LAYERS {
        // Roles that could not have been chosen: those of `base` stay.
        let scroll = (layers[1] != NO_LAYER).then_some(layers[1]);
        if layer_roles_ok(scroll, layers[2]) {
            (s.scroll_layer, s.mouse_layer) = (scroll, layers[2]);
        }
        // Past the last name: `Ui::apply` takes the last.
        s.layer_names.copy_from_slice(&layers[3..]);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLLOWS: Zone = Zone {
        own: false,
        light: LedLight { effect: 0, rgb: (189, 124, 255), tint_from: 0, brightness: 70, speed: 45, palette: 0, flow: 0 },
    };

    fn defaults() -> Settings {
        Settings {
            cpi: 800,
            scroll_ball: false,
            invert_y: false,
            scroll_speed: 3,
            pan: true,
            auto_mouse: true,
            auto_mouse_wait: 2,
            scroll_layer: Some(3),
            mouse_layer: 4,
            layer_names: [0, 1, 2, 5, 6, 7, 15, 15],
            led_effect: 0,
            led_rgb: (189, 124, 255),
            led_tint_from: 0,
            led_brightness: 70,
            led_speed: 45,
            led_flow: 0,
            palette: 0,
            theme: 0,
            screen_brightness: 25,
            dim_after_s: 60,
            off_after_s: 600,
            side: FOLLOWS,
            ball: FOLLOWS,
        }
    }

    #[test]
    fn what_is_stored_comes_back() {
        let changed = Settings {
            cpi: 1600,
            scroll_ball: true,
            invert_y: true,
            scroll_speed: 5,
            pan: false,
            auto_mouse: false,
            auto_mouse_wait: 4,
            scroll_layer: None,
            mouse_layer: 7,
            layer_names: [15, 14, 13, 12, 11, 10, 9, 200],
            led_effect: 6,
            led_rgb: (1, 2, 3),
            led_tint_from: 2,
            led_brightness: 100,
            led_speed: 0,
            led_flow: 3,
            palette: 5,
            theme: 1,
            screen_brightness: 85,
            dim_after_s: 0,
            off_after_s: 1800,
            side: Zone { own: true, light: LedLight { effect: 7, rgb: (9, 8, 7), tint_from: 3, brightness: 20, speed: 100, palette: 3, flow: 2 } },
            ball: Zone { own: true, light: LedLight { effect: 4, rgb: (255, 0, 255), tint_from: 0, brightness: 0, speed: 1, palette: 4, flow: 1 } },
        };
        let stored = encode(&changed);
        assert!((0..SLOTS).all(|slot| !stored.slot(slot).is_empty() && stored.slot(slot).len() <= SLOT_MAX));
        assert_eq!(decode(&stored, defaults()), changed);
        assert_eq!(decode(&encode(&defaults()), changed), defaults());
    }

    #[test]
    fn the_layers_come_back_and_roles_that_could_not_be_chosen_do_not() {
        let moved = Settings { scroll_layer: Some(6), mouse_layer: 3, layer_names: [0, 8, 2, 4, 5, 7, 6, 15], ..defaults() };
        let stored = encode(&moved);
        assert_eq!(stored.slot(4).len(), 11);
        assert_eq!(decode(&stored, defaults()), moved);
        let none = Settings { scroll_layer: None, ..defaults() };
        assert_eq!(encode(&none).slot(4)[1], NO_LAYER);
        assert_eq!(decode(&encode(&none), defaults()), none);
        // Stored before the layers came: the defaults.
        let before = Stored::from_slots([Some(stored.slot(0)), None, None, None, None]);
        let s = decode(&before, defaults());
        assert_eq!((s.scroll_layer, s.mouse_layer, s.layer_names), (Some(3), 4, defaults().layer_names));
        // The base layer, the LED layer, one past the last, the same layer
        // twice: the roles stay as they were; the names still count.
        for (scroll, mouse) in [(3, 0), (5, 4), (3, 5), (8, 4), (3, 8), (4, 4), (0, 4), (NO_LAYER, 0)] {
            let mut bytes = stored.slot(4).to_vec();
            (bytes[1], bytes[2]) = (scroll, mouse);
            let s = decode(&Stored::from_slots([None, None, None, None, Some(&bytes)]), defaults());
            assert_eq!((s.scroll_layer, s.mouse_layer), (Some(3), 4), "{scroll} {mouse}");
            assert_eq!(s.layer_names, moved.layer_names);
        }
        assert!(layer_roles_ok(None, 7) && layer_roles_ok(Some(1), 7) && !layer_roles_ok(Some(7), 7));
    }

    #[test]
    fn nothing_stored_changes_nothing() {
        assert_eq!(decode(&Stored::default(), defaults()), defaults());
        assert_eq!(decode(&Stored::from_slots([None; SLOTS]), defaults()), defaults());
        assert!(Stored::default().slot(SLOTS).is_empty());
    }

    #[test]
    fn one_slot_alone_is_enough() {
        let mut lights = defaults();
        lights.palette = 4;
        lights.ball.own = true;
        let stored = encode(&lights);
        let only_keys = Stored::from_slots([None, Some(stored.slot(1)), None, None, None]);
        assert_eq!(decode(&only_keys, defaults()).palette, 4);
        assert_eq!(decode(&only_keys, defaults()).cpi, 800);
        assert!(!decode(&only_keys, defaults()).ball.own);
        let only_ball = Stored::from_slots([None, None, None, Some(stored.slot(3)), None]);
        assert!(decode(&only_ball, defaults()).ball.own);
        assert_eq!(decode(&only_ball, defaults()).palette, 0);
    }

    #[test]
    fn a_zone_keeps_its_light_while_it_follows() {
        let mut s = defaults();
        s.side = Zone { own: false, light: LedLight { effect: 2, rgb: (1, 2, 3), tint_from: 1, brightness: 5, speed: 6, palette: 2, flow: 1 } };
        assert_eq!(decode(&encode(&s), defaults()).side, s.side);
    }

    #[test]
    fn another_version_or_length_is_ignored() {
        let stored = encode(&Settings { cpi: 1600, palette: 3, side: Zone { own: true, ..FOLLOWS }, ..defaults() });
        let mut other = Stored::default();
        for slot in 0..SLOTS {
            let mut bytes = stored.slot(slot).to_vec();
            bytes[0] = 200;
            other.set(slot, &bytes);
        }
        assert_eq!(decode(&other, defaults()), defaults());
        let short = Stored::from_slots([
            Some(&stored.slot(0)[..5]),
            Some(&stored.slot(1)[..8]),
            Some(&stored.slot(2)[..10]),
            Some(&stored.slot(3)[..1]),
            Some(&stored.slot(4)[..10]),
        ]);
        assert_eq!(decode(&short, defaults()), defaults());
        // What version 1 wrote (12 bytes, the encoders' roles among them).
        let old = Stored::from_slots([Some(&[1, 16, 0, 0, 1, 2, 2, 25, 60, 0, 88, 2]), None, None, None, None]);
        assert_eq!(decode(&old, defaults()), defaults());
        // The keys' and a zone's light before the layer's colour came (versions 3 and 1).
        let old = Stored::from_slots([None, Some(&[3, 3, 5, 1, 2, 3, 100, 0, 2]), Some(&[1, 1, 2, 5, 1, 2, 3, 100, 0, 2]), None, None]);
        assert_eq!(decode(&old, defaults()), defaults());
        let long = Stored::from_slots([Some(&[VERSION; 17]), None, None, None, None]);
        assert_eq!(decode(&long, defaults()), defaults());
    }

    #[test]
    fn slot_0_of_version_3_still_counts() {
        // What the board stored before the theme got a byte: Clear pink in bit 2.
        let old = Stored::from_slots([Some(&[3, 12, 0b1_1101, 60, 30, 0, 44, 1, 5, 4]), None, None, None, None]);
        let s = decode(&old, defaults());
        assert_eq!((s.cpi, s.scroll_ball, s.invert_y, s.theme), (1200, true, false, 1));
        assert_eq!((s.screen_brightness, s.dim_after_s, s.off_after_s), (60, 30, 300));
        assert_eq!((s.scroll_speed, s.pan, s.auto_mouse, s.auto_mouse_wait), (5, true, true, 4));
    }

    #[test]
    fn the_theme_has_a_byte_of_its_own() {
        let mut s = defaults();
        s.theme = 6;
        let stored = encode(&s);
        assert_eq!(stored.slot(0)[2] & 0b100, 0, "bit 2 is no longer the theme");
        assert_eq!(decode(&stored, defaults()).theme, 6);
    }

    #[test]
    fn slot_0_of_version_2_still_counts() {
        // What the board stored before scrolling and the mouse layer came.
        let old = Stored::from_slots([Some(&[2, 16, 0b011, 60, 30, 0, 44, 1]), None, None, None, None]);
        let s = decode(&old, defaults());
        assert_eq!((s.cpi, s.scroll_ball, s.invert_y, s.theme), (1600, true, true, 0));
        assert_eq!((s.screen_brightness, s.dim_after_s, s.off_after_s), (60, 30, 300));
        assert_eq!((s.scroll_speed, s.pan, s.auto_mouse, s.auto_mouse_wait), (3, true, true, 2));
    }

    #[test]
    fn scroll_speed_and_wait_give_rmk_values() {
        let mut s = defaults();
        assert_eq!((s.scroll_divisor(), s.auto_mouse_wait_ms()), (12, 1000));
        (s.scroll_speed, s.auto_mouse_wait) = (5, 0);
        assert_eq!((s.scroll_divisor(), s.auto_mouse_wait_ms()), (6, 500));
        (s.scroll_speed, s.auto_mouse_wait) = (0, 9);
        assert_eq!((s.scroll_divisor(), s.auto_mouse_wait_ms()), (24, 2000));
    }

    #[test]
    fn values_out_of_range_are_pulled_in() {
        let wild = Stored::from_slots([
            Some(&[VERSION, 255, 0xFF, 0, 0, 0, 0, 0, 9, 9, 1]),
            Some(&[VERSION_KEYS, 9, 9, 0, 0, 0, 255, 255, 9, 7]),
            Some(&[VERSION_ZONE, 7, 9, 9, 0, 0, 0, 255, 255, 9, 7]),
            None,
            None,
        ]);
        let s = decode(&wild, defaults());
        assert_eq!((s.cpi, s.screen_brightness), (3200, 5));
        assert_eq!((s.scroll_speed, s.auto_mouse_wait, s.pan, s.auto_mouse), (5, 4, true, true));
        let slow = Stored::from_slots([Some(&[VERSION, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0]), None, None, None, None]);
        assert_eq!(decode(&slow, defaults()).scroll_speed, 1);
        assert_eq!((decode(&slow, defaults()).cpi, decode(&slow, defaults()).screen_brightness), (200, 100));
        assert_eq!((s.led_effect, s.palette, s.led_brightness, s.led_speed, s.led_flow, s.theme), (7, 5, 100, 100, 3, 1));
        assert_eq!((s.led_tint_from, s.side.light.tint_from), (3, 3));
        let side = s.side.light;
        assert!(s.side.own);
        assert_eq!((side.effect, side.palette, side.brightness, side.speed, side.flow), (7, 5, 100, 100, 3));
    }
}
