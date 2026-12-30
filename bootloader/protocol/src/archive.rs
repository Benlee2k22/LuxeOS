//! A plain archive that carries programs until the kernel can read disks.
//!
//! Layout, all numbers little-endian: `LXA1`, file count `u32`, then for each
//! file a 32-byte name padded with zeros, offset `u32` and size `u32`, then the
//! contents. Offsets count from the start of the archive.

const HEADER: usize = 8;
const ENTRY: usize = 40;
pub const LONGEST_NAME: usize = 32;

#[derive(Clone, Copy, Debug)]
pub struct Archive<'a> {
    bytes: &'a [u8],
    entries: &'a [[u8; ENTRY]],
}

fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
}

impl<'a> Archive<'a> {
    /// Returns `None` if the archive is damaged in any way.
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let header = bytes.get(..HEADER)?;
        if header[..4] != *b"LXA1" {
            return None;
        }
        let table = u32_at(header, 4).checked_mul(ENTRY)?.checked_add(HEADER)?;
        let entries = bytes.get(HEADER..table)?.as_chunks::<ENTRY>().0;
        let archive = Self { bytes, entries };
        entries.iter().all(|entry| archive.read(entry).is_some()).then_some(archive)
    }

    fn read(&self, entry: &'a [u8; ENTRY]) -> Option<(&'a str, &'a [u8])> {
        let name = entry[..LONGEST_NAME].split(|&b| b == 0).next()?;
        let start = u32_at(entry, 32);
        let contents = self.bytes.get(start..start.checked_add(u32_at(entry, 36))?)?;
        Some((core::str::from_utf8(name).ok()?, contents))
    }

    /// Names and contents.
    pub fn files(&self) -> impl Iterator<Item = (&'a str, &'a [u8])> {
        let archive = *self;
        self.entries.iter().filter_map(move |entry| archive.read(entry))
    }

    pub fn find(&self, name: &str) -> Option<&'a [u8]> {
        self.files().find(|(n, _)| *n == name).map(|(_, contents)| contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let mut a = b"LXA1\x02\0\0\0".to_vec();
        for (name, offset, size) in [("one", 88u32, 3u32), ("two", 91, 0)] {
            let mut padded = [0; LONGEST_NAME];
            padded[..name.len()].copy_from_slice(name.as_bytes());
            a.extend(padded);
            a.extend(offset.to_le_bytes());
            a.extend(size.to_le_bytes());
        }
        a.extend(b"abc");
        a
    }

    #[test]
    fn finds_files() {
        let bytes = sample();
        let archive = Archive::parse(&bytes).unwrap();
        assert_eq!(archive.find("one"), Some(&b"abc"[..]));
        assert_eq!(archive.find("two"), Some(&b""[..]));
        assert_eq!(archive.find("on"), None);
        assert_eq!(archive.files().count(), 2);
    }

    #[test]
    fn damaged_archives_are_refused() {
        let bytes = sample();
        for len in 0..bytes.len() {
            assert!(Archive::parse(&bytes[..len]).is_none(), "length {len}");
        }
        let mut huge = bytes.clone();
        huge[4..8].fill(0xff);
        assert!(Archive::parse(&huge).is_none());
    }
}
