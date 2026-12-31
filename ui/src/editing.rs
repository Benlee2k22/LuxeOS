//! Changing text with the keyboard: a cursor, a selection and what keys do.
//!
//! Fields of Luxe UI and the Notes program share this.

use alloc::string::String;
use core::ops::Range;

use luxe_abi::{Key, Modifiers};

/// A cursor and the other end of the selection. Both are places between two
/// characters, counted in bytes. Without a selection they are the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub at: usize,
    pub anchor: usize,
}

/// What a key has led to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edited {
    /// The key means nothing here.
    Nothing,
    /// Only the cursor is somewhere else.
    Moved,
    Changed,
    /// This text belongs on the clipboard. After cutting, the text has changed.
    Copy {
        text: String,
        cut: bool,
    },
    /// The program has to get the clipboard and call [`Cursor::insert`].
    Paste,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Sign,
}

fn class(c: char) -> Class {
    match c {
        c if c.is_whitespace() => Class::Space,
        c if c.is_alphanumeric() || c == '_' || c == '\'' => Class::Word,
        _ => Class::Sign,
    }
}

/// The start of the word before a place.
fn word_left(text: &str, at: usize) -> usize {
    let mut place = at;
    let mut kind = Class::Space;
    for c in text[..at].chars().rev() {
        let new = class(c);
        if kind != Class::Space && new != kind {
            break;
        }
        kind = new;
        place -= c.len_utf8();
    }
    place
}

/// The start of the word after a place.
fn word_right(text: &str, at: usize) -> usize {
    let mut place = at;
    let first = text[at..].chars().next().map(class);
    let mut was_space = false;
    for c in text[at..].chars() {
        let new = class(c);
        was_space |= new == Class::Space;
        if new != Class::Space && (was_space || Some(new) != first) {
            break;
        }
        place += c.len_utf8();
    }
    place
}

impl Cursor {
    pub fn new(at: usize) -> Self {
        Self { at, anchor: at }
    }

    pub fn all(text: &str) -> Self {
        Self { at: text.len(), anchor: 0 }
    }

    pub fn range(self) -> Range<usize> {
        self.at.min(self.anchor)..self.at.max(self.anchor)
    }

    pub fn has_selection(self) -> bool {
        self.at != self.anchor
    }

    /// The word at a place, for a double click.
    pub fn word(text: &str, at: usize) -> Self {
        let kind = text[at..].chars().next().map(class);
        let same = |c: &char| Some(class(*c)) == kind && *c != '\n';
        let length = |chars: &mut dyn Iterator<Item = char>| -> usize {
            chars.take_while(same).map(char::len_utf8).sum()
        };
        let start = at - length(&mut text[..at].chars().rev());
        Self { at: at + length(&mut text[at..].chars()), anchor: start }
    }

    /// Keeps the cursor inside of a text that somebody else has changed.
    pub fn fit(&mut self, text: &str) {
        for place in [&mut self.at, &mut self.anchor] {
            *place = (*place).min(text.len());
            while !text.is_char_boundary(*place) {
                *place -= 1;
            }
        }
    }

    /// Moves the cursor. With `extend`, the selection grows or shrinks.
    pub fn move_to(&mut self, at: usize, extend: bool) {
        self.at = at;
        if !extend {
            self.anchor = at;
        }
    }

    /// Replaces the selection.
    pub fn insert(&mut self, text: &mut String, new: &str) {
        let range = self.range();
        *self = Self::new(range.start + new.len());
        text.replace_range(range, new);
    }

