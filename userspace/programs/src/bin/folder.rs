//! Creates folders: `folder Documents`.
#![no_std]
#![no_main]

use luxe_sdk::files::create_folder;
use luxe_sdk::{arguments, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut paths = arguments().peekable();
    if paths.peek().is_none() {
        fail!("For example: folder Notes");
    }
    for path in paths {
        match create_folder(&path) {
            Ok(()) => print!("Created {path}"),
            Err(e) => fail!("Cannot create {path}: {e}"),
        }
    }
}
