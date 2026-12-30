//! Long names and the old short names of 8 and 3 characters.

use alloc::string::String;
use alloc::vec::Vec;

/// Characters per entry of a long name.
pub const LONG_PART: usize = 13;
const LONGEST: usize = 255;
/// Positions of the characters in such an entry.
const PLACES: [usize; LONG_PART] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

/// Whether a file or folder can have this name.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.starts_with(' ')
        && !name.ends_with([' ', '.'])
        && name.encode_utf16().count() <= LONGEST
        && !name.chars().any(|c| c.is_control() || "\"*/:<>?\\|".contains(c))
}

pub fn same_name(a: &str, b: &str) -> bool {
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

pub fn is_short_character(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit() || b"!#$%&'()-@^_`{}~".contains(&c)
}

/// Returns the short form if the name is exactly a valid short name.
pub fn exact_short(name: &str) -> Option<[u8; 11]> {
    let (stem, extension) = name.split_once('.').unwrap_or((name, ""));
    let fits = (1..=8).contains(&stem.len())
        && extension.len() <= 3
        && !(extension.is_empty() && name.contains('.'))
        && stem.bytes().chain(extension.bytes()).all(is_short_character);
    fits.then(|| join(stem.as_bytes(), extension.as_bytes()))
}

fn join(stem: &[u8], extension: &[u8]) -> [u8; 11] {
    let mut short = [b' '; 11];
    short[..stem.len()].copy_from_slice(stem);
    short[8..8 + extension.len()].copy_from_slice(extension);
    short
}

/// Finds a short name for a long one that `taken` does not know yet.
pub fn make_short(name: &str, taken: impl Fn(&[u8; 11]) -> bool) -> Option<[u8; 11]> {
    let clean = |text: &str, limit: usize| -> Vec<u8> {
        let allowed = |c: char| {
            let c = c.to_ascii_uppercase();
            u8::try_from(c).ok().filter(|&b| is_short_character(b)).unwrap_or(b'_')
        };
        text.chars().filter(|&c| c != ' ' && c != '.').map(allowed).take(limit).collect()
    };
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, extension),
        _ => (name, ""),
    };
    let mut stem = clean(stem, 8);
    if stem.is_empty() {
        stem.push(b'_');
    }
    let extension = clean(extension, 3);
    let plain = join(&stem, &extension);
    // Without a number only if nothing but upper and lower case was lost.
    if exact_short(&name.to_ascii_uppercase()) == Some(plain) && !taken(&plain) {
        return Some(plain);
    }
    (1..=999_999u32).find_map(|number| {
        let tail = alloc::format!("~{number}");
        let mut numbered = stem.clone();
        numbered.truncate(8 - tail.len());
        numbered.extend(tail.bytes());
        let short = join(&numbered, &extension);
        (!taken(&short)).then_some(short)
    })
}

/// Turns a short name into readable text. `case` holds the flags that Windows
/// uses for names in lower case.
pub fn show_short(short: &[u8; 11], case: u8) -> String {
    let text = |bytes: &[u8], lower: bool| -> String {
        let c = |&b: &u8| {
            // Other characters depend on the language of the old system.
            let c = if b.is_ascii() { char::from(b) } else { '_' };
            if lower { c.to_ascii_lowercase() } else { c }
        };
        bytes.iter().map(c).collect::<String>().trim_end().into()
    };
    let mut first = *short;
    if first[0] == 0x05 {
        first[0] = 0xe5;
    }
    let mut name = text(&first[..8], case & 0x08 != 0);
    let extension = text(&first[8..], case & 0x10 != 0);
    if !extension.is_empty() {
        name.push('.');
        name.push_str(&extension);
    }
    name
}

/// Ties the entries of a long name to their short entry.
pub fn checksum(short: &[u8; 11]) -> u8 {
    short.iter().fold(0u8, |sum, &b| sum.rotate_right(1).wrapping_add(b))
}

/// The entries of a long name in the order they are stored: last part first.
pub fn long_entries(name: &str, short: &[u8; 11]) -> Vec<[u8; 32]> {
    let mut units: Vec<u16> = name.encode_utf16().collect();
    let parts = units.len().div_ceil(LONG_PART);
    if !units.len().is_multiple_of(LONG_PART) {
        units.push(0);
    }
    units.resize(parts * LONG_PART, 0xffff);
    let entry = |(index, part): (usize, &[u16; LONG_PART])| {
        let mut e = [0; 32];
        e[0] = index as u8 + 1;
        if index + 1 == parts {
            e[0] |= 0x40;
        }
        e[11] = 0x0f;
        e[13] = checksum(short);
        for (&place, unit) in PLACES.iter().zip(part) {
            e[place..place + 2].copy_from_slice(&unit.to_le_bytes());
        }
        e
    };
    units.as_chunks::<LONG_PART>().0.iter().enumerate().map(entry).rev().collect()
}

/// Collects the parts of a long name while a folder is read.
#[derive(Default)]
pub struct LongName {
    /// Parts in reading order, which is backwards.
    parts: Vec<[u16; LONG_PART]>,
    /// Number of the part that must come next, or 0 if the name is complete.
    expected: u8,
    checksum: u8,
}

impl LongName {
    pub fn push(&mut self, entry: &[u8; 32]) {
        let number = entry[0] & 0x3f;
        if entry[0] & 0x40 != 0 {
            *self = Self { parts: Vec::new(), expected: number, checksum: entry[13] };
        }
        if number == 0 || number != self.expected || entry[13] != self.checksum {
            *self = Self::default();
            return;
        }
        self.parts.push(PLACES.map(|p| u16::from_le_bytes([entry[p], entry[p + 1]])));
        self.expected = number - 1;
    }

    /// Returns the name if it is complete and belongs to this short name.
    pub fn take(&mut self, short: &[u8; 11]) -> Option<String> {
        let name = core::mem::take(self);
        if name.parts.is_empty() || name.expected != 0 || name.checksum != checksum(short) {
            return None;
        }
        let units = name.parts.iter().rev().flatten().copied().take_while(|&unit| unit != 0);
        let text = char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
        Some(text.collect())
    }
}
