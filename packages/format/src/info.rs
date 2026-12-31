//! The description of a package: names and values, one per line.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::{Rights, Version, from_hex, to_hex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Program,
    /// Files that other packages use.
    Data,
    /// Luxe OS itself.
    System,
}

const KINDS: [(Kind, &str); 3] =
    [(Kind::Program, "program"), (Kind::Data, "data"), (Kind::System, "system")];

/// Another package that must be there, in this version or a later one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub name: String,
    pub version: Version,
}

/// One file of a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    pub path: String,
    pub size: u64,
    /// Bytes in the package.
    pub packed: u64,
    /// SHA-256 of the file itself.
    pub hash: [u8; 32],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub name: String,
    pub version: Version,
    pub kind: Kind,
    pub title: String,
    /// One sentence.
    pub summary: String,
    /// More sentences, one per line.
    pub about: Vec<String>,
    /// The program with a window, and its icon.
    pub app: Option<String>,
    /// Programs for the shell.
    pub commands: Vec<String>,
    pub needs: Vec<Need>,
    pub rights: Rights,
    /// What this version changes, one per line.
    pub news: Vec<String>,
    /// Closes a hole that somebody could use against the person.
    pub is_security: bool,
    pub files: Vec<Content>,
}

/// Most bytes of a description, of one file and of all files of a package.
pub(crate) const LONGEST_INFO: usize = 256 * 1024;
const LARGEST_FILE: u64 = 32 << 20;
const LARGEST_PACKAGE: u64 = 128 << 20;
const MOST_FILES: usize = 1000;

/// Small letters, digits and `-`, starting with a letter.
pub fn is_name(text: &str) -> bool {
    let is_good = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (1..=32).contains(&text.len())
        && text.as_bytes()[0].is_ascii_lowercase()
        && text.bytes().all(is_good)
}

/// Relative, at most three folders deep, and without anything that leads
/// somewhere else or looks different on the disk.
pub fn is_path(text: &str) -> bool {
    let is_good = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
    let is_part = |part: &str| {
        (1..=64).contains(&part.len())
            && !part.starts_with('.')
            && !part.ends_with('.')
            && part.bytes().all(is_good)
    };
    text.split('/').count() <= 4 && text.split('/').all(is_part)
}

/// Text for people. Control characters could play tricks in the terminal.
fn is_text(text: &str) -> bool {
    text.len() <= 1000 && !text.chars().any(char::is_control)
}

