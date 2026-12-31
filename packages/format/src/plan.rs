//! Finds out what has to happen before anything happens.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::{Index, Info, Installed, Package, SYSTEM, Version};

/// A package that gets installed or replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Index and entry.
    pub source: (usize, usize),
    pub name: String,
    pub version: Version,
    /// The version that is there now.
    pub old: Option<Version>,
    pub is_wanted: bool,
}

/// In the order in which to install them.
pub type Plan = Vec<Change>;
/// Packages that nobody needs any more.
pub type Unneeded = Vec<Package>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Unknown(String),
    /// The first needs the second, in this version, and there is none.
    Missing(String, String, Version),
    NotInstalled(String),
    /// Others, which are not removed, need it.
    NeededBy(String, Vec<String>),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Unknown(name) => write!(f, "There is no package called {name}"),
            Self::Missing(name, need, version) if need == SYSTEM => {
                write!(f, "{name} needs Luxe OS {version}. Update the system first")
            }
            Self::Missing(name, need, version) => {
                write!(f, "{name} needs {need} {version}, which is in no repository")
            }
            Self::NotInstalled(name) => write!(f, "{name} is not installed"),
            Self::NeededBy(name, others) => {
                write!(f, "{name} is needed by {}. Remove that as well", others.join(", "))
            }
        }
    }
}

struct Planner<'a> {
    indexes: &'a [Index],
    installed: &'a Installed,
    system: Version,
    plan: Plan,
    /// Packages that are being looked at, so that circles end.
    open: Vec<String>,
}

impl Planner<'_> {
    /// The newest version that works on this system. Earlier indexes win if
    /// two have the same.
    fn find(&self, name: &str) -> Option<(usize, usize)> {
        let mut best: Option<((usize, usize), Version)> = None;
        for (i, index) in self.indexes.iter().enumerate() {
            for (e, entry) in index.entries.iter().enumerate() {
                let info = &entry.info;
                let fits = info.needs.iter().all(|n| n.name != SYSTEM || n.version <= self.system);
                if info.name == name && fits && best.is_none_or(|(_, v)| info.version > v) {
                    best = Some(((i, e), info.version));
                }
            }
        }
        best.map(|(place, _)| place)
    }

    /// Says why there is nothing to find.
    fn explain(&self, name: &str) -> Problem {
        let entries = self.indexes.iter().flat_map(|index| &index.entries);
        let needs = entries.filter(|e| e.info.name == name).flat_map(|e| &e.info.needs);
        match needs.filter(|need| need.name == SYSTEM).map(|need| need.version).min() {
            Some(version) => Problem::Missing(name.into(), SYSTEM.into(), version),
            None => Problem::Unknown(name.into()),
        }
    }

    fn version_of(&self, name: &str) -> Option<Version> {
        let planned = self.plan.iter().find(|change| change.name == name);
        let there = || self.installed.get(name).map(|package| package.version);
        planned.map(|change| change.version).or_else(there)
    }

    fn add(&mut self, name: &str, is_wanted: bool) -> Result<(), Problem> {
        let source = self.find(name).ok_or_else(|| self.explain(name))?;
        let info: &Info = &self.indexes[source.0].entries[source.1].info;
        let old = self.installed.get(name).map(|package| package.version);
        let is_wanted = is_wanted || self.installed.get(name).is_some_and(|p| p.is_wanted);
        self.open.push(name.into());
        for need in info.needs.clone() {
            if need.name == SYSTEM || self.open.contains(&need.name) {
                continue;
            }
            if self.version_of(&need.name).is_none_or(|version| version < need.version) {
                let missing = || Problem::Missing(name.into(), need.name.clone(), need.version);
                let found = self.find(&need.name).ok_or_else(missing)?;
                if self.indexes[found.0].entries[found.1].info.version < need.version {
                    return Err(missing());
                }
                self.add(&need.name, false)?;
            }
        }
        self.open.pop();
        let (name, version) = (name.into(), info.version);
        if !self.plan.iter().any(|change| change.name == name) {
            self.plan.push(Change { source, name, version, old, is_wanted });
        }
        Ok(())
    }
}

