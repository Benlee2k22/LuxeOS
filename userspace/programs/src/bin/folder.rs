//! Creates a folder: `folder Documents`.
#![no_std]
#![no_main]

use luxe_sdk::files::create_folder;
use luxe_sdk::{Arguments, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut arguments = Arguments::get();
    let Some(path) = arguments.next_word() else { fail!("Which name? For example: folder Notes") };
    match create_folder(path) {
        Ok(()) => print!("Created {path}"),
        Err(e) => fail!("Cannot create {path}: {e}"),
    }
}
