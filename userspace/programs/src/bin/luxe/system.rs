//! Updates of Luxe OS itself.
//!
//! The new version goes into the copy of the system that is not running. The
//! computer only uses it after the next start, whenever that is.

use alloc::format;
use alloc::string::String;

use luxe_package::{Entry, Key, SYSTEM, Version, hash};
use luxe_programs::child;
use luxe_programs::packages;
use luxe_sdk::files;
use luxe_sdk::system::{Copies, Other, copies};

use crate::change::{Old, empty_folder, get_files, get_head, missing_bytes, on_disk, remember};
use crate::output::Progress;
use crate::source::Source;

const UPDATE: &str = "/update";
const RUNNING: &str = "/system";
const ON_TRIAL: &str = "This version of Luxe OS has just started for the first time. Wait a minute, \
                        until it is certain that it works";

/// The version in the other copy, and its state.
pub fn other() -> Option<(Version, Other)> {
    let (state, _) = copies(Copies::Look).ok()?;
    if state == Other::Unfinished {
        return None;
    }
    Some((packages::info_in(UPDATE)?.version, state))
}

pub fn install(
    entry: &Entry,
    place: &str,
    keys: &[Key],
    progress: &Progress,
) -> Result<String, String> {
    let version = entry.info.version;
    let (state, is_trial) = copies(Copies::Look).map_err(on_disk)?;
    if is_trial {
        return Err(ON_TRIAL.into());
    }
    if state == Other::Next && other().is_some_and(|(next, _)| next == version) {
        return Ok(format!("Luxe OS {version} is ready. It starts the next time"));
    }
    let source = Source::new(place);
    let head = get_head(&source, entry, keys)?;
    let old = packages::system().map(|info| Old::new(RUNNING.into(), &info));
    copies(Copies::Change).map_err(on_disk)?;
    progress.start(missing_bytes(&head, old.as_ref()));
    progress.step(&format!("Getting Luxe OS {version}"));
    empty_folder(UPDATE).map_err(on_disk)?;
    let result = get_files(&source, (&entry.path, &head), old.as_ref(), UPDATE, progress);
    if let Err(problem) = result {
        let _ = empty_folder(UPDATE);
        return Err(format!("Cannot get Luxe OS {version}: {problem}"));
    }
    progress.step("Checking everything again");
    for content in &head.info.files {
        let file = files::read(&child(UPDATE, &content.path)).map_err(on_disk)?;
        if hash(&file) != content.hash {
            return Err(format!("{} was not written correctly", content.path));
        }
    }
    copies(Copies::Next).map_err(on_disk)?;
    remember(&format!("Prepared Luxe OS {version}"));
    Ok(format!("Luxe OS {version} is ready. It starts the next time you start the computer"))
}

/// Makes the other copy start next, or changes that back.
pub fn go_back() -> Result<String, String> {
    let (_, is_trial) = copies(Copies::Look).map_err(on_disk)?;
    if is_trial {
        return Err(ON_TRIAL.into());
    }
    let Some((version, state)) = other() else {
        return Err("There is no other version of Luxe OS on this computer".into());
    };
    let text = match state {
        Other::Ready => {
            copies(Copies::Next).map_err(on_disk)?;
            format!("Luxe OS {version} starts the next time you start the computer")
        }
        Other::Next => {
            copies(Copies::Stay).map_err(on_disk)?;
            format!("Luxe OS {} stays", packages::system_version())
        }
        _ => return Err(format!("Luxe OS {version} did not start the last time")),
    };
    remember(&text);
    Ok(text)
}

/// Names files of the running system that are not as they should be.
pub fn check() -> Result<(), String> {
    let info = packages::system().ok_or("The description of the system is missing")?;
    for content in &info.files {
        let is_good = files::read(&child(RUNNING, &content.path))
            .is_ok_and(|file| hash(&file) == content.hash);
        if !is_good {
            return Err(format!(
                "/system/{} is damaged. Type luxe undo {SYSTEM} to use the other version, or \
                 create the disk again",
                content.path
            ));
        }
    }
    Ok(())
}
