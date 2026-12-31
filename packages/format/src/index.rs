//! The list of the packages in a repository.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::{Info, from_hex, is_path, to_hex};

/// One package that can be installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Without the list of files.
    pub info: Info,
    /// Where the package is, seen from the index.
    pub path: String,
    /// Bytes of the package.
    pub length: u64,
    /// Bytes in front of the packed files.
    pub head: u64,
    /// Bytes on the disk once it is installed.
    pub size: u64,
    /// SHA-256 of the part in front of the packed files.
    pub hash: [u8; 32],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    /// Grows with every change, so that nobody can pass off an old index as new.
    pub number: u64,
    /// Seconds since 1970.
    pub date: u64,
    pub entries: Vec<Entry>,
}

const TITLE: &str = "Luxe OS packages 1";
const PACKAGE: &str = "package: ";
const LARGEST: u64 = 200 << 20;

impl Index {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split("\n\n");
        let mut lines = parts.next()?.lines();
        if lines.next() != Some(TITLE) {
            return None;
        }
        let mut number =
            |name| lines.next()?.strip_prefix(name)?.strip_prefix(": ")?.parse::<u64>().ok();
        let (number, date) = (number("number")?, number("date")?);
        let entries = parts.filter(|part| !part.is_empty()).map(Entry::parse);
        let entries = entries.collect::<Option<Vec<_>>>()?;
        Some(Self { number, date, entries })
    }

    pub fn write(&self) -> String {
        let mut text = format!("{TITLE}\nnumber: {}\ndate: {}\n", self.number, self.date);
        for entry in &self.entries {
            text += &format!(
                "\n{PACKAGE}{} {} {} {} {}\n{}",
                entry.length,
                entry.head,
                entry.size,
                to_hex(&entry.hash),
                entry.path,
                entry.info.without_files().write()
            );
        }
        text
    }
}

impl Entry {
    fn parse(text: &str) -> Option<Self> {
        let (first, info) = text.split_once('\n')?;
        let mut words = first.strip_prefix(PACKAGE)?.splitn(5, ' ');
        let mut number = || words.next()?.parse::<u64>().ok().filter(|&n| n <= LARGEST);
        let (length, head, size) = (number()?, number()?, number()?);
        let hash = from_hex(words.next()?)?;
        let path = words.next().filter(|path| is_path(path))?.into();
        let info = Info::parse(info).filter(|info| info.files.is_empty())?;
        (head <= length).then_some(Self { info, path, length, head, size, hash })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Version;

    #[test]
    fn an_index_comes_back_the_same() {
        let entry = |name: &str| Entry {
            info: Info {
                name: name.into(),
                version: Version(1, 0, 0),
                title: "A title".into(),
                summary: "What it does".into(),
                ..Info::default()
            },
            path: format!("{name}-1.0.0.luxe"),
            length: 1000,
            head: 200,
            size: 3000,
            hash: [3; 32],
        };
        let index = Index { number: 7, date: 99, entries: vec![entry("mines"), entry("clock")] };
        let text = index.write();
        assert_eq!(Index::parse(&text), Some(index.clone()));
        assert_eq!(Index::parse(&Index::default().write()), Some(Index::default()));
        for (from, to) in [
            ("packages 1", "packages 2"),
            ("number: 7\n", ""),
            ("mines-1.0.0.luxe", "../mines"),
            ("1000 200", "100 200"),
            ("name: clock", "name: Clock"),
        ] {
            assert_eq!(Index::parse(&text.replace(from, to)), None, "{to}");
        }
    }
}
