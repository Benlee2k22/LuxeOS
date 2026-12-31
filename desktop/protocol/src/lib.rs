//! Messages between programs with windows and the compositor.
//!
//! A program connects to the service [`SERVICE`]. Each connection is one window.
//! The program draws into shared memory, hands that over with
//! [`Request::Attach`] and says with [`Request::Commit`] what has changed. Sizes
//! are in pixels of the screen, unless something else is said.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

use luxe_abi::{Key, Modifiers};
use luxe_graphics::Rect;

pub const SERVICE: &str = "desktop";
pub const LONGEST_TITLE: usize = 200;
/// Windows larger than this on any side are refused.
pub const LARGEST_SIDE: i32 = 8192;

/// The shape of the pointer over a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Text,
    Cross,
}

/// From a program to the compositor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// The first message. `Event::Configure` answers it with the real size.
    /// These sizes are for screens with a scale of 1.
    Create {
        width: i32,
        height: i32,
        min_width: i32,
        min_height: i32,
        /// The name of the program, which decides its icon in the taskbar.
        app: String,
        title: String,
    },
    /// Comes together with shared memory that holds `width * height` pixels.
    Attach {
        width: i32,
        height: i32,
    },
    /// A part of the contents has changed. `Event::Frame` follows when it is on
    /// the screen, and the program should wait for that before the next one.
    Commit(Rect),
    Title(String),
    Cursor(Cursor),
    /// The settings of the desktop have changed.
    Reload,
    /// Puts something on the clipboard. Comes together with shared memory that
    /// holds this many bytes of text.
    Copy(Content, i32),
    /// Asks for the clipboard. `Event::Clipboard` answers, unless it is empty.
    Paste,
    /// Opens a file or folder with the program for it.
    Open(String),
    /// The program was asked to close, but somebody wants to go on with it.
    Stay,
}

/// What the text on the clipboard stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Text,
    /// Paths of files to copy, one per line.
    CopyFiles,
    /// Paths of files to move.
    MoveFiles,
}

impl Content {
    fn from_number(number: i32) -> Option<Self> {
        [Self::Text, Self::CopyFiles, Self::MoveFiles].get(usize::try_from(number).ok()?).copied()
    }
}

/// Nobody may put more bytes on the clipboard.
pub const LARGEST_CLIPBOARD: i32 = 8 << 20;
/// Longest path in [`Request::Open`], in bytes.
pub const LONGEST_PATH: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerAction {
    Move,
    /// 0: left, 1: right, 2: middle.
    Press(u8),
    Release(u8),
    /// Steps downwards.
    Wheel(i32),
    Leave,
}

/// From the compositor to a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The size that the contents should have. `scale` is 2 on screens with very
    /// small pixels, otherwise 1.
    Configure {
        width: i32,
        height: i32,
        scale: i32,
        active: bool,
    },
    Pointer {
        x: i32,
        y: i32,
        action: PointerAction,
    },
    Key {
        key: Key,
        modifiers: Modifiers,
    },
    Frame,
    /// Somebody wants to close the window.
    Close,
    /// The clipboard, in shared memory with this many bytes of text.
    Clipboard(Content, i32),
}

/// Collects the parts of a message.
struct Writer(Vec<u8>);

impl Writer {
    fn new(kind: u8) -> Self {
        Self(Vec::from([kind]))
    }
    fn numbers(mut self, numbers: &[i32]) -> Self {
        numbers.iter().for_each(|number| self.0.extend(number.to_le_bytes()));
        self
    }
    fn text(mut self, text: &str) -> Vec<u8> {
        let mut end = text.len().min(LONGEST_TITLE);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.0.extend(&text.as_bytes()[..end]);
        self.0
    }
}

fn numbers<const N: usize>(bytes: &[u8]) -> Option<([i32; N], &[u8])> {
    let mut found = [0; N];
    let mut rest = bytes;
    for number in &mut found {
        let (first, after) = rest.split_first_chunk()?;
        (*number, rest) = (i32::from_le_bytes(*first), after);
    }
    Some((found, rest))
}

fn text(bytes: &[u8]) -> Option<String> {
    let text = core::str::from_utf8(bytes).ok()?;
    (text.len() <= LONGEST_TITLE).then(|| text.into())
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Create { width, height, min_width, min_height, app, title } => {
                let sizes = [*width, *height, *min_width, *min_height];
                Writer::new(1).numbers(&sizes).text(&alloc::format!("{app}\n{title}"))
            }
            Self::Attach { width, height } => Writer::new(2).numbers(&[*width, *height]).0,
            Self::Commit(r) => Writer::new(3).numbers(&[r.x, r.y, r.width, r.height]).0,
            Self::Title(title) => Writer::new(4).text(title),
            Self::Cursor(cursor) => Writer::new(5).numbers(&[*cursor as i32]).0,
            Self::Reload => Writer::new(6).0,
            Self::Copy(content, size) => Writer::new(7).numbers(&[*content as i32, *size]).0,
            Self::Paste => Writer::new(8).0,
            Self::Open(path) => {
                let mut message = Writer::new(9).0;
                message.extend(path.as_bytes());
                message
            }
            Self::Stay => Writer::new(10).0,
        }
    }

    /// Returns `None` for anything that does not follow the rules.
    pub fn decode(message: &[u8]) -> Option<Self> {
        let sides = 1..=LARGEST_SIDE;
        let (&kind, rest) = message.split_first()?;
        Some(match kind {
            1 => {
                let ([width, height, min_width, min_height], rest) = numbers(rest)?;
                if ![width, height, min_width, min_height].iter().all(|side| sides.contains(side)) {
                    return None;
                }
                let text = text(rest)?;
                let (app, title) = text.split_once('\n')?;
                let (app, title) = (app.into(), title.into());
                Self::Create { width, height, min_width, min_height, app, title }
            }
            2 => {
                let ([width, height], _) = numbers(rest)?;
                if !sides.contains(&width) || !sides.contains(&height) {
                    return None;
                }
                Self::Attach { width, height }
            }
            3 => {
                let ([x, y, width, height], _) = numbers(rest)?;
                Self::Commit(Rect::new(x, y, width, height))
            }
            4 => Self::Title(text(rest)?),
            5 => Self::Cursor(match numbers(rest)?.0 {
                [0] => Cursor::Arrow,
                [1] => Cursor::Text,
                [2] => Cursor::Cross,
                _ => return None,
            }),
            6 => Self::Reload,
            7 => {
                let ([content, size], _) = numbers(rest)?;
                if !(0..=LARGEST_CLIPBOARD).contains(&size) {
                    return None;
                }
                Self::Copy(Content::from_number(content)?, size)
            }
            8 => Self::Paste,
            9 if rest.len() <= LONGEST_PATH => Self::Open(core::str::from_utf8(rest).ok()?.into()),
            10 => Self::Stay,
            _ => return None,
        })
    }
}

