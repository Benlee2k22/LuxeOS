//! Shows the lines that contain a text: `search milk list.txt`.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

use luxe_sdk::streams::{INPUT, OUTPUT, Writer};
use luxe_sdk::{arguments, exit, fail, files};

luxe_sdk::program!(main);

fn main() {
    let mut words = arguments();
    let Some(wanted) = words.next() else { fail!("For example: search milk list.txt") };
    let wanted = wanted.to_lowercase();
    let paths: Vec<String> = words.collect();
    let mut out = Writer::new(OUTPUT);
    let mut found = false;
    let mut search = |bytes: &[u8], name: Option<&str>| {
        let text = String::from_utf8_lossy(bytes);
        for line in text.lines().filter(|line| line.to_lowercase().contains(&wanted)) {
            if let Some(name) = name {
                out.push(name.as_bytes());
                out.push(b": ");
            }
            out.push(line.as_bytes());
            out.push(b"\n");
            found = true;
        }
    };
    if paths.is_empty() {
        if INPUT.is_console() {
            fail!("In which file? For example: search milk list.txt");
        }
        match INPUT.read_to_end() {
            Ok(bytes) => search(&bytes, None),
            Err(e) => fail!("Cannot read the input: {e}"),
        }
    }
    for path in &paths {
        match files::read(path) {
            Ok(bytes) => search(&bytes, (paths.len() > 1).then_some(path)),
            Err(e) => fail!("Cannot search {path}: {e}"),
        }
    }
    drop(out);
    if !found {
        exit(1);
    }
}
