//! Deletes a file or an empty folder: `delete note.txt`.
#![no_std]
#![no_main]

use luxe_sdk::files::remove;
use luxe_sdk::{Arguments, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut arguments = Arguments::get();
    let Some(path) = arguments.next_word() else { fail!("What? For example: delete note.txt") };
    match remove(path) {
        Ok(()) => print!("Deleted {path}"),
        Err(e) => fail!("Cannot delete {path}: {e}"),
    }
}
