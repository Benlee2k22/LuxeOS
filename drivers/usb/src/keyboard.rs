//! Turns the reports of a USB keyboard into the codes of an old PC keyboard, so
//! that everything behind it stays the same.

use alloc::vec::Vec;

/// How long a key is held before it repeats, and the time between two, in
/// microseconds. USB keyboards leave this to the computer.
const DELAY: u64 = 500_000;
const PAUSE: u64 = 33_000;

/// Codes for the keys from 0x04 on. 0 is a key without a code, and `E0` marks
/// those that need the byte E0 in front.
const E0: u16 = 0x100;
const CODES: [u16; 98] = [
    0x1e, 0x30, 0x2e, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, // a to m
    0x31, 0x18, 0x19, 0x10, 0x13, 0x1f, 0x14, 0x16, 0x2f, 0x11, 0x2d, 0x15, 0x2c, // n to z
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, // 1 to 0
    0x1c, 0x01, 0x0e, 0x0f, 0x39, // Enter, Escape, Backspace, Tab, Space
    0x0c, 0x0d, 0x1a, 0x1b, 0x2b, 0x2b, 0x27, 0x28, 0x29, 0x33, 0x34, 0x35, 0x3a, // - to Caps
    0x3b, 0x3c, 0x3d, 0x3e, 0x3f, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58, // F1 to F12
    0x137, 0x46, 0, // Print, Scroll Lock, Pause
    0x152, 0x147, 0x149, 0x153, 0x14f, 0x151, 0x14d, 0x14b, 0x150, 0x148, // Insert to Up
    0x45, 0x135, 0x37, 0x4a, 0x4e, 0x11c, // Num Lock, / * - + Enter
    0x4f, 0x50, 0x51, 0x4b, 0x4c, 0x4d, 0x47, 0x48, 0x49, 0x52, 0x53, // 1 to 9, 0 .
    0x56, 0x15d, // The key next to the left Shift, and the menu key
];
/// Control, Shift, Alt and logo at the left, then the same at the right.
const MODIFIERS: [u16; 8] = [0x1d, 0x2a, 0x38, 0x15b, 0x11d, 0x36, 0x138, 0x15c];

#[derive(Default)]
pub struct Keyboard {
    last: [u8; 8],
    /// The code of the key that repeats, and when it does so next.
    repeat: Option<(u16, u64)>,
}

fn write(bytes: &mut Vec<u8>, code: u16, pressed: bool) {
    if code == 0 {
        return;
    }
    if code & E0 != 0 {
        bytes.push(0xe0);
    }
    bytes.push(code as u8 | if pressed { 0 } else { 0x80 });
}

fn code_of(key: u8) -> u16 {
    usize::from(key).checked_sub(4).and_then(|index| CODES.get(index)).copied().unwrap_or(0)
}

impl Keyboard {
    /// Takes a report of eight bytes: a bit for each modifier, an empty byte,
    /// and up to six keys that are down.
    pub fn push(&mut self, report: &[u8], now: u64) -> Vec<u8> {
        /// The keyboard cannot tell which keys are down.
        const TOO_MANY: u8 = 1;
        let mut bytes = Vec::new();
        let Some(&new) = report.first_chunk::<8>() else { return bytes };
        if new[2..].contains(&TOO_MANY) {
            return bytes;
        }
        let old = core::mem::replace(&mut self.last, new);
        for (bit, &code) in MODIFIERS.iter().enumerate() {
            let is_down = |report: [u8; 8]| report[0] >> bit & 1 != 0;
            if is_down(new) != is_down(old) {
                write(&mut bytes, code, is_down(new));
            }
        }
        for &key in old[2..].iter().filter(|key| !new[2..].contains(key)) {
            write(&mut bytes, code_of(key), false);
            if self.repeat.is_some_and(|(code, _)| code == code_of(key)) {
                self.repeat = None;
            }
        }
        for (index, &key) in new[2..].iter().enumerate() {
            let is_new = !old[2..].contains(&key) && !new[2..2 + index].contains(&key);
            if is_new && code_of(key) != 0 {
                write(&mut bytes, code_of(key), true);
                self.repeat = Some((code_of(key), now + DELAY));
            }
        }
        bytes
    }

    /// When to call `repeat` next.
    pub fn next_repeat(&self) -> Option<u64> {
        self.repeat.map(|(_, at)| at)
    }

    pub fn repeat(&mut self, now: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        if let Some((code, at)) = &mut self.repeat
            && now >= *at
        {
            write(&mut bytes, *code, true);
            // Lost time is not made up for.
            *at = now + PAUSE;
        }
        bytes
    }

    /// Lets go of everything, for a keyboard that was pulled out.
    pub fn release(&mut self) -> Vec<u8> {
        self.push(&[0; 8], 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_modifiers_and_releases() {
        let mut keyboard = Keyboard::default();
        // Shift with a, then b as well, then only b, then nothing.
        assert_eq!(keyboard.push(&[2, 0, 4, 0, 0, 0, 0, 0], 0), [0x2a, 0x1e]);
        assert_eq!(keyboard.push(&[2, 0, 4, 5, 0, 0, 0, 0], 0), [0x30]);
        assert_eq!(keyboard.push(&[0, 0, 5, 0, 0, 0, 0, 0], 0), [0xaa, 0x9e]);
        assert_eq!(keyboard.release(), [0xb0]);
        // Keys with two bytes, and the last one of the table.
        assert_eq!(keyboard.push(&[0x40, 0, 0x52, 0, 0, 0, 0, 0], 0), [0xe0, 0x38, 0xe0, 0x48]);
        assert_eq!(keyboard.push(&[0; 8], 0), [0xe0, 0xb8, 0xe0, 0xc8]);
        assert_eq!((code_of(0x65), code_of(0x64), code_of(0x66), code_of(3)), (0x15d, 0x56, 0, 0));
        assert_eq!(
            (code_of(0x28), code_of(0x3a), code_of(0x53), code_of(0x63)),
            (0x1c, 0x3b, 0x45, 0x53)
        );
    }

    #[test]
    fn held_keys_repeat() {
        let mut keyboard = Keyboard::default();
        keyboard.push(&[0, 0, 4, 0, 0, 0, 0, 0], 1000);
        assert_eq!(keyboard.next_repeat(), Some(1000 + DELAY));
        assert!(keyboard.repeat(1000).is_empty());
        assert_eq!(keyboard.repeat(1000 + DELAY), [0x1e]);
        assert_eq!(keyboard.next_repeat(), Some(1000 + DELAY + PAUSE));
        // The newest key repeats, and letting go of another changes nothing.
        keyboard.push(&[0, 0, 4, 5, 0, 0, 0, 0], 0);
        keyboard.push(&[0, 0, 5, 0, 0, 0, 0, 0], 0);
        assert_eq!(keyboard.repeat(DELAY), [0x30]);
        keyboard.release();
        assert_eq!(keyboard.next_repeat(), None);
    }

    #[test]
    fn strange_reports_are_ignored() {
        let mut keyboard = Keyboard::default();
        assert!(keyboard.push(&[0, 0, 1, 1, 1, 1, 1, 1], 0).is_empty());
        assert!(keyboard.push(&[0, 0, 4], 0).is_empty());
        assert!(keyboard.push(&[0, 0, 255, 200, 0, 0, 0, 0], 0).is_empty());
        assert_eq!(keyboard.push(&[0, 0, 4, 4, 4, 4, 4, 4], 0), [0x1e]);
    }
}
