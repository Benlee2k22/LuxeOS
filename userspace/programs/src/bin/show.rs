//! Shows the start of a text file: `show note.txt`.
#![no_std]
#![no_main]

use luxe_sdk::files::File;
use luxe_sdk::{Arguments, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut arguments = Arguments::get();
    let Some(path) = arguments.next_word() else { fail!("Which file? For example: show note.txt") };
    let mut bytes = [0; luxe_sdk::abi::LONGEST_TEXT];
    let length = match File::open(path).and_then(|file| file.read(0, &mut bytes)) {
        Ok(length) => length,
        Err(e) => fail!("Cannot show {path}: {e}"),
    };
    // The end can fall into the middle of a character.
    let text = match core::str::from_utf8(&bytes[..length]) {
        Ok(text) => text,
        Err(e) if e.error_len().is_none() => {
            core::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or("")
        }
        Err(_) => fail!("{path} is not a text file"),
    };
    match text.lines().next() {
        Some(line) => print!("{line}"),
        None => print!("The file is empty"),
    }
}
