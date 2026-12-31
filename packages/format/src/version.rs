use core::fmt;

/// Three numbers. Later versions compare as greater.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u16, pub u16, pub u16);

impl Version {
    /// Reads `1.2.3`. Nothing else is a version.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            let is_number = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            // Otherwise one version could be written in several ways.
            let is_short = part == "0" || !part.starts_with('0');
            if is_number && is_short { part.parse().ok() } else { None }
        });
        let version = Self(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_decide_and_not_letters() {
        let version = |text| Version::parse(text).unwrap();
        assert!(version("0.0.10") > version("0.0.9"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert_eq!(version("1.20.3").to_string(), "1.20.3");
        for wrong in ["", "1", "1.2", "1.2.3.4", "1..3", "01.2.3", "1.2.x", "1.2.70000", "+1.2.3"] {
            assert_eq!(Version::parse(wrong), None, "{wrong}");
        }
    }
}
