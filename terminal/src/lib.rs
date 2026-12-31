//! A text screen: takes the output of programs and keeps what is visible.
//!
//! Understands UTF-8 and the common control sequences for colours, the cursor
//! and clearing. Drawing is somebody else's job.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod utf8;

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub use utf8::Utf8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Normal,
    /// For things of less importance.
    Quiet,
    Accent,
    /// A lighter accent that is easier to read.
    Soft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub character: char,
    pub style: Style,
}

const EMPTY: Cell = Cell { character: ' ', style: Style::Normal };
const TAB: usize = 8;
/// Numbers in one control sequence. More are ignored.
const PARAMETERS: usize = 8;

enum State {
    Text,
    /// After ESC.
    Escape,
    /// After ESC and `[`.
    Sequence {
        numbers: [usize; PARAMETERS],
        count: usize,
    },
}

pub struct Terminal {
    width: usize,
    height: usize,
    /// Everything that is kept, oldest first. The last `height` are the screen.
    lines: VecDeque<Vec<Cell>>,
    /// Most lines to keep above the screen.
    history: usize,
    column: usize,
    row: usize,
    style: Style,
    state: State,
    utf8: Utf8,
    /// How many lines the view is scrolled up.
    scrolled: usize,
}

impl Terminal {
    pub fn new(width: usize, height: usize, history: usize) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        Self {
            width,
            height,
            lines: (0..height).map(|_| Vec::new()).collect(),
            history,
            column: 0,
            row: 0,
            style: Style::Normal,
            state: State::Text,
            utf8: Utf8::default(),
            scrolled: 0,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Shows more or fewer rows. The last ones stay in view.
    pub fn set_height(&mut self, height: usize) {
        let height = height.max(1);
        while self.height > height {
            // Give up empty rows at the end first.
            if self.row + 1 < self.height {
                self.lines.pop_back();
            } else {
                self.row -= 1;
            }
            self.height -= 1;
        }
        while self.height < height {
            // Older lines come back into view.
            if self.lines.len() > self.height {
                self.row += 1;
            } else {
                self.lines.push_back(Vec::new());
            }
            self.height += 1;
        }
        while self.lines.len() > self.height + self.history {
            self.lines.pop_front();
        }
        self.scrolled = 0;
    }

    /// The cells of a visible row. Cells after the end are empty.
    pub fn visible(&self, row: usize) -> &[Cell] {
        let first = self.lines.len() - self.height - self.scrolled;
        self.lines.get(first + row).map_or(&[], Vec::as_slice)
    }

    /// Column and row of the cursor, or `None` while it is out of view.
    pub fn cursor(&self) -> Option<(usize, usize)> {
        let row = self.row + self.scrolled;
        (row < self.height).then_some((self.column.min(self.width - 1), row))
    }

    /// Scrolls the view up by some lines, or down for negative numbers.
    /// Returns whether it moved.
    pub fn scroll(&mut self, lines: isize) -> bool {
        let limit = self.lines.len() - self.height;
        let new = self.scrolled.saturating_add_signed(lines).min(limit);
        core::mem::replace(&mut self.scrolled, new) != new
    }

    pub fn scroll_to_end(&mut self) -> bool {
        core::mem::take(&mut self.scrolled) != 0
    }

    /// The text of a visible row, without spaces at the end.
    pub fn text(&self, row: usize) -> String {
        let text: String = self.visible(row).iter().map(|cell| cell.character).collect();
        text.trim_end().into()
    }

    pub fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            let (first, second) = self.utf8.push(byte);
            for c in [first, second].into_iter().flatten() {
                self.put(c);
            }
        }
    }

    fn put(&mut self, c: char) {
        match core::mem::replace(&mut self.state, State::Text) {
            State::Text => match c {
                '\x1b' => self.state = State::Escape,
                '\n' => self.new_line(),
                '\r' => self.column = 0,
                '\t' => {
                    self.column = (self.column / TAB + 1).saturating_mul(TAB).min(self.width - 1);
                }
                '\x08' => self.column = self.column.min(self.width).saturating_sub(1),
                c if c.is_control() => {}
                c => self.print(c),
            },
            State::Escape if c == '[' => {
                self.state = State::Sequence { numbers: [0; PARAMETERS], count: 0 };
            }
            State::Escape => {}
            State::Sequence { mut numbers, mut count } => match c {
                '0'..='9' => {
                    if let Some(number) = numbers.get_mut(count) {
                        *number = (*number * 10 + (c as usize - '0' as usize)).min(9999);
                    }
                    self.state = State::Sequence { numbers, count };
                }
                ';' => {
                    count = (count + 1).min(PARAMETERS);
                    self.state = State::Sequence { numbers, count };
                }
                '@'..='~' => self.command(c, &numbers[..(count + 1).min(PARAMETERS)]),
                // Private markers such as '?' belong to sequences we ignore.
                ' '..='?' => self.state = State::Sequence { numbers, count: PARAMETERS },
                _ => {}
            },
        }
    }

    fn command(&mut self, command: char, numbers: &[usize]) {
        let number = |index: usize| numbers.get(index).copied().unwrap_or(0);
        let distance = number(0).max(1);
        match command {
            'A' => self.row = self.row.saturating_sub(distance),
            'B' => self.row = (self.row + distance).min(self.height - 1),
            'C' => self.column = (self.column + distance).min(self.width - 1),
            'D' => self.column = self.column.min(self.width - 1).saturating_sub(distance),
            'G' => self.column = (distance - 1).min(self.width - 1),
            'H' => {
                self.row = (distance - 1).min(self.height - 1);
                self.column = (number(1).max(1) - 1).min(self.width - 1);
            }
            'J' => match number(0) {
                0 => {
                    self.erase_line_end();
                    for row in self.row + 1..self.height {
                        self.line(row).clear();
                    }
                }
                2 => (0..self.height).for_each(|row| self.line(row).clear()),
                // The lines above the screen as well.
                3 => _ = self.lines.drain(..self.lines.len() - self.height),
                _ => {}
            },
            'K' => self.erase_line_end(),
            'm' => numbers.iter().for_each(|&number| {
                self.style = match number {
                    0 | 39 => Style::Normal,
                    2 | 90 => Style::Quiet,
                    35 => Style::Accent,
                    95 => Style::Soft,
                    _ => self.style,
                }
            }),
            _ => {}
        }
        self.scrolled = self.scrolled.min(self.lines.len() - self.height);
    }

    fn line(&mut self, row: usize) -> &mut Vec<Cell> {
        let at = self.lines.len() - self.height + row;
        &mut self.lines[at]
    }

    fn erase_line_end(&mut self) {
        let (row, column) = (self.row, self.column);
        self.line(row).truncate(column);
    }

    fn print(&mut self, character: char) {
        // The cursor waits behind the last column until something follows.
        if self.column >= self.width {
            self.new_line();
        }
        let (row, column) = (self.row, self.column);
        let cell = Cell { character, style: self.style };
        let line = self.line(row);
        if line.len() <= column {
            line.resize(column + 1, EMPTY);
        }
        line[column] = cell;
        self.column += 1;
    }

    fn new_line(&mut self) {
        self.column = 0;
        if self.row + 1 < self.height {
            self.row += 1;
            return;
        }
        let mut new = vec![];
        if self.lines.len() >= self.height + self.history {
            // Use the memory of the oldest line again.
            new = self.lines.pop_front().unwrap_or_default();
            new.clear();
        } else if self.scrolled > 0 {
            // Keep the view where the reader left it.
            self.scrolled += 1;
        }
        self.lines.push_back(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(terminal: &Terminal) -> Vec<String> {
        (0..terminal.height()).map(|row| terminal.text(row)).collect()
    }

    #[test]
    fn text_wraps_and_scrolls() {
        let mut t = Terminal::new(5, 3, 2);
        t.write("abcde".as_bytes());
        assert_eq!(t.cursor(), Some((4, 0)), "a full line does not scroll yet");
        t.write("fg\nh\ni\nj".as_bytes());
        assert_eq!(screen(&t), ["h", "i", "j"]);
        assert!(t.scroll(1));
        assert_eq!(screen(&t), ["fg", "h", "i"]);
        assert_eq!(t.cursor(), None);
        assert!(t.scroll(100) && !t.scroll(100));
        assert_eq!(screen(&t), ["abcde", "fg", "h"]);
        t.write(b"\nk\nl\nm\nn");
        assert!(t.scroll_to_end());
        assert_eq!(screen(&t), ["l", "m", "n"]);
    }

    #[test]
    fn scrolled_views_stay_in_place() {
        let mut t = Terminal::new(5, 2, 100);
        t.write(b"1\n2\n3\n4");
        t.scroll(1);
        assert_eq!(screen(&t), ["2", "3"]);
        t.write(b"\n5\n6");
        assert_eq!(screen(&t), ["2", "3"]);
    }

    #[test]
    fn the_height_can_change() {
        let mut t = Terminal::new(5, 3, 10);
        t.write(b"1\n2\n3\n4\n5");
        t.set_height(2);
        assert_eq!((screen(&t), t.cursor()), (vec!["4".into(), "5".into()], Some((1, 1))));
        t.set_height(4);
        assert_eq!((screen(&t).join(""), t.cursor()), ("2345".into(), Some((1, 3))));
        t.write(b"\x1b[H\x1b[2J\x1b[3Jab");
        t.set_height(6);
        t.set_height(2);
        assert_eq!((screen(&t), t.cursor()), (vec!["ab".into(), "".into()], Some((2, 0))));
    }

    #[test]
    fn cursor_and_clearing() {
        let mut t = Terminal::new(10, 3, 5);
        t.write(b"hello\r\nworld\x1b[A\x1b[3D\x1b[KX");
        assert_eq!(screen(&t), ["heX", "world", ""]);
        t.write(b"\x1b[2;3Hzz\x1b[J");
        assert_eq!(screen(&t), ["heX", "wozz", ""]);
        t.write(b"\x1b[H\x1b[2J\tq\x08r");
        assert_eq!(screen(&t), ["        r", "", ""]);
        t.write(b"\n\n\n\n\x1b[3J");
        assert!(!t.scroll(1));
    }

    #[test]
    fn styles_apply_to_what_follows() {
        let mut t = Terminal::new(10, 1, 0);
        t.write("a\x1b[95mb\x1b[2;35mc\x1b[0;1md\x1b[me".as_bytes());
        let styles: Vec<_> = t.visible(0).iter().map(|cell| cell.style).collect();
        use Style::*;
        assert_eq!(styles, [Normal, Soft, Accent, Normal, Normal]);
    }

    #[test]
    fn unknown_sequences_leave_nothing_behind() {
        let mut t = Terminal::new(20, 1, 0);
        t.write("a\x1b[?25lb\x1b[1;2;3;4;5;6;7;8;9;10;11mc\x1b7d\x07\u{e9}".as_bytes());
        assert_eq!(t.text(0), "abcdé");
    }

    #[test]
    fn any_bytes_are_accepted() {
        let mut t = Terminal::new(7, 4, 9);
        let mut random = 3u64;
        for _ in 0..300_000 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let value = (random >> 33) as usize;
            // Make control sequences more likely than they would be.
            let byte = match value % 7 {
                0 => 0x1b,
                1 => b'[',
                2 => b"ABCDGHJKm;019"[value / 7 % 13],
                _ => (value / 7) as u8,
            };
            t.write(&[byte]);
            if value.is_multiple_of(50) {
                t.scroll((value / 50 % 9) as isize - 4);
            }
            assert!(t.lines.len() <= 13 && t.lines.len() >= 4);
            assert!(t.cursor().is_none_or(|(x, y)| x < 7 && y < 4));
            assert!((0..4).all(|row| t.visible(row).len() <= 7));
        }
    }
}