impl Event {
    pub fn encode(&self) -> Vec<u8> {
        match *self {
            Self::Configure { width, height, scale, active } => {
                Writer::new(1).numbers(&[width, height, scale, active.into()]).0
            }
            Self::Pointer { x, y, action } => {
                let (kind, value) = match action {
                    PointerAction::Move => (0, 0),
                    PointerAction::Press(button) => (1, button.into()),
                    PointerAction::Release(button) => (2, button.into()),
                    PointerAction::Wheel(steps) => (3, steps),
                    PointerAction::Leave => (4, 0),
                };
                Writer::new(2).numbers(&[x, y, kind, value]).0
            }
            Self::Key { key, modifiers } => {
                let (kind, value) = key.to_parts();
                let numbers = [kind.into(), value as i32, modifiers.to_bits().into()];
                Writer::new(3).numbers(&numbers).0
            }
            Self::Frame => Writer::new(4).0,
            Self::Close => Writer::new(5).0,
            Self::Clipboard(content, size) => Writer::new(6).numbers(&[content as i32, size]).0,
        }
    }

    pub fn decode(message: &[u8]) -> Option<Self> {
        let (&kind, rest) = message.split_first()?;
        Some(match kind {
            1 => {
                let ([width, height, scale, active], _) = numbers(rest)?;
                Self::Configure { width, height, scale, active: active != 0 }
            }
            2 => {
                let ([x, y, kind, value], _) = numbers(rest)?;
                let action = match kind {
                    0 => PointerAction::Move,
                    1 => PointerAction::Press(value as u8),
                    2 => PointerAction::Release(value as u8),
                    3 => PointerAction::Wheel(value),
                    4 => PointerAction::Leave,
                    _ => return None,
                };
                Self::Pointer { x, y, action }
            }
            3 => {
                let ([kind, value, modifiers], _) = numbers(rest)?;
                Self::Key {
                    key: Key::from_parts(kind as u8, value as u32)?,
                    modifiers: Modifiers::from_bits(modifiers as u8),
                }
            }
            4 => Self::Frame,
            5 => Self::Close,
            6 => {
                let ([content, size], _) = numbers(rest)?;
                Self::Clipboard(Content::from_number(content)?, size)
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_survive_the_way() {
        let title = "Über 日本".to_string();
        for request in [
            Request::Create {
                width: 5,
                height: 6,
                min_width: 1,
                min_height: 8192,
                app: "test".into(),
                title,
            },
            Request::Attach { width: 640, height: 480 },
            Request::Commit(Rect::new(-1, 2, 3, 4)),
            Request::Title(String::new()),
            Request::Cursor(Cursor::Cross),
            Request::Reload,
            Request::Copy(Content::MoveFiles, 70_000),
            Request::Paste,
            Request::Open("/Ä".repeat(300)),
            Request::Stay,
        ] {
            assert_eq!(Request::decode(&request.encode()), Some(request));
        }
        let long = Request::Title("é".repeat(500)).encode();
        assert!(matches!(Request::decode(&long), Some(Request::Title(t)) if t.len() == 200));
    }

    #[test]
    fn events_survive_the_way() {
        let modifiers = Modifiers { shift: true, ..Default::default() };
        let pointer = |action| Event::Pointer { x: -3, y: 900, action };
        for event in [
            Event::Configure { width: 1, height: 2, scale: 2, active: true },
            pointer(PointerAction::Move),
            pointer(PointerAction::Press(1)),
            pointer(PointerAction::Release(2)),
            pointer(PointerAction::Wheel(-1)),
            pointer(PointerAction::Leave),
            Event::Key { key: Key::Character('ß'), modifiers },
            Event::Frame,
            Event::Close,
            Event::Clipboard(Content::Text, 5),
        ] {
            assert_eq!(Event::decode(&event.encode()), Some(event));
        }
    }

    #[test]
    fn bad_messages_are_refused() {
        for bad in [&[][..], &[0], &[99, 1], &[2, 0, 0, 0, 0, 1, 0, 0, 0], &[1, 5], &[4, 0xff]] {
            assert_eq!(Request::decode(bad), None, "{bad:?}");
        }
        let huge = Request::Copy(Content::Text, LARGEST_CLIPBOARD + 1).encode();
        assert_eq!(Request::decode(&huge), None);
        let huge = Request::Attach { width: 8193, height: 1 }.encode();
        assert_eq!(Request::decode(&huge), None);
    }
}
