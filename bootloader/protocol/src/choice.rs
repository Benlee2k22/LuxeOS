//! Which of the two copies of Luxe OS starts.
//!
//! An update goes into the copy that is not running. It gets a few tries, and
//! only once it has really started it becomes the normal one. Until then, the
//! old copy stays as it is and starts again if the new one does not work.
//!
//! The choice is kept in two files of one sector each. A change replaces the
//! older one, so a power cut leaves at least one that is complete.

use core::fmt::{self, Write};

/// The folders of the copies on the boot partition.
pub const FOLDERS: [&str; 2] = ["luxe/a", "luxe/b"];
pub const FILES: [&str; 2] = ["luxe/choice-1", "luxe/choice-2"];
/// Bytes of such a file.
pub const SIZE: usize = 512;
/// How often a new copy may try to start.
pub const TRIES: u8 = 2;

/// The state of the copy that does not start normally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Other {
    /// Empty, or somebody is writing to it.
    Unfinished,
    /// Works, so that one can go back to it.
    Ready,
    /// Starts next, and has this many tries left.
    Next(u8),
    /// Did not start.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Grows with every change.
    pub number: u32,
    /// The copy that starts normally, 0 or 1.
    pub normal: usize,
    pub other: Other,
}

impl Default for Choice {
    fn default() -> Self {
        Self { number: 0, normal: 0, other: Other::Unfinished }
    }
}

struct Line<'a>(&'a mut [u8]);

impl Write for Line<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let (start, rest) =
            core::mem::take(&mut self.0).split_at_mut_checked(text.len()).ok_or(fmt::Error)?;
        start.copy_from_slice(text.as_bytes());
        self.0 = rest;
        Ok(())
    }
}

/// Finds out whether a file was written completely.
fn checksum(bytes: &[u8]) -> u32 {
    // FNV-1a.
    bytes.iter().fold(0x811c_9dc5, |sum, &b| (sum ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

impl Choice {
    pub fn parse(file: &[u8]) -> Option<Self> {
        let text = core::str::from_utf8(file.get(..SIZE)?).ok()?;
        let (text, sum) = text.split_once(" check ")?;
        if u32::from_str_radix(sum.get(..8)?, 16) != Ok(checksum(text.as_bytes())) {
            return None;
        }
        let mut words = text.strip_prefix("Luxe OS starts ")?.split(' ');
        let normal = match words.next()? {
            "a" => 0,
            "b" => 1,
            _ => return None,
        };
        let mut number = || words.next()?.parse::<u32>().ok();
        let (state, tries, number) = (number()?, number()?, number()?);
        let other = match state {
            0 => Other::Unfinished,
            1 => Other::Ready,
            2 => Other::Next(tries.min(u32::from(TRIES)) as u8),
            3 => Other::Failed,
            _ => return None,
        };
        Some(Self { number, normal, other })
    }

    pub fn write(&self) -> [u8; SIZE] {
        let (state, tries) = match self.other {
            Other::Unfinished => (0, 0),
            Other::Ready => (1, 0),
            Other::Next(tries) => (2, tries),
            Other::Failed => (3, 0),
        };
        let mut file = [b' '; SIZE];
        let normal = if self.normal == 0 { "a" } else { "b" };
        let mut line = Line(&mut file);
        // This always fits.
        let _ = write!(line, "Luxe OS starts {normal} {state} {tries} {}", self.number);
        let end = SIZE - line.0.len();
        let sum = checksum(&file[..end]);
        let _ = writeln!(Line(&mut file[end..]), " check {sum:08x}");
        file
    }

    /// The newer of two files, and the place for the next change.
    pub fn newest(files: [Option<Self>; 2]) -> (Self, usize) {
        match files {
            [Some(a), Some(b)] if a.number >= b.number => (a, 1),
            [Some(a), None] => (a, 1),
            [_, Some(b)] => (b, 0),
            [None, None] => (Self::default(), 0),
        }
    }

    /// The same choice with another state of the other copy.
    pub fn with(self, other: Other) -> Self {
        Self { number: self.number.wrapping_add(1), other, ..self }
    }

    /// What to do at the start of the computer: which copy starts, and the
    /// choice that must be written before that, if it changes.
    pub fn start(self) -> (usize, Option<Self>) {
        match self.other {
            Other::Next(0) => (self.normal, Some(self.with(Other::Failed))),
            Other::Next(tries) => (1 - self.normal, Some(self.with(Other::Next(tries - 1)))),
            _ => (self.normal, None),
        }
    }

    /// What follows once a copy has really started.
    pub fn keep(self, running: usize) -> Option<Self> {
        (running != self.normal).then(|| Self { normal: running, ..self.with(Other::Ready) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_back_the_same() {
        let others = [Other::Unfinished, Other::Ready, Other::Next(2), Other::Failed];
        for (index, other) in others.into_iter().enumerate() {
            let choice = Choice { number: 4_000_000_000, normal: index % 2, other };
            let file = choice.write();
            assert_eq!(Choice::parse(&file), Some(choice));
            for at in 0..file.iter().position(|&b| b == b'\n').unwrap() {
                let mut bad = file;
                bad[at] ^= 1;
                assert_ne!(Choice::parse(&bad), Some(choice), "{at}");
            }
        }
        assert_eq!(Choice::parse(&[0; SIZE]), None);
        assert_eq!(Choice::parse(b"Luxe OS"), None);
    }

    #[test]
    fn a_new_copy_that_never_starts_gives_up() {
        let mut choice = Choice { number: 7, normal: 0, other: Other::Next(TRIES) };
        let mut started = Vec::new();
        for _ in 0..4 {
            let (copy, change) = choice.start();
            started.push(copy);
            choice = change.unwrap_or(choice);
        }
        assert_eq!(started, [1, 1, 0, 0]);
        assert_eq!((choice.normal, choice.other), (0, Other::Failed));
        assert_eq!(choice.keep(0), None);
    }

    #[test]
    fn a_new_copy_that_starts_stays() {
        let choice = Choice { number: 7, normal: 0, other: Other::Next(TRIES) };
        let (copy, change) = choice.start();
        let kept = change.unwrap().keep(copy).unwrap();
        assert_eq!((kept.number, kept.normal, kept.other), (9, 1, Other::Ready));
        assert_eq!(kept.start(), (1, None));
        // And back again.
        assert_eq!(kept.with(Other::Next(TRIES)).start().0, 0);
    }

    #[test]
    fn the_older_file_is_replaced() {
        let choice = |number| Some(Choice { number, ..Choice::default() });
        assert_eq!(Choice::newest([choice(4), choice(5)]), (choice(5).unwrap(), 0));
        assert_eq!(Choice::newest([choice(6), choice(5)]), (choice(6).unwrap(), 1));
        assert_eq!(Choice::newest([None, choice(5)]).1, 0);
        assert_eq!(Choice::newest([choice(5), None]).1, 1);
        assert_eq!(Choice::newest([None, None]), (Choice::default(), 0));
    }
}
