//! Moves or renames: `move note.txt Notes`.
#![no_std]
#![no_main]

use luxe_programs::target;
use luxe_sdk::files::rename;
use luxe_sdk::{arguments, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut paths = arguments();
    let (Some(from), Some(to), None) = (paths.next(), paths.next(), paths.next()) else {
        fail!("For example: move old.txt new.txt")
    };
    let to = target(&from, &to);
    match rename(&from, &to) {
        Ok(()) => print!("{from} is now {to}"),
        Err(e) => fail!("Cannot move {from}: {e}"),
    }
}
