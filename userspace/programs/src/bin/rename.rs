//! Renames or moves a file or folder: `rename note.txt Notes/first.txt`.
#![no_std]
#![no_main]

use luxe_sdk::files::rename;
use luxe_sdk::{Arguments, TextLine, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut arguments = Arguments::get();
    let mut from = TextLine::new();
    if let Some(word) = arguments.next_word() {
        from.push(format_args!("{word}"));
    }
    let Some(to) = arguments.next_word() else { fail!("For example: rename old.txt new.txt") };
    match rename(from.as_str(), to) {
        Ok(()) => print!("Now called {to}"),
        Err(e) => fail!("Cannot rename {}: {e}", from.as_str()),
    }
}