fn planner<'a>(indexes: &'a [Index], installed: &'a Installed, system: Version) -> Planner<'a> {
    Planner { indexes, installed, system, plan: Vec::new(), open: Vec::new() }
}

/// What it takes to install some packages with everything they need. Packages
/// that are there in the newest version are left out.
pub fn install(
    indexes: &[Index],
    installed: &Installed,
    system: Version,
    names: &[String],
) -> Result<Plan, Problem> {
    let mut planner = planner(indexes, installed, system);
    for name in names {
        planner.add(name, true)?;
    }
    planner.plan.retain(|change| change.old.is_none_or(|old| old < change.version));
    Ok(planner.plan)
}

/// What there is newer than what is installed. Packages whose new version
/// needs something that is missing stay as they are.
pub fn upgrade(indexes: &[Index], installed: &Installed, system: Version) -> Plan {
    let mut planner = planner(indexes, installed, system);
    for package in &installed.packages {
        let newer = planner.find(&package.name).is_some_and(|(index, entry)| {
            planner.indexes[index].entries[entry].info.version > package.version
        });
        if newer {
            let before = planner.plan.clone();
            if planner.add(&package.name, false).is_err() {
                planner.plan = before;
                planner.open.clear();
            }
        }
    }
    planner.plan
}

/// Checks that nothing is missing after some packages are gone. `needs` tells
/// what a package needs.
pub fn remove(
    installed: &Installed,
    names: &[String],
    needs: impl Fn(&Package) -> Vec<String>,
) -> Result<(), Problem> {
    for name in names {
        installed.get(name).ok_or_else(|| Problem::NotInstalled(name.clone()))?;
        let others = installed.packages.iter().filter(|other| !names.contains(&other.name));
        let others: Vec<String> =
            others.filter(|other| needs(other).contains(name)).map(|o| o.name.clone()).collect();
        if !others.is_empty() {
            return Err(Problem::NeededBy(name.clone(), others));
        }
    }
    Ok(())
}

