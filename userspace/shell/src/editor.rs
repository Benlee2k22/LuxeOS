//! Editing of one line, with a history.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Character(char),
    Enter,
    Backspace,
    Delete,
    Tab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Control(char),
    /// Not a real key: something else was written over the line.
    Redraw,
}

/// Turns the bytes from the console into keys.
#[derive(Default)]
pub struct KeyDecoder {
    bytes: Vec<u8>,
}

impl KeyDecoder {
    pub fn push(&mut self, byte: u8) -> Option<Key> {
        self.bytes.push(byte);
        let key = match self.bytes[..] {
            [b'\r' | b'\n'] => Key::Enter,
            [0x08 | 0x7f] => Key::Backspace,
            [b'\t'] => Key::Tab,
            [0x1b] | [0x1b, b'['] => return None,
            [0x1b, b'[', .., last] if last.is_ascii_digit() && self.bytes.len() < 6 => return None,
            [0x1b, b'[', ref rest @ ..] => {
                let key = match rest {
                    b"A" => Some(Key::Up),
                    b"B" => Some(Key::Down),
                    b"C" => Some(Key::Right),
                    b"D" => Some(Key::Left),
                    b"H" => Some(Key::Home),
                    b"F" => Some(Key::End),
                    b"3~" => Some(Key::Delete),
                    b"9~" => Some(Key::Redraw),
                    _ => None,
                };
                self.bytes.clear();
                return key;
            }
            // Escape alone means nothing. What follows is a key of its own.
            [0x1b, next] => {
                self.bytes.clear();
                return self.push(next);
            }
            [control @ 1..=26] => Key::Control(char::from(control + b'a' - 1)),
            ref bytes => match core::str::from_utf8(bytes) {
                Ok(text) => {
                    let c = text.chars().next().filter(|c| !c.is_control());
                    self.bytes.clear();
                    return c.map(Key::Character);
                }
                Err(e) if e.error_len().is_none() => return None,
                Err(_) => {
                    self.bytes.clear();
                    return None;
                }
            },
        };
        self.bytes.clear();
        Some(key)
    }
}

/// What the shell has to do after a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Redraw,
    Submit(String),
    /// Ctrl+C: forget the line.
    Cancel,
    Complete,
    ClearScreen,
}

/// Most lines to remember.
const LONGEST_HISTORY: usize = 500;

#[derive(Default)]
pub struct Editor {
    text: Vec<char>,
    cursor: usize,
    history: Vec<String>,
    /// The line of the history that is shown, or its length for a new line.
    place: usize,
    /// The new line, while an old one is shown.
    draft: Vec<char>,
    /// Row of the cursor below the start of the prompt when it was last drawn.
    drawn_row: usize,
}

impl Editor {
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Adds a line to the history. Returns whether it is worth keeping: not
    /// empty, not the same again and without a space in front.
    pub fn remember(&mut self, line: &str) -> bool {
        let new = !line.trim().is_empty()
            && !line.starts_with(' ')
            && self.history.last().is_none_or(|last| last != line);
        if new {
            self.history.push(line.into());
            if self.history.len() > LONGEST_HISTORY {
                self.history.remove(0);
            }
        }
        self.place = self.history.len();
        new
    }

    pub fn forget_history(&mut self) {
        self.history.clear();
        self.place = 0;
    }

    /// The text in front of the cursor.
    pub fn before_cursor(&self) -> String {
        self.text[..self.cursor].iter().collect()
    }

    /// Replaces the text from a byte position up to the cursor.
    pub fn replace_from(&mut self, start: usize, new: &str) {
        let before = self.before_cursor();
        let start = before.get(..start).map_or(self.cursor, |text| text.chars().count());
        self.text.splice(start..self.cursor, new.chars());
        self.cursor = start + new.chars().count();
    }

