//! What several of the programs need.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod packages;
pub mod settings;
pub mod toolkit;
pub mod transfer;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use core::fmt::Write;

use luxe_sdk::abi::Info;
use luxe_sdk::streams::{OUTPUT, Writer};
use luxe_sdk::{Error, files};

/// Writes a number of bytes the way people read it.
pub fn size(bytes: u64) -> String {
    let mut value = bytes * 10;
    let mut unit = "bytes";
    for next in ["KB", "MB", "GB", "TB"] {
        if value < 1024 * 10 {
            break;
        }
        value = (value + 512) / 1024;
        unit = next;
    }
    match unit {
        "bytes" if bytes == 1 => "1 byte".into(),
        "bytes" => format!("{bytes} bytes"),
        _ => format!("{}.{} {unit}", value / 10, value % 10),
    }
}

/// Spaces that fill up a column.
pub fn pad(width: usize, used: usize) -> String {
    " ".repeat(width.saturating_sub(used))
}

/// Puts a folder and a name together.
pub fn child(folder: &str, name: &str) -> String {
    match folder {
        "" => name.into(),
        folder if folder.ends_with('/') => format!("{folder}{name}"),
        folder => format!("{folder}/{name}"),
    }
}

/// Where something goes that is moved or copied: into `to` if that is a folder.
pub fn target(from: &str, to: &str) -> String {
    let name = from.trim_end_matches('/').rsplit('/').next().unwrap_or(from);
    match files::info(to) {
        Ok(info) if info.is_folder() => child(to, name),
        _ => to.into(),
    }
}

/// Calls `visit` with folder, name and description of everything below a
/// folder. Folders come before their contents.
pub fn walk(
    start: &str,
    visit: &mut dyn FnMut(&str, &str, &Info) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut folders = vec![String::from(start)];
    while let Some(folder) = folders.pop() {
        for (name, info) in files::list(&folder)? {
            visit(&folder, &name, &info)?;
            if info.is_folder() {
                folders.push(child(&folder, &name));
            }
        }
    }
    Ok(())
}

/// Shows lines of name and value in two columns.
pub fn table(text: &str) {
    let (quiet, normal) = if OUTPUT.is_console() { ("\x1b[2m", "\x1b[0m") } else { ("", "") };
    let lines = || text.lines().filter_map(|line| line.split_once('\t'));
    let widest = lines().map(|(name, _)| name.chars().count()).max().unwrap_or(0);
    let mut out = Writer::new(OUTPUT);
    for (name, value) in lines() {
        let _ = writeln!(out, "{quiet}{name:<widest$}{normal}  {value}");
    }
}

/// Ends a program whose window did not work.
pub fn explain_window_error(error: Error) -> ! {
    match error {
        // The desktop has ended, and its windows with it.
        Error::Closed => luxe_sdk::exit(0),
        Error::NotFound => luxe_sdk::fail!("This program needs the desktop. Type desktop first"),
        error => luxe_sdk::fail!("The window has a problem: {error}"),
    }
}
