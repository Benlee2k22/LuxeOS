//! Finds files and folders by a part of their name: `find note`.
#![no_std]
#![no_main]

extern crate alloc;

use core::fmt::Write;

use luxe_programs::{child, walk};
use luxe_sdk::streams::{OUTPUT, Writer};
use luxe_sdk::{arguments, complain, fail};

luxe_sdk::program!(main);

fn main() {
    let mut words = arguments();
    let Some(wanted) = words.next() else { fail!("For example: find note") };
    let wanted = wanted.to_lowercase();
    let start = words.next().unwrap_or_default();
    let mut out = Writer::new(OUTPUT);
    let mut found = false;
    let result = walk(&start, &mut |folder, name, info| {
        if name.to_lowercase().contains(&wanted) {
            let mark = if info.is_folder() { "/" } else { "" };
            let _ = writeln!(out, "{}{mark}", child(folder, name));
            found = true;
        }
        Ok(())
    });
    drop(out);
    match result {
        Err(e) => fail!("Cannot search {start}: {e}"),
        Ok(()) if !found => complain!("Nothing found"),
        Ok(()) => {}
    }
}
