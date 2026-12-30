//! Lists a folder: `list` or `list Documents`.
#![no_std]
#![no_main]

extern crate alloc;

use core::fmt::Write;

use luxe_programs::{pad, size};
use luxe_sdk::streams::{OUTPUT, Writer};
use luxe_sdk::{abi::Date, arguments, fail, files, print};

luxe_sdk::program!(main);

fn main() {
    let path = arguments().next().unwrap_or_default();
    let mut items = match files::list(&path) {
        Ok(items) => items,
        Err(e) => fail!("Cannot list {path}: {e}"),
    };
    if items.is_empty() {
        return print!("The folder is empty");
    }
    // Folders first, then by name.
    items.sort_by_key(|(name, info)| (!info.is_folder(), name.to_lowercase()));
    let style = OUTPUT.is_console();
    let (accent, quiet, normal) =
        if style { ("\x1b[95m", "\x1b[2m", "\x1b[0m") } else { ("", "", "") };
    let widest = items.iter().map(|(name, _)| name.chars().count() + 1).max().unwrap_or(0);
    let mut out = Writer::new(OUTPUT);
    for (name, info) in &items {
        let (color, mark) = if info.is_folder() { (accent, "/") } else { ("", "") };
        let bytes = if info.is_folder() { "".into() } else { size(info.size) };
        let gap = pad(widest.min(40), name.chars().count() + mark.len());
        let date = Date::from_seconds(info.modified);
        let _ =
            writeln!(out, "{color}{name}{mark}{normal}{gap}  {quiet}{bytes:>9}  {date}{normal}");
    }
}
