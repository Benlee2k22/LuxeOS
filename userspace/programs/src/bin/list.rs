//! Lists a folder: `list` or `list Documents`.
#![no_std]
#![no_main]

use luxe_sdk::files::Folder;
use luxe_sdk::{Arguments, TextLine, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut arguments = Arguments::get();
    let path = arguments.next_word().unwrap_or("/");
    let mut folder = match Folder::open(path) {
        Ok(folder) => folder,
        Err(e) => fail!("Cannot list {path}: {e}"),
    };
    let mut names = TextLine::new();
    let mut count = 0;
    loop {
        match folder.next_item() {
            Ok(Some((name, info))) => {
                let before = if count == 0 { "" } else { ", " };
                let after = if info.folder { "/" } else { "" };
                names.push(format_args!("{before}{name}{after}"));
                count += 1;
            }
            Ok(None) => break,
            Err(e) => fail!("Cannot list {path}: {e}"),
        }
    }
    match count {
        0 => print!("The folder is empty"),
        _ => print!("{count}: {}", names.as_str()),
    }
}
