//! A long text that somebody works on: lines that fit the window, undo and
//! searching.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use luxe_abi::{Key, Modifiers};
use luxe_graphics::Typeface;

use crate::editing::{Cursor, Edited};

/// One change, with everything that is needed to take it back.
struct Change {
    at: usize,
    removed: String,
    inserted: String,
    before: Cursor,
    after: Cursor,
    /// Versions of the text before and after.
    versions: (u64, u64),
}

/// Older changes are forgotten.
const MOST_CHANGES: usize = 1000;

/// Font, size and width of a line, in pixels.
pub struct Measure<'a> {
    pub face: &'a mut Typeface,
    pub size: u16,
    pub width: i32,
}

#[derive(Default)]
pub struct Document {
    text: String,
    pub cursor: Cursor,
    /// What each line on the screen shows, without the line end.
    lines: Vec<Range<usize>>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    /// The next typed letter belongs to the last change.
    is_typing: bool,
    /// Every state of the text has its own number, so that it is known whether
    /// this one was saved.
    version: u64,
    newest: u64,
    /// Where the cursor wants to be while it moves up and down.
    wanted_x: Option<i32>,
}

impl Document {
    pub fn new(text: String) -> Self {
        Self { text, ..Self::default() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn lines(&self) -> &[Range<usize>] {
        &self.lines
    }

    pub fn words(&self) -> usize {
        self.text.split_whitespace().count()
    }

    /// Splits a paragraph into lines that fit.
    fn wrap(text: &str, paragraph: Range<usize>, measure: &mut Measure) -> Vec<Range<usize>> {
        let mut lines = Vec::new();
        let mut start = paragraph.start;
        loop {
            let rest = &text[start..paragraph.end];
            let fits = measure.face.fit(rest, measure.size, measure.width);
            if fits >= rest.len() {
                lines.push(start..paragraph.end);
                return lines;
            }
            // At least one character, and whole words if there are any.
            let first = rest.chars().next().map_or(1, char::len_utf8);
            let mut end = match rest[..fits].rfind([' ', '\t', '-']) {
                Some(space) => space + 1,
                None => fits.max(first),
            };
            // A space that does not fit any more stays at the end of the line.
            if fits < rest.len() && rest[fits..].starts_with(' ') {
                end = fits + 1;
            }
            lines.push(start..start + end);
            start += end;
        }
    }

    /// Splits all of the text, for a new width.
    pub fn arrange(&mut self, measure: &mut Measure) {
        self.lines = Vec::new();
        let mut start = 0;
        for paragraph in self.text.split('\n') {
            let end = start + paragraph.len();
            self.lines.extend(Self::wrap(&self.text, start..end, measure));
            start = end + 1;
        }
    }

    /// Splits only the paragraphs again that have changed.
    fn arrange_part(&mut self, at: usize, removed: usize, inserted: usize, measure: &mut Measure) {
        if self.lines.is_empty() {
            return self.arrange(measure);
        }
        let start = self.text[..at].rfind('\n').map_or(0, |place| place + 1);
        let new_end = at + inserted;
        let new_end = self.text[new_end..].find('\n').map_or(self.text.len(), |n| new_end + n);
        let old_end = new_end + removed - inserted;
        let first = self.lines.partition_point(|line| line.start < start);
        let last = self.lines.partition_point(|line| line.start <= old_end);
        let mut new = Vec::new();
        let mut from = start;
        for paragraph in self.text[start..new_end].split('\n') {
            let end = from + paragraph.len();
            new.extend(Self::wrap(&self.text, from..end, measure));
            from = end + 1;
        }
        let count = new.len();
        self.lines.splice(first..last, new);
        for line in &mut self.lines[first + count..] {
            *line = line.start + inserted - removed..line.end + inserted - removed;
        }
    }

    fn new_version(&mut self) -> u64 {
        self.newest += 1;
        self.version = self.newest;
        self.newest
    }

    /// Replaces a part and remembers how to take that back.
    fn replace(&mut self, range: Range<usize>, new: &str, after: Cursor, measure: &mut Measure) {
        let (at, length) = (range.start, range.len());
        let removed = self.text[range.clone()].into();
        self.text.replace_range(range, new);
        let versions = (self.version, self.new_version());
        let before = self.cursor;
        let change = Change { at, removed, inserted: new.into(), before, after, versions };
        self.cursor = after;
        self.redo.clear();
        if self.undo.len() >= MOST_CHANGES {
            self.undo.remove(0);
        }
        self.undo.push(change);
        self.is_typing = false;
        self.wanted_x = None;
        self.arrange_part(at, length, new.len(), measure);
    }

    pub fn insert(&mut self, new: &str, measure: &mut Measure) {
        let range = self.cursor.range();
        let after = Cursor::new(range.start + new.len());
        // Letters of one word are one change.
        let joins = self.is_typing
            && range.is_empty()
            && new.chars().all(char::is_alphanumeric)
            && self.undo.last().is_some_and(|last| last.at + last.inserted.len() == range.start);
        if joins {
            let version = self.new_version();
            let Some(last) = self.undo.last_mut() else { return };
            last.versions.1 = version;
            last.inserted.push_str(new);
            last.after = after;
            self.text.insert_str(range.start, new);
            self.cursor = after;
            self.arrange_part(range.start, 0, new.len(), measure);
        } else {
            self.replace(range, new, after, measure);
        }
        self.is_typing = new.chars().count() == 1;
    }

    /// Takes back the last change, or does it again.
    pub fn go_back(&mut self, again: bool, measure: &mut Measure) -> bool {
        let list = if again { &mut self.redo } else { &mut self.undo };
        let Some(change) = list.pop() else { return false };
        let (old, new, cursor) = if again {
            (&change.removed, &change.inserted, change.after)
        } else {
            (&change.inserted, &change.removed, change.before)
        };
        self.text.replace_range(change.at..change.at + old.len(), new);
        self.cursor = cursor;
        self.version = if again { change.versions.1 } else { change.versions.0 };
        self.is_typing = false;
        self.wanted_x = None;
        let (at, removed, inserted) = (change.at, old.len(), new.len());
        if again { &mut self.undo } else { &mut self.redo }.push(change);
        self.arrange_part(at, removed, inserted, measure);
        true
    }

    /// The line on the screen that a place is in.
    pub fn line_of(&self, at: usize) -> usize {
        self.lines.partition_point(|line| line.start <= at).saturating_sub(1)
    }

    /// Distance of a place from the left, in pixels.
    pub fn x_of(&self, line: usize, at: usize, measure: &mut Measure) -> i32 {
        let Some(range) = self.lines.get(line) else { return 0 };
        measure
            .face
            .measure(&self.text[range.start..at.clamp(range.start, range.end)], measure.size)
    }

    /// The place that is nearest to a point in a line.
    pub fn place_at(&self, line: usize, x: i32, measure: &mut Measure) -> usize {
        let Some(range) = self.lines.get(line.min(self.lines.len().saturating_sub(1))) else {
            return 0;
        };
        let text = &self.text[range.clone()];
        let before = measure.face.fit(text, measure.size, x.max(0));
        let Some(next) = text[before..].chars().next() else { return range.end };
        let after = before + next.len_utf8();
        let mut width = |end: usize| measure.face.measure(&text[..end], measure.size);
        let nearest = if x - width(before) > width(after) - x { after } else { before };
        // The end of a line that goes on is the start of the next one.
        let goes_on = range.end < self.text.len() && !self.text[range.end..].starts_with('\n');
        if goes_on && nearest == text.len() {
            return range.end - text.chars().next_back().map_or(0, char::len_utf8);
        }
        range.start + nearest
    }

    /// Carries out a key. `page` is the number of lines in the window.
    pub fn key(
        &mut self,
        key: Key,
        modifiers: Modifiers,
        page: usize,
        measure: &mut Measure,
    ) -> Edited {
        let extend = modifiers.shift;
        let line = self.line_of(self.cursor.at);
        let last = self.lines.len().saturating_sub(1);
        let up_or_down = match key {
            Key::Up => Some(line.checked_sub(1)),
            Key::Down => Some((line < last).then_some(line + 1)),
            Key::PageUp => Some((line > 0).then(|| line.saturating_sub(page))),
            Key::PageDown => Some((line < last).then(|| (line + page).min(last))),
            _ => None,
        };
        if let Some(target) = up_or_down {
            let x = match self.wanted_x {
                Some(x) => x,
                None => self.x_of(line, self.cursor.at, measure),
            };
            let at = match target {
                Some(line) => self.place_at(line, x, measure),
                // Beyond the first and last line there are only the ends.
                None if matches!(key, Key::Up | Key::PageUp) => 0,
                None => self.text.len(),
            };
            self.cursor.move_to(at, extend);
            self.wanted_x = Some(x);
            self.is_typing = false;
            return Edited::Moved;
        }
        match key {
            Key::Home | Key::End => {
                let range = self.lines.get(line).cloned().unwrap_or(0..0);
                let at = match (key, modifiers.control) {
                    (Key::Home, true) => 0,
                    (_, true) => self.text.len(),
                    (Key::Home, false) => range.start,
                    (_, false) if line < last && range.end == self.lines[line + 1].start => {
                        // Stay in this line, before the space at its end.
                        range.end.saturating_sub(1).max(range.start)
                    }
                    (_, false) => range.end,
                };
                self.cursor.move_to(at, extend);
                self.wanted_x = None;
                self.is_typing = false;
                return Edited::Moved;
            }
            Key::Enter => {
                self.insert("\n", measure);
                return Edited::Changed;
            }
            Key::Tab => {
                self.insert("\t", measure);
                return Edited::Changed;
            }
            Key::Character(c) => {
                self.insert(c.encode_utf8(&mut [0; 4]), measure);
                return Edited::Changed;
            }
            Key::Control('z') => {
                let has_changed = self.go_back(extend, measure);
                return if has_changed { Edited::Changed } else { Edited::Nothing };
            }
            Key::Control('y') => {
                let has_changed = self.go_back(true, measure);
                return if has_changed { Edited::Changed } else { Edited::Nothing };
            }
            _ => {}
        }
        // Deleting works on the words around the cursor, so the selection says
        // what goes, and the text itself is changed only once.
        if matches!(key, Key::Backspace | Key::Delete | Key::Control('x')) {
            if !self.cursor.has_selection() {
                let motion = match key {
                    Key::Backspace => Key::Left,
                    Key::Delete => Key::Right,
                    _ => return Edited::Nothing,
                };
                let before = self.cursor;
                let modifiers = Modifiers { shift: true, ..modifiers };
                self.cursor.key(&mut self.text, motion, modifiers);
                if !self.cursor.has_selection() {
                    return Edited::Nothing;
                }
                let range = self.cursor.range();
                self.cursor = before;
                self.replace(range.clone(), "", Cursor::new(range.start), measure);
                return Edited::Changed;
            }
            let range = self.cursor.range();
            let text = self.text[range.clone()].into();
            self.replace(range.clone(), "", Cursor::new(range.start), measure);
            return match key {
                Key::Control('x') => Edited::Copy { text, cut: true },
                _ => Edited::Changed,
            };
        }
        // Only keys that move the cursor or copy are left.
        self.wanted_x = None;
        self.is_typing = false;
        self.cursor.key(&mut self.text, key, modifiers)
    }

    /// Selects the next place with this text, from the cursor on and then from
    /// the start. Upper and lower case are the same.
    pub fn find(&mut self, wanted: &str, back: bool) -> bool {
        let all = self.all_places(wanted);
        let range = self.cursor.range();
        let next = if back {
            all.iter().rev().find(|&&at| at < range.start).or(all.last())
        } else {
            all.iter().find(|&&at| at >= range.end).or(all.first())
        };
        let Some(&at) = next else { return false };
        let length: usize =
            self.text[at..].chars().zip(wanted.chars()).map(|(c, _)| c.len_utf8()).sum();
        self.cursor = Cursor { at: at + length, anchor: at };
        true
    }

    /// Every place where a text starts.
    pub fn all_places(&self, wanted: &str) -> Vec<usize> {
        let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
        let wanted: Vec<char> = wanted.chars().map(lower).collect();
        let Some(&first) = wanted.first() else { return vec![] };
        let mut places = Vec::new();
        let mut free_from = 0;
        for (at, c) in self.text.char_indices() {
            if at < free_from || lower(c) != first {
                continue;
            }
            let mut rest = self.text[at..].char_indices();
            if wanted.iter().all(|&w| rest.next().is_some_and(|(_, c)| lower(c) == w)) {
                places.push(at);
                free_from = at + rest.next().map_or(self.text.len(), |(end, _)| end);
            }
        }
        places
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers { shift: false, control: false, alt: false, system: false };

    fn face() -> Typeface {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/fonts/source/Inter-Regular.ttf");
        Typeface::parse(std::fs::read(path).unwrap()).unwrap()
    }

    fn shown(document: &Document) -> Vec<&str> {
        document.lines().iter().map(|line| &document.text()[line.clone()]).collect()
    }

    #[test]
    fn long_lines_are_split_between_words() {
        let mut face = face();
        let mut measure = Measure { face: &mut face, size: 14, width: 105 };
        let mut document =
            Document::new("More performance, less\n\nnoooooooooooooooooooise".into());
        document.arrange(&mut measure);
        let lines = shown(&document);
        assert_eq!(lines[..4], ["More ", "performance, ", "less", ""]);
        assert!(lines.len() > 5, "{lines:?}");
        assert!(lines[4..].concat() == "noooooooooooooooooooise");
        assert_eq!(document.line_of(0), 0);
        assert_eq!(document.line_of(5), 1);
        // Down goes through all lines and to the end.
        for _ in 0..lines.len() + 1 {
            document.key(Key::Down, NONE, 5, &mut measure);
        }
        assert_eq!(document.cursor.at, document.text().len());
    }

    #[test]
    fn undo_knows_what_was_saved() {
        let mut face = face();
        let mut measure = Measure { face: &mut face, size: 14, width: 300 };
        let mut document = Document::new("one".into());
        document.arrange(&mut measure);
        document.key(Key::End, NONE, 5, &mut measure);
        let start = document.version();
        for c in " two three".chars() {
            document.key(Key::Character(c), NONE, 5, &mut measure);
        }
        document.key(Key::Control('z'), NONE, 5, &mut measure);
        assert_eq!(document.text(), "one two");
        while document.go_back(false, &mut measure) {}
        assert_eq!((document.text(), document.version()), ("one", start));
        while document.go_back(true, &mut measure) {}
        assert_eq!(document.text(), "one two three");
        document.go_back(false, &mut measure);
        document.key(Key::Character('x'), NONE, 5, &mut measure);
        assert_ne!(document.version(), start);
        assert!(!document.go_back(true, &mut measure));
    }

    #[test]
    fn searching_ignores_case_and_starts_again() {
        let mut document = Document::new("Äpfel, äpfel und Birnen".into());
        assert_eq!(document.all_places("ÄPFEL"), [0, 8]);
        assert!(document.find("äpfel", false));
        assert_eq!(document.cursor.range(), 0..6);
        assert!(document.find("äpfel", false) && document.cursor.range() == (8..14));
        assert!(document.find("äpfel", false) && document.cursor.range() == (0..6));
        assert!(document.find("äpfel", true) && document.cursor.range() == (8..14));
        assert!(!document.find("Kirschen", false) && document.all_places("").is_empty());
        assert_eq!(Document::new("aaaa".into()).all_places("aa"), [0, 2]);
    }

    /// After many random keys, the lines must be the same as if all of the text
    /// had been split again, and undo must lead back to the start.
    #[test]
    fn random_changes_keep_lines_and_history_right() {
        let mut face = face();
        let mut measure = Measure { face: &mut face, size: 14, width: 120 };
        let start = "The first line is quite long.\n\nShort\n\ttab and äöü\n";
        let mut document = Document::new(start.into());
        document.arrange(&mut measure);
        let mut random = 3u64;
        for step in 0..4000 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let value = (random >> 40) as usize;
            let modifiers =
                Modifiers { shift: value & 1 != 0, control: value & 6 == 0, ..Default::default() };
            let keys = [
                Key::Character('a'),
                Key::Character(' '),
                Key::Character('ß'),
                Key::Enter,
                Key::Backspace,
                Key::Delete,
                Key::Left,
                Key::Right,
                Key::Up,
                Key::Down,
                Key::Home,
                Key::End,
                Key::PageUp,
                Key::Control('z'),
                Key::Control('y'),
                Key::Control('x'),
            ];
            document.key(keys[(value >> 3) % keys.len()], modifiers, 3, &mut measure);
            if step % 9 == 0 {
                document.insert("two\nlines ", &mut measure);
            }
            let lines = document.lines.clone();
            document.arrange(&mut measure);
            assert_eq!(lines, document.lines, "step {step}");
            let line = document.line_of(document.cursor.at);
            let x = document.x_of(line, document.cursor.at, &mut measure);
            let _ = document.place_at(line, x, &mut measure);
        }
        if document.undo.len() < MOST_CHANGES {
            while document.go_back(false, &mut measure) {}
            assert_eq!(document.text(), start);
        }
    }
}
