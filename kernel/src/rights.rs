//! What a program may do, which depends on where it comes from.
//!
//! Programs of the system may do everything but change installed programs and
//! the other copy of the system. Only the package manager may do that, which
//! checks signatures. Installed programs may do what their description says and
//! nobody has taken away. All others get no rights at all.

use alloc::format;
use alloc::string::String;

use luxe_abi::{self as abi, Error};
use luxe_package::{INFO, Info, Rights};

use crate::files;

/// The package manager.
const MANAGER: &str = "/system/programs/luxe";
const SYSTEM: &str = "/system";
const PROGRAMS: &str = "/programs";
const UPDATE: &str = "/update";
const SETTINGS: &str = "/settings";
/// Rights that somebody took away.
const TAKEN: &str = "/programs/taken.txt";
/// Certificates that the person trusts, and what tells the universal time.
const FOR_THE_NETWORK: [&str; 2] = ["/settings/certificates", "/settings/time-zone.txt"];

pub enum Owner {
    System {
        is_manager: bool,
    },
    Package {
        /// The folder for its own settings, if it is installed.
        own: Option<String>,
        rights: Rights,
    },
}

/// Whether a path is a folder or something in it. Upper and lower case are the
/// same on the disk.
fn is_in(path: &str, folder: &str) -> bool {
    path.get(..folder.len()).is_some_and(|start| start.eq_ignore_ascii_case(folder))
        && matches!(path.as_bytes().get(folder.len()), None | Some(b'/'))
}

impl Owner {
    /// Finds out about the program in a file. The path must be complete.
    pub fn of(path: &str) -> Self {
        if is_in(path, SYSTEM) {
            return Self::System { is_manager: path.eq_ignore_ascii_case(MANAGER) };
        }
        Self::of_package(path).unwrap_or(Self::Package { own: None, rights: Rights::default() })
    }

    /// `/programs/NAME/VERSION/PROGRAM`.
    fn of_package(path: &str) -> Option<Self> {
        if !is_in(path, PROGRAMS) {
            return None;
        }
        let (folder, _) = path.rsplit_once('/')?;
        let text = files::read(&format!("{folder}/{INFO}"), 1 << 20).ok()?;
        let info = Info::parse(core::str::from_utf8(&text).ok()?)?;
        let expected = format!("{PROGRAMS}/{}/{}", info.name, info.version);
        if !folder.eq_ignore_ascii_case(&expected) {
            return None;
        }
        let taken = match files::read(TAKEN, 1 << 20) {
            Ok(text) => Rights::taken(core::str::from_utf8(&text).ok()?, &info.name),
            Err(Error::NotFound) => Rights::default(),
            // Nobody knows what was taken away.
            Err(_) => return None,
        };
        let own = Some(format!("{SETTINGS}{PROGRAMS}/{}", info.name));
        Some(Self::Package { own, rights: info.rights.without(taken) })
    }

    fn check(is_allowed: bool) -> Result<(), Error> {
        if is_allowed { Ok(()) } else { Err(Error::NotAllowed) }
    }

    /// Whether the program may do what only programs of the system do, such as
    /// starting others.
    pub fn may_manage(&self) -> Result<(), Error> {
        Self::check(matches!(self, Self::System { .. }))
    }

    pub fn may_choose_system(&self) -> Result<(), Error> {
        Self::check(matches!(self, Self::System { is_manager: true }))
    }

    pub fn may_read(&self, path: &str) -> Result<(), Error> {
        let Self::Package { own, rights } = self else { return Ok(()) };
        let for_network = FOR_THE_NETWORK.iter().any(|place| is_in(path, place));
        Self::check(
            is_in(path, SYSTEM)
                || is_in(path, PROGRAMS)
                || rights.network && for_network
                || Self::is_open_to(own.as_deref(), *rights, path),
        )
    }

    pub fn may_change(&self, path: &str) -> Result<(), Error> {
        let is_managed = is_in(path, PROGRAMS) || is_in(path, UPDATE);
        match self {
            Self::System { is_manager } => Self::check(*is_manager || !is_managed),
            Self::Package { own, rights } => {
                Self::check(!is_managed && Self::is_open_to(own.as_deref(), *rights, path))
            }
        }
    }

    /// Its own settings, and the files of the person if it has that right.
    fn is_open_to(own: Option<&str>, rights: Rights, path: &str) -> bool {
        let is_private = is_in(path, SETTINGS) || is_in(path, UPDATE);
        own.is_some_and(|own| is_in(path, own)) || rights.files && !is_private
    }

    pub fn may_connect(&self, service: &str) -> Result<(), Error> {
        let Self::Package { rights, .. } = self else { return Ok(()) };
        Self::check(match service {
            "desktop" => true,
            "network" => rights.network,
            _ => false,
        })
    }

    /// The log and the list of programs tell what others do.
    pub fn may_see(&self, report: u64) -> Result<(), Error> {
        let is_harmless = [abi::REPORT_SYSTEM, abi::REPORT_USAGE].contains(&report);
        Self::check(is_harmless || matches!(self, Self::System { .. }))
    }
}
