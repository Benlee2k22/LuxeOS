//! The list of what is installed.
//!
//! It is kept twice. A change replaces the older of the two, so there is a good
//! one at every moment, and the other one says how to go back.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::{Version, is_name};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: Version,
    /// Somebody asked for it. Otherwise it is there because another one needs it.
    pub is_wanted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// Grows with every change.
    pub number: u64,
    /// Seconds since 1970, and what the change was.
    pub date: u64,
    pub change: String,
    pub packages: Vec<Package>,
}

/// Finds out whether a file was written completely. Not for protection.
fn checksum(text: &str) -> u32 {
    // FNV-1a.
    text.bytes().fold(0x811c_9dc5, |hash, b| (hash ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

impl Installed {
    pub fn parse(text: &str) -> Option<Self> {
        let (text, sum) = text.trim_end().rsplit_once("\ncheck: ")?;
        if u32::from_str_radix(sum, 16) != Ok(checksum(text)) {
            return None;
        }
        let mut installed = Self::default();
        for line in text.lines() {
            let (key, value) = line.split_once(": ")?;
            match key {
                "number" => installed.number = value.parse().ok()?,
                "date" => installed.date = value.parse().ok()?,
                "change" => installed.change = value.into(),
                "package" => {
                    let mut words = value.split(' ');
                    let name = words.next().filter(|name| is_name(name))?.into();
                    let version = Version::parse(words.next()?)?;
                    let is_wanted = words.next()? == "wanted";
                    installed.packages.push(Package { name, version, is_wanted });
                }
                _ => return None,
            }
        }
        Some(installed)
    }

    pub fn write(&self) -> String {
        let change: String = self.change.chars().filter(|c| !c.is_control()).collect();
        let mut text = format!("number: {}\ndate: {}\nchange: {change}", self.number, self.date);
        for Package { name, version, is_wanted } in &self.packages {
            let reason = if *is_wanted { "wanted" } else { "needed" };
            text += &format!("\npackage: {name} {version} {reason}");
        }
        let sum = checksum(&text);
        format!("{text}\ncheck: {sum:08x}\n")
    }

    pub fn get(&self, name: &str) -> Option<&Package> {
        self.packages.iter().find(|package| package.name == name)
    }
}

/// Puts two lists in order: the current one and the one before. Also returns
/// which of the two places holds the current one.
pub fn newest(
    first: Option<Installed>,
    second: Option<Installed>,
) -> (usize, Installed, Option<Installed>) {
    match (first, second) {
        (Some(a), Some(b)) if a.number >= b.number => (0, a, Some(b)),
        (Some(a), Some(b)) => (1, b, Some(a)),
        (Some(a), None) => (0, a, None),
        (None, Some(b)) => (1, b, None),
        (None, None) => (1, Installed::default(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_written_lists_are_noticed() {
        let package = |name: &str, is_wanted| Package {
            name: name.into(),
            version: Version(1, 0, 0),
            is_wanted,
        };
        let packages = vec![package("letters", true), package("english-words", false)];
        let list =
            Installed { number: 4, date: 5, change: "Installed: \nLetters".into(), packages };
        let text = list.write();
        let back = Installed::parse(&text).unwrap();
        assert_eq!((back.number, &back.packages), (4, &list.packages));
        assert_eq!(back.change, "Installed: Letters");
        for length in 0..text.len() - 1 {
            assert_eq!(Installed::parse(&text[..length]), None, "{length}");
        }
        assert_eq!(Installed::parse(&text.replace("wanted", "needed")), None);

        let older = Installed { number: 3, ..Installed::default() };
        let (place, now, before) = newest(Some(older.clone()), Some(back.clone()));
        assert_eq!((place, now.number, before.map(|b| b.number)), (1, 4, Some(3)));
        assert_eq!(newest(Some(older), None).1.number, 3);
        assert_eq!(newest(None, None).1, Installed::default());
    }
}