impl Info {
    /// Reads a description. Everything in it is checked, and anything unknown
    /// is an error, because it may matter.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > LONGEST_INFO {
            return None;
        }
        let mut info = Self::default();
        let mut version = None;
        for line in text.lines() {
            let (key, value) = line.split_once(": ")?;
            if !is_text(value) || value.is_empty() {
                return None;
            }
            match key {
                "name" if info.name.is_empty() && is_name(value) => info.name = value.into(),
                "version" if version.is_none() => version = Some(Version::parse(value)?),
                "kind" => info.kind = KINDS.iter().find(|(_, name)| *name == value)?.0,
                "title" if value.len() <= 40 => info.title = value.into(),
                "summary" if value.len() <= 120 => info.summary = value.into(),
                "about" => info.about.push(value.into()),
                "app" if is_name(value) => info.app = Some(value.into()),
                "command" if is_name(value) => info.commands.push(value.into()),
                "needs" => {
                    let (name, version) = value.split_once(' ')?;
                    let version = Version::parse(version)?;
                    if !is_name(name) {
                        return None;
                    }
                    info.needs.push(Need { name: name.into(), version });
                }
                "may" => info.rights = Rights::parse(value)?,
                "news" => info.news.push(value.into()),
                "security" => info.is_security = value == "yes",
                "file" => info.files.push(Content::parse(value)?),
                _ => return None,
            }
        }
        info.version = version?;
        (info.is_complete() && info.has_good_files()).then_some(info)
    }

    fn is_complete(&self) -> bool {
        ![&self.name, &self.title, &self.summary].iter().any(|text| text.is_empty())
            && (self.kind == Kind::System) == (self.name == crate::SYSTEM)
    }

    fn has_good_files(&self) -> bool {
        let reserved = [crate::INFO, crate::SIGNATURE];
        let mut names: Vec<String> =
            self.files.iter().map(|file| file.path.to_ascii_lowercase()).collect();
        names.sort();
        self.files.len() <= MOST_FILES
            && self.size() <= LARGEST_PACKAGE
            // Upper and lower case are the same on the disk.
            && names.windows(2).all(|pair| pair[0] != pair[1])
            && !names.iter().any(|name| reserved.contains(&name.as_str()))
    }

    /// Whether every program that the description names is among the files.
    /// Descriptions in an index have no files.
    pub fn has_its_programs(&self) -> bool {
        let has = |name: &String| self.files.iter().any(|file| file.path == *name);
        self.app.iter().chain(&self.commands).all(has)
    }

    /// Bytes on the disk.
    pub fn size(&self) -> u64 {
        self.files.iter().fold(0, |all, file| all.saturating_add(file.size))
    }

    pub fn write(&self) -> String {
        let mut text = format!("name: {}\nversion: {}\n", self.name, self.version);
        let mut add = |key: &str, value: &str| {
            if !value.is_empty() {
                text += &format!("{key}: {value}\n");
            }
        };
        let kind = KINDS.iter().find(|(kind, _)| *kind == self.kind);
        add("kind", kind.map_or("", |(_, name)| name));
        add("title", &self.title);
        add("summary", &self.summary);
        self.about.iter().for_each(|line| add("about", line));
        add("app", self.app.as_deref().unwrap_or(""));
        self.commands.iter().for_each(|name| add("command", name));
        self.needs.iter().for_each(|n| add("needs", &format!("{} {}", n.name, n.version)));
        add("may", &self.rights.names());
        self.news.iter().for_each(|line| add("news", line));
        add("security", if self.is_security { "yes" } else { "" });
        for Content { path, size, packed, hash } in &self.files {
            add("file", &format!("{size} {packed} {} {path}", to_hex(hash)));
        }
        text
    }

    /// The same without the list of files, for an index.
    pub fn without_files(&self) -> Self {
        Self { files: Vec::new(), ..self.clone() }
    }
}

impl Content {
    fn parse(text: &str) -> Option<Self> {
        let mut words = text.splitn(4, ' ');
        let size: u64 = words.next()?.parse().ok()?;
        let packed: u64 = words.next()?.parse().ok()?;
        let hash = from_hex(words.next()?)?;
        let path = words.next()?;
        // Packing never makes a file much larger.
        let is_good = size <= LARGEST_FILE && packed <= size + size / 100 + 100 && is_path(path);
        is_good.then(|| Self { path: path.into(), size, packed, hash })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Info {
        let file = |path: &str| Content { path: path.into(), size: 9, packed: 11, hash: [7; 32] };
        Info {
            name: "letters".into(),
            version: Version(1, 2, 3),
            title: "Letters".into(),
            summary: "Guess a word".into(),
            about: vec!["One: two".into(), "Three".into()],
            app: Some("letters".into()),
            commands: vec!["guess".into()],
            needs: vec![Need { name: "english-words".into(), version: Version(1, 0, 0) }],
            rights: Rights { network: true, files: false },
            news: vec!["First version".into()],
            is_security: true,
            files: vec![file("letters"), file("icons/letters.qoi")],
            ..Info::default()
        }
    }

    #[test]
    fn descriptions_come_back_the_same() {
        let info = example();
        assert_eq!(Info::parse(&info.write()), Some(info.clone()));
        assert!(!info.has_its_programs());
        assert_eq!(info.size(), 18);
    }

    #[test]
    fn strange_descriptions_are_refused() {
        let text = example().write();
        let change = |from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            assert_eq!(Info::parse(&text.replace(from, to)), None, "{to}");
        };
        change("name: letters\n", "");
        change("name: letters\n", "name: ../letters\n");
        change("name: letters\n", "name: luxe-os\n");
        change("version: 1.2.3\n", "");
        change("may: network", "may: everything");
        change("title: Letters", "title: \u{1b}[31mLetters");
        change("security: yes", "colour: red");
        change("icons/letters.qoi", "../letters.qoi");
        change("icons/letters.qoi", "/letters.qoi");
        change("icons/letters.qoi", "LETTERS");
        change("icons/letters.qoi", "info.txt");
        change("icons/letters.qoi", ".hidden");
        change("file: 9 11", "file: 99999999999 11");
        change("file: 9 11", "file: 9 1100");
        assert_eq!(Info::parse(""), None);
    }
}
