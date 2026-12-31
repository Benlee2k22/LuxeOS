//! Turns PC keyboard scan codes (set 1) into keys and characters.
//!
//! Reading the bytes from the hardware is the kernel's job. This part only
//! decodes them, so it runs in ordinary tests.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub use luxe_abi::{Key, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// Identifies the physical key in any layout. Keys with an `E0` prefix
    /// have bit 8 set.
    pub code: u16,
    pub pressed: bool,
    /// What the key means in the current layout. `None` on release and for
    /// keys without a meaning of their own, such as Shift.
    pub key: Option<Key>,
}

#[derive(Default)]
pub struct Decoder {
    extended: bool,
    /// Bytes still to ignore from the long code of the Pause key.
    skip: u8,
    left_shift: bool,
    right_shift: bool,
    alt_graph: bool,
    left_control: bool,
    right_control: bool,
    left_alt: bool,
    system: bool,
    caps_lock: bool,
}

const EXTENDED: u16 = 0x100;
const LEFT_SHIFT: u16 = 0x2a;
const RIGHT_SHIFT: u16 = 0x36;
const CAPS_LOCK: u16 = 0x3a;
const LEFT_CONTROL: u16 = 0x1d;
const RIGHT_CONTROL: u16 = EXTENDED | 0x1d;
const LEFT_ALT: u16 = 0x38;
const LEFT_SYSTEM: u16 = EXTENDED | 0x5b;
const RIGHT_SYSTEM: u16 = EXTENDED | 0x5c;
const RIGHT_ALT: u16 = EXTENDED | 0x38;

impl Decoder {
    pub const fn new() -> Self {
        Self {
            extended: false,
            skip: 0,
            left_shift: false,
            right_shift: false,
            alt_graph: false,
            left_control: false,
            right_control: false,
            left_alt: false,
            system: false,
            caps_lock: false,
        }
    }

    /// The keys that are held down right now.
    pub fn modifiers(&self) -> Modifiers {
        Modifiers {
            shift: self.left_shift || self.right_shift,
            control: self.left_control || self.right_control,
            alt: self.left_alt,
            system: self.system,
        }
    }

    /// Takes the next byte from the keyboard.
    pub fn push(&mut self, byte: u8) -> Option<Event> {
        if self.skip > 0 {
            self.skip -= 1;
            return None;
        }
        match byte {
            0xe0 => {
                self.extended = true;
                return None;
            }
            // Pause sends E1 1D 45 E1 9D C5 and has no release code.
            0xe1 => {
                self.skip = 5;
                return None;
            }
            // Replies and errors from the keyboard, not keys. AA can also mean
            // "ready", but it is the release of the left Shift key as well.
            0x00 | 0xee | 0xfa..=0xff if !self.extended => return None,
            _ => {}
        }
        let prefix = if core::mem::take(&mut self.extended) { EXTENDED } else { 0 };
        let code = prefix | u16::from(byte & 0x7f);
        let pressed = byte & 0x80 == 0;
        // Extended Shift codes are padding around some keys. Ignore them.
        if code == EXTENDED | LEFT_SHIFT || code == EXTENDED | RIGHT_SHIFT {
            return None;
        }
        match code {
            LEFT_SHIFT => self.left_shift = pressed,
            RIGHT_SHIFT => self.right_shift = pressed,
            LEFT_CONTROL => self.left_control = pressed,
            RIGHT_CONTROL => self.right_control = pressed,
            LEFT_ALT => self.left_alt = pressed,
            LEFT_SYSTEM | RIGHT_SYSTEM => self.system = pressed,
            RIGHT_ALT => self.alt_graph = pressed,
            CAPS_LOCK if pressed => self.caps_lock = !self.caps_lock,
            _ => {}
        }
        let key = if pressed { self.meaning(code) } else { None };
        Some(Event { code, pressed, key })
    }

    fn meaning(&self, code: u16) -> Option<Key> {
        let key = match code {
            0x01 => Key::Escape,
            0x0e => Key::Backspace,
            0x0f => Key::Tab,
            0x1c | 0x11c => Key::Enter,
            0x3b..=0x44 => Key::Function((code - 0x3a) as u8),
            0x57 | 0x58 => Key::Function((code - 0x4c) as u8),
            0x147 => Key::Home,
            0x148 => Key::Up,
            0x149 => Key::PageUp,
            0x14b => Key::Left,
            0x14d => Key::Right,
            0x14f => Key::End,
            0x150 => Key::Down,
            0x151 => Key::PageDown,
            0x152 => Key::Insert,
            0x153 => Key::Delete,
            0x137 => Key::PrintScreen,
            0x120 => Key::Mute,
            0x12e => Key::VolumeDown,
            0x130 => Key::VolumeUp,
            0x135 => Key::Character('/'),
            _ => {
                let control = self.left_control || self.right_control;
                let letter = uk_layout(code).map(|(normal, ..)| normal);
                return match letter {
                    Some(letter) if control => {
                        letter.is_ascii_alphabetic().then_some(Key::Control(letter))
                    }
                    _ => self.character(code).map(Key::Character),
                };
            }
        };
        Some(key)
    }

