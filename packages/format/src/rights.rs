use alloc::string::String;
use alloc::vec::Vec;

/// What an installed program may do besides showing windows, writing to its
/// streams and keeping its own settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    /// Connections to other computers.
    pub network: bool,
    /// Reading and changing the files of the person.
    pub files: bool,
}

impl Rights {
    pub const NAMES: [&str; 2] = ["network", "files"];

    /// Reads names with spaces in between. Unknown ones are an error, because
    /// nobody could agree to something this system does not know.
    pub fn parse(text: &str) -> Option<Self> {
        let mut rights = Self::default();
        for name in text.split_whitespace() {
            *rights.get_mut(name)? = true;
        }
        Some(rights)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut bool> {
        match name {
            "network" => Some(&mut self.network),
            "files" => Some(&mut self.files),
            _ => None,
        }
    }

    pub fn names(self) -> String {
        let all = [(self.network, Self::NAMES[0]), (self.files, Self::NAMES[1])];
        all.iter().filter(|(has, _)| *has).map(|(_, name)| *name).collect::<Vec<_>>().join(" ")
    }

    /// Only what both allow.
    pub fn and(self, other: Self) -> Self {
        Self { network: self.network && other.network, files: self.files && other.files }
    }

    pub fn without(self, other: Self) -> Self {
        Self { network: self.network && !other.network, files: self.files && !other.files }
    }

    /// The rights that somebody took away from a package. Each line of the text
    /// holds the name of a package and rights.
    pub fn taken(text: &str, package: &str) -> Self {
        let line = text.lines().filter_map(|line| line.split_once(' '));
        let mut line = line.filter(|(name, _)| *name == package);
        line.next().and_then(|(_, rights)| Self::parse(rights)).unwrap_or_default()
    }

    /// The same text with other rights taken away from a package.
    pub fn take(text: &str, package: &str, taken: Self) -> String {
        let is_other = |line: &&str| line.split(' ').next() != Some(package);
        let mut lines: Vec<String> = text.lines().filter(is_other).map(String::from).collect();
        if taken != Self::default() {
            lines.push(alloc::format!("{package} {}", taken.names()));
        }
        lines.iter().map(|line| alloc::format!("{line}\n")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rights_can_be_taken_away_again() {
        let both = Rights::parse("files network").unwrap();
        assert_eq!(both.names(), "network files");
        assert_eq!(Rights::parse("files screen"), None);
        let network = Rights::parse("network").unwrap();
        let text = Rights::take("other files\n", "page", network);
        assert_eq!(text, "other files\npage network\n");
        assert_eq!(both.without(Rights::taken(&text, "page")).names(), "files");
        assert_eq!(Rights::taken(&text, "pag"), Rights::default());
        assert_eq!(Rights::take(&text, "page", Rights::default()), "other files\n");
    }
}
