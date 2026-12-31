/// What a key means in the current layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Character(char),
    /// A letter together with Ctrl, always in lower case.
    Control(char),
    Enter,
    Backspace,
    Tab,
    Escape,
    Delete,
    Insert,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    PrintScreen,
    VolumeUp,
    VolumeDown,
    Mute,
    Function(u8),
}

const NAMED: [Key; 18] = [
    Key::Enter,
    Key::Backspace,
    Key::Tab,
    Key::Escape,
    Key::Delete,
    Key::Insert,
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
    Key::PrintScreen,
    Key::VolumeUp,
    Key::VolumeDown,
    Key::Mute,
];

impl Key {
    /// A kind and a value. Kind 0 is left for "no key".
    pub fn to_parts(self) -> (u8, u32) {
        match self {
            Self::Character(c) => (1, c as u32),
            Self::Control(c) => (2, c as u32),
            Self::Function(number) => (3, number.into()),
            named => {
                let index = NAMED.iter().position(|&key| key == named).unwrap_or(0);
                (4, index as u32)
            }
        }
    }

    pub fn from_parts(kind: u8, value: u32) -> Option<Self> {
        match kind {
            1 => char::from_u32(value).map(Self::Character),
            2 => char::from_u32(value).map(Self::Control),
            3 => u8::try_from(value).ok().map(Self::Function),
            4 => NAMED.get(value as usize).copied(),
            _ => None,
        }
    }
}

/// Keys that change the meaning of others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    /// The key with the logo.
    pub system: bool,
}

impl Modifiers {
    pub fn to_bits(self) -> u8 {
        u8::from(self.shift)
            | u8::from(self.control) << 1
            | u8::from(self.alt) << 2
            | u8::from(self.system) << 3
    }

    pub fn from_bits(bits: u8) -> Self {
        let bit = |number: u8| bits >> number & 1 != 0;
        Self { shift: bit(0), control: bit(1), alt: bit(2), system: bit(3) }
    }
}

/// Something that a person did with keyboard or mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputEvent {
    Key {
        code: u16,
        pressed: bool,
        key: Option<Key>,
        modifiers: Modifiers,
    },
    /// Movement of the mouse to the right and downwards.
    Motion {
        x: i32,
        y: i32,
    },
    /// Place on the screen, from 0 to 65,535 on both axes.
    Position {
        x: u16,
        y: u16,
    },
    /// 0: left, 1: right, 2: middle.
    Button {
        button: u8,
        pressed: bool,
    },
    /// Steps of the wheel, downwards.
    Wheel {
        steps: i32,
    },
    /// The computer has slept and the screen is black. Everything has to be drawn
    /// again.
    Woken,
}

impl InputEvent {
    pub const SIZE: usize = 12;

    /// The form in which the kernel hands it to programs.
    pub fn to_bytes(self) -> [u8; Self::SIZE] {
        let (kind, a, b, x, y) = match self {
            Self::Key { code, pressed, key, modifiers } => {
                let (key_kind, value) = key.map_or((0, 0), Key::to_parts);
                let state = u8::from(pressed) | modifiers.to_bits() << 1;
                (1, state, key_kind, value, u32::from(code))
            }
            Self::Motion { x, y } => (2, 0, 0, x as u32, y as u32),
            Self::Position { x, y } => (3, 0, 0, x.into(), y.into()),
            Self::Button { button, pressed } => (4, button, pressed.into(), 0, 0),
            Self::Wheel { steps } => (5, 0, 0, steps as u32, 0),
            Self::Woken => (6, 0, 0, 0, 0),
        };
        let mut bytes = [0; Self::SIZE];
        bytes[..3].copy_from_slice(&[kind, a, b]);
        bytes[4..8].copy_from_slice(&x.to_le_bytes());
        bytes[8..].copy_from_slice(&y.to_le_bytes());
        bytes
    }

    pub fn from_bytes(bytes: &[u8; Self::SIZE]) -> Option<Self> {
        let [kind, a, b, _, x0, x1, x2, x3, y0, y1, y2, y3] = *bytes;
        let x = u32::from_le_bytes([x0, x1, x2, x3]);
        let y = u32::from_le_bytes([y0, y1, y2, y3]);
        Some(match kind {
            1 => Self::Key {
                code: y as u16,
                pressed: a & 1 != 0,
                key: Key::from_parts(b, x),
                modifiers: Modifiers::from_bits(a >> 1),
            },
            2 => Self::Motion { x: x as i32, y: y as i32 },
            3 => Self::Position { x: x as u16, y: y as u16 },
            4 => Self::Button { button: a, pressed: b != 0 },
            5 => Self::Wheel { steps: x as i32 },
            6 => Self::Woken,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_survive_the_way_through_memory() {
        let modifiers = Modifiers { shift: true, control: false, alt: true, system: false };
        let key = |key| InputEvent::Key { code: 0x148, pressed: true, key, modifiers };
        let mut events = vec![
            key(None),
            key(Some(Key::Character('€'))),
            key(Some(Key::Control('c'))),
            key(Some(Key::Function(12))),
            InputEvent::Motion { x: -5, y: 70_000 },
            InputEvent::Position { x: 65_535, y: 1 },
            InputEvent::Button { button: 2, pressed: false },
            InputEvent::Wheel { steps: -1 },
            InputEvent::Woken,
        ];
        events.extend(NAMED.map(|named| key(Some(named))));
        for event in events {
            assert_eq!(InputEvent::from_bytes(&event.to_bytes()), Some(event));
        }
        assert_eq!(InputEvent::from_bytes(&[0; 12]), None);
    }
}