    fn character(&self, code: u16) -> Option<char> {
        let shift = self.left_shift || self.right_shift;
        let (normal, shifted, graph) = uk_layout(code)?;
        if self.alt_graph {
            return graph;
        }
        // Caps Lock only changes letters.
        let shift = shift != (self.caps_lock && normal.is_ascii_alphabetic());
        Some(if shift { shifted } else { normal })
    }
}

/// The United Kingdom layout: alone, with Shift and with AltGr.
fn uk_layout(code: u16) -> Option<(char, char, Option<char>)> {
    const DIGITS: [(char, char); 12] = [
        ('1', '!'),
        ('2', '"'),
        ('3', '£'),
        ('4', '$'),
        ('5', '%'),
        ('6', '^'),
        ('7', '&'),
        ('8', '*'),
        ('9', '('),
        ('0', ')'),
        ('-', '_'),
        ('=', '+'),
    ];
    const KEYPAD: &[u8; 13] = b"789-456+1230.";
    let letters = |row: &[u8], first: u16| {
        let letter = char::from(row[usize::from(code - first)]);
        (letter, letter.to_ascii_uppercase(), None)
    };
    Some(match code {
        0x05 => ('4', '$', Some('€')),
        0x02..=0x0d => {
            let (normal, shifted) = DIGITS[usize::from(code - 0x02)];
            (normal, shifted, None)
        }
        0x10..=0x19 => letters(b"qwertyuiop", 0x10),
        0x1a => ('[', '{', None),
        0x1b => (']', '}', None),
        0x1e..=0x26 => letters(b"asdfghjkl", 0x1e),
        0x27 => (';', ':', None),
        0x28 => ('\'', '@', None),
        0x29 => ('`', '¬', Some('¦')),
        0x2b => ('#', '~', None),
        0x2c..=0x32 => letters(b"zxcvbnm", 0x2c),
        0x33 => (',', '<', None),
        0x34 => ('.', '>', None),
        0x35 => ('/', '?', None),
        0x37 => ('*', '*', None),
        0x39 => (' ', ' ', Some(' ')),
        0x47..=0x53 => {
            let c = char::from(KEYPAD[usize::from(code - 0x47)]);
            (c, c, None)
        }
        0x56 => ('\\', '|', None),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(bytes: &[u8]) -> String {
        let mut decoder = Decoder::new();
        bytes
            .iter()
            .filter_map(|&b| match decoder.push(b)?.key? {
                Key::Character(c) => Some(c),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn letters_shift_and_caps_lock() {
        assert_eq!(typed(&[0x1e, 0x9e, 0x2a, 0x1e, 0x9e, 0xaa, 0x1e]), "aAa");
        // Caps Lock, a, 1, then Shift with a.
        assert_eq!(typed(&[0x3a, 0xba, 0x1e, 0x02, 0x36, 0x1e]), "A1a");
    }

    #[test]
    fn uk_symbols() {
        let shifted = [0x2a, 0x03, 0x04, 0x28, 0x2b, 0x56, 0x29];
        assert_eq!(typed(&shifted), "\"£@~|¬");
        assert_eq!(typed(&[0xe0, 0x38, 0x05, 0xe0, 0xb8, 0x05]), "€4");
    }

    #[test]
    fn extended_keys_and_releases() {
        let mut decoder = Decoder::new();
        assert_eq!(decoder.push(0xe0), None);
        let up = decoder.push(0x48).unwrap();
        assert_eq!((up.code, up.pressed, up.key), (0x148, true, Some(Key::Up)));
        decoder.push(0xe0);
        let released = decoder.push(0xc8).unwrap();
        assert_eq!((released.code, released.pressed, released.key), (0x148, false, None));
        // The same code without the prefix is on the number pad.
        assert_eq!(decoder.push(0x48).unwrap().key, Some(Key::Character('8')));
        assert_eq!(decoder.push(0x58).unwrap().key, Some(Key::Function(12)));
    }

    #[test]
    fn control_keys() {
        let mut decoder = Decoder::new();
        decoder.push(0x1d);
        assert_eq!(decoder.push(0x2e).unwrap().key, Some(Key::Control('c')));
        assert_eq!(decoder.push(0x02).unwrap().key, None);
        decoder.push(0x9d);
        assert_eq!(decoder.push(0x2e).unwrap().key, Some(Key::Character('c')));
    }

    #[test]
    fn pause_and_replies_are_ignored() {
        assert_eq!(typed(&[0xfa, 0xe1, 0x1d, 0x45, 0xe1, 0x9d, 0xc5, 0x1e]), "a");
    }

    #[test]
    fn any_bytes_are_accepted() {
        let mut decoder = Decoder::new();
        for first in 0..=255 {
            for second in 0..=255 {
                decoder.push(first);
                decoder.push(second);
            }
        }
    }
}