    pub fn push(&mut self, key: Key) -> Action {
        match key {
            Key::Character(c) => {
                self.text.insert(self.cursor, c);
                self.cursor += 1;
            }
            Key::Enter => {
                let line = self.text.iter().collect();
                self.reset();
                return Action::Submit(line);
            }
            Key::Redraw => self.drawn_row = 0,
            Key::Tab => return Action::Complete,
            Key::Control('c') => {
                self.reset();
                return Action::Cancel;
            }
            Key::Control('l') => return Action::ClearScreen,
            Key::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.cursor);
            }
            Key::Delete | Key::Control('d') if self.cursor < self.text.len() => {
                self.text.remove(self.cursor);
            }
            Key::Left if self.cursor > 0 => self.cursor -= 1,
            Key::Right if self.cursor < self.text.len() => self.cursor += 1,
            Key::Home | Key::Control('a') => self.cursor = 0,
            Key::End | Key::Control('e') => self.cursor = self.text.len(),
            Key::Control('u') => {
                self.text.drain(..self.cursor);
                self.cursor = 0;
            }
            Key::Control('k') => self.text.truncate(self.cursor),
            Key::Control('w') => {
                let before = &self.text[..self.cursor];
                let end = before.iter().rposition(|&c| c != ' ').map_or(0, |at| at + 1);
                let start = before[..end].iter().rposition(|&c| c == ' ').map_or(0, |at| at + 1);
                self.text.drain(start..self.cursor);
                self.cursor = start;
            }
            Key::Up if self.place > 0 => self.show(self.place - 1),
            Key::Down if self.place < self.history.len() => self.show(self.place + 1),
            _ => return Action::Nothing,
        }
        Action::Redraw
    }

    fn reset(&mut self) {
        self.text.clear();
        self.draft.clear();
        self.cursor = 0;
        self.place = self.history.len();
    }

    fn show(&mut self, place: usize) {
        if self.place == self.history.len() {
            self.draft = core::mem::take(&mut self.text);
        }
        self.place = place;
        self.text = match self.history.get(place) {
            Some(line) => line.chars().collect(),
            None => core::mem::take(&mut self.draft),
        };
        self.cursor = self.text.len();
    }

    /// The next drawing starts on a new line instead of over the last one.
    pub fn start_over(&mut self) {
        self.drawn_row = 0;
    }

    /// Returns what to write to the console to show prompt and text. `length`
    /// is the number of visible characters in the prompt.
    pub fn draw(&mut self, prompt: &str, length: usize, columns: usize) -> String {
        let columns = columns.max(length + 1);
        let mut out = String::new();
        if self.drawn_row > 0 {
            out.push_str(&format!("\x1b[{}A", self.drawn_row));
        }
        out.push_str("\r\x1b[J");
        out.push_str(prompt);
        // Break long lines ourselves, so that every position is known.
        for (index, &c) in self.text.iter().enumerate() {
            out.push(c);
            if (length + index + 1).is_multiple_of(columns) {
                out.push_str("\r\n");
            }
        }
        let end = length + self.text.len();
        let place = length + self.cursor;
        let up = end / columns - place / columns;
        if up > 0 {
            out.push_str(&format!("\x1b[{up}A"));
        }
        out.push('\r');
        if !place.is_multiple_of(columns) {
            out.push_str(&format!("\x1b[{}C", place % columns));
        }
        self.drawn_row = place / columns;
        out
    }

    /// Returns what to write to move behind the text, for output that has to
    /// start below it.
    pub fn end_of_text(&self, length: usize, columns: usize) -> String {
        let columns = columns.max(length + 1);
        let down = (length + self.text.len()) / columns - self.drawn_row;
        if down > 0 { format!("\x1b[{down}B\r\n") } else { "\r\n".into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_keys(editor: &mut Editor, bytes: &[u8]) -> Vec<Action> {
        let mut decoder = KeyDecoder::default();
        bytes.iter().filter_map(|&b| decoder.push(b)).map(|key| editor.push(key)).collect()
    }

    fn text(editor: &Editor) -> String {
        editor.text.iter().collect()
    }

    #[test]
    fn editing_in_the_middle() {
        let mut e = Editor::default();
        type_keys(&mut e, "wörld\x1b[Hhello \x1b[C\x1b[3~\x7fw".as_bytes());
        assert_eq!(text(&e), "hello wrld");
        type_keys(&mut e, b"\x05 again\x17\x17");
        assert_eq!(text(&e), "hello ");
        type_keys(&mut e, b"\x1b[D\x1b[D\x0b\x15x");
        assert_eq!(text(&e), "x");
        assert_eq!(type_keys(&mut e, b"\r"), [Action::Submit("x".into())]);
        assert_eq!(text(&e), "");
    }

    #[test]
    fn history_keeps_the_new_line() {
        let mut e = Editor::default();
        for (line, kept) in [("one", true), ("two", true), ("two", false), (" secret", false)] {
            assert_eq!(e.remember(line), kept);
        }
        type_keys(&mut e, b"dra\x1b[A");
        assert_eq!(text(&e), "two");
        type_keys(&mut e, b"\x1b[A\x1b[A");
        assert_eq!(text(&e), "one");
        type_keys(&mut e, b"\x1b[B\x1b[B\x1b[Bft");
        assert_eq!(text(&e), "draft");
    }

    #[test]
    fn completion_replaces_the_last_word() {
        let mut e = Editor::default();
        type_keys(&mut e, "é li x\x1b[D\x1b[D".as_bytes());
        assert_eq!(e.before_cursor(), "é li");
        e.replace_from(3, "list ");
        assert_eq!(text(&e), "é list  x");
        assert_eq!(e.before_cursor(), "é list ");
    }

    #[test]
    fn long_lines_know_their_rows() {
        let mut e = Editor::default();
        type_keys(&mut e, b"abcdefgh");
        // Prompt of 2 in 5 columns: "> abc", "defgh", "".
        let first = e.draw("> ", 2, 5);
        assert!(first.starts_with("\r\x1b[J> abc\r\ndefgh\r\n"));
        assert_eq!(e.drawn_row, 2);
        type_keys(&mut e, b"\x1b[H");
        assert!(e.draw("> ", 2, 5).starts_with("\x1b[2A\r"));
        assert_eq!(e.drawn_row, 0);
        assert_eq!(e.end_of_text(2, 5), "\x1b[2B\r\n");
    }

    #[test]
    fn any_bytes_are_accepted() {
        let mut e = Editor::default();
        let mut decoder = KeyDecoder::default();
        let mut random = 11u64;
        for _ in 0..200_000 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            if let Some(key) = decoder.push((random >> 40) as u8)
                && let Action::Submit(line) = e.push(key)
            {
                e.remember(&line);
            }
            assert!(e.cursor <= e.text.len() && decoder.bytes.len() < 7);
        }
        e.draw("> ", 2, 7);
    }
}