/// Finds packages that came along with others and that nobody needs any more.
pub fn unneeded(installed: &Installed, needs: impl Fn(&Package) -> Vec<String>) -> Unneeded {
    let (mut used, mut rest): (Vec<_>, Vec<_>) =
        installed.packages.iter().cloned().partition(|package| package.is_wanted);
    let mut at = 0;
    while at < used.len() {
        let names = needs(&used[at]);
        let (more, others) = rest.into_iter().partition(|package| names.contains(&package.name));
        used.extend::<Vec<_>>(more);
        rest = others;
        at += 1;
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entry, Need};

    const NOW: Version = Version(0, 0, 10);

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    /// Name, version and needs.
    type Short<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

    fn index(entries: &[Short]) -> Index {
        let entry = |(name, number, needs): &Short| Entry {
            info: Info {
                name: (*name).into(),
                version: version(number),
                needs: needs
                    .iter()
                    .map(|(name, v)| Need { name: (*name).into(), version: version(v) })
                    .collect(),
                ..Info::default()
            },
            path: String::new(),
            length: 0,
            head: 0,
            size: 0,
            hash: [0; 32],
        };
        Index { entries: entries.iter().map(entry).collect(), ..Index::default() }
    }

    fn installed(packages: &[(&str, &str, bool)]) -> Installed {
        let package = |(name, v, is_wanted): &(&str, &str, bool)| Package {
            name: (*name).into(),
            version: version(v),
            is_wanted: *is_wanted,
        };
        Installed { packages: packages.iter().map(package).collect(), ..Installed::default() }
    }

    fn names(plan: &Plan) -> Vec<String> {
        plan.iter().map(|change| format!("{} {}", change.name, change.version)).collect()
    }

    #[test]
    fn needed_packages_come_first() {
        let indexes = [index(&[
            ("game", "1.0.0", &[("words", "1.1.0"), ("sounds", "1.0.0")]),
            ("words", "1.0.0", &[]),
            ("words", "1.2.0", &[]),
            // A circle.
            ("sounds", "1.0.0", &[("game", "1.0.0")]),
            ("alone", "1.0.0", &[("nothing", "1.0.0")]),
            ("old", "1.0.0", &[("words", "9.0.0")]),
        ])];
        let plan = |there: &Installed, name: &str| install(&indexes, there, NOW, &[name.into()]);
        let nothing = Installed::default();
        let all = plan(&nothing, "game").unwrap();
        assert_eq!(names(&all), ["words 1.2.0", "sounds 1.0.0", "game 1.0.0"]);
        assert_eq!(all.iter().map(|c| c.is_wanted).collect::<Vec<_>>(), [false, false, true]);
        // What is good enough stays, and what is too old does not.
        let there = installed(&[("words", "1.1.0", true), ("sounds", "1.0.0", false)]);
        assert_eq!(names(&plan(&there, "game").unwrap()), ["game 1.0.0"]);
        let there = installed(&[("words", "1.0.0", true), ("sounds", "1.0.0", false)]);
        let some = plan(&there, "game").unwrap();
        assert_eq!(names(&some), ["words 1.2.0", "game 1.0.0"]);
        assert!(some[0].is_wanted, "somebody asked for it before");
        assert!(
            matches!(plan(&nothing, "alone"), Err(Problem::Missing(_, need, _)) if need == "nothing")
        );
        assert!(matches!(plan(&nothing, "old"), Err(Problem::Missing(..))));
        assert_eq!(plan(&nothing, "none"), Err(Problem::Unknown("none".into())));
    }

    #[test]
    fn packages_for_a_later_system_wait() {
        let indexes = [
            index(&[("clock", "1.0.0", &[]), ("new", "1.0.0", &[("luxe-os", "0.1.0")])]),
            index(&[("clock", "2.0.0", &[("luxe-os", "0.1.0")]), ("clock", "1.0.0", &[])]),
        ];
        let nothing = Installed::default();
        let plan = install(&indexes, &nothing, NOW, &["clock".into()]).unwrap();
        assert_eq!((names(&plan), plan[0].source), (vec!["clock 1.0.0".to_string()], (0, 0)));
        let plan = install(&indexes, &nothing, version("0.1.0"), &["clock".into()]).unwrap();
        assert_eq!(plan[0].source, (1, 0));
        let problem = install(&indexes, &nothing, NOW, &["new".into()]).unwrap_err();
        assert!(problem.to_string().contains("Update the system first"));
    }

    #[test]
    fn upgrades_leave_out_what_does_not_work() {
        let indexes = [index(&[
            ("a", "2.0.0", &[]),
            ("b", "2.0.0", &[("missing", "1.0.0")]),
            ("c", "1.0.0", &[]),
            ("d", "2.0.0", &[("e", "1.0.0")]),
            ("e", "1.0.0", &[]),
        ])];
        let there = installed(&[
            ("a", "1.0.0", true),
            ("b", "1.0.0", true),
            ("c", "1.5.0", true),
            ("d", "1.0.0", false),
        ]);
        let plan = upgrade(&indexes, &there, NOW);
        assert_eq!(names(&plan), ["a 2.0.0", "e 1.0.0", "d 2.0.0"]);
        assert_eq!(plan.iter().map(|c| c.is_wanted).collect::<Vec<_>>(), [true, false, false]);
    }

    #[test]
    fn nothing_that_is_needed_goes_away() {
        let there = installed(&[
            ("game", "1.0.0", true),
            ("words", "1.0.0", false),
            ("letters", "1.0.0", false),
            ("orphan", "1.0.0", false),
            ("circle", "1.0.0", false),
        ]);
        let needs = |package: &Package| match package.name.as_str() {
            "game" => vec!["words".into()],
            "words" => vec!["letters".into()],
            "orphan" => vec!["circle".into()],
            "circle" => vec!["orphan".into()],
            _ => vec![],
        };
        let words = "words".to_string();
        let problem = remove(&there, core::slice::from_ref(&words), needs).unwrap_err();
        assert_eq!(problem, Problem::NeededBy(words.clone(), vec!["game".into()]));
        assert_eq!(remove(&there, &[words, "game".into()], needs), Ok(()));
        assert!(remove(&there, &["none".into()], needs).is_err());
        let rest: Vec<_> = unneeded(&there, needs).into_iter().map(|p| p.name).collect();
        assert_eq!(rest, ["orphan", "circle"]);
    }
}