    /// Carries out a key that means the same in a line and in a long text.
    pub fn key(&mut self, text: &mut String, key: Key, modifiers: Modifiers) -> Edited {
        self.fit(text);
        let before = text[..self.at].chars().next_back().map_or(0, char::len_utf8);
        let after = text[self.at..].chars().next().map_or(0, char::len_utf8);
        let extend = modifiers.shift;
        let old = *self;
        match key {
            Key::Character(c) => {
                self.insert(text, c.encode_utf8(&mut [0; 4]));
                return Edited::Changed;
            }
            Key::Backspace | Key::Delete => {
                if !self.has_selection() {
                    self.anchor = match (key, modifiers.control) {
                        (Key::Backspace, false) => self.at - before,
                        (Key::Backspace, true) => word_left(text, self.at),
                        (_, false) => self.at + after,
                        (_, true) => word_right(text, self.at),
                    };
                }
                if !self.has_selection() {
                    return Edited::Nothing;
                }
                self.insert(text, "");
                return Edited::Changed;
            }
            // Without Shift, the cursor first goes to the end of the selection.
            Key::Left if self.has_selection() && !extend => self.move_to(self.range().start, false),
            Key::Right if self.has_selection() && !extend => self.move_to(self.range().end, false),
            Key::Left if modifiers.control => self.move_to(word_left(text, self.at), extend),
            Key::Right if modifiers.control => self.move_to(word_right(text, self.at), extend),
            Key::Left => self.move_to(self.at - before, extend),
            Key::Right => self.move_to(self.at + after, extend),
            Key::Control('a') => *self = Self::all(text),
            Key::Control('c' | 'x') if self.has_selection() => {
                let copied = text[self.range()].into();
                let cut = key == Key::Control('x');
                if cut {
                    self.insert(text, "");
                }
                return Edited::Copy { text: copied, cut };
            }
            Key::Control('v') => return Edited::Paste,
            _ => return Edited::Nothing,
        }
        if *self == old { Edited::Nothing } else { Edited::Moved }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    const NONE: Modifiers = Modifiers { shift: false, control: false, alt: false, system: false };
    const SHIFT: Modifiers = Modifiers { shift: true, ..NONE };
    const CONTROL: Modifiers = Modifiers { control: true, ..NONE };

    #[test]
    fn typing_and_deleting() {
        let mut text = String::new();
        let mut cursor = Cursor::default();
        for c in "Grüße, Welt".chars() {
            assert_eq!(cursor.key(&mut text, Key::Character(c), NONE), Edited::Changed);
        }
        cursor.key(&mut text, Key::Backspace, CONTROL);
        assert_eq!(text, "Grüße, ");
        cursor.key(&mut text, Key::Left, CONTROL);
        cursor.key(&mut text, Key::Left, CONTROL);
        assert_eq!(cursor, Cursor::new(0));
        assert_eq!(cursor.key(&mut text, Key::Backspace, NONE), Edited::Nothing);
        cursor.key(&mut text, Key::Right, CONTROL);
        assert_eq!(&text[..cursor.at], "Grüße");
        cursor.key(&mut text, Key::Backspace, NONE);
        cursor.key(&mut text, Key::Delete, CONTROL);
        assert_eq!(text, "Grüß");
    }

    #[test]
    fn selections() {
        let mut text = "one two".to_string();
        let mut cursor = Cursor::new(3);
        cursor.key(&mut text, Key::Left, SHIFT);
        cursor.key(&mut text, Key::Left, SHIFT);
        let copied = cursor.key(&mut text, Key::Control('c'), CONTROL);
        assert_eq!(copied, Edited::Copy { text: "ne".into(), cut: false });
        assert_eq!(cursor.range(), 1..3);
        cursor.key(&mut text, Key::Right, NONE);
        assert_eq!(cursor, Cursor::new(3));
        cursor.key(&mut text, Key::Control('a'), CONTROL);
        cursor.key(&mut text, Key::Character('x'), NONE);
        assert_eq!((text.as_str(), cursor.at), ("x", 1));
        assert_eq!(cursor.key(&mut text, Key::Control('x'), CONTROL), Edited::Nothing);
        assert_eq!(cursor.key(&mut text, Key::Control('v'), CONTROL), Edited::Paste);
        assert_eq!(Cursor::word("say äöü.", 6).range(), 4..10);
        assert_eq!(Cursor::word("say", 3).range(), 3..3);
    }

    #[test]
    fn a_foreign_change_does_not_break_the_cursor() {
        let mut cursor = Cursor { at: 9, anchor: 1 };
        cursor.fit("äb");
        assert_eq!(cursor, Cursor { at: 3, anchor: 0 });
    }
}
