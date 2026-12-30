//! Saves a text file: `write note.txt Hello`. Without a text it saves its input.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;

use luxe_programs::size;
use luxe_sdk::files::File;
use luxe_sdk::streams::INPUT;
use luxe_sdk::{Error, arguments, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut words = arguments();
    let Some(path) = words.next() else { fail!("For example: write note.txt Hello") };
    let text = words.rest();
    let bytes = if text.is_empty() {
        if INPUT.is_console() {
            print!("Type the text. Ctrl+D on an empty line saves it.");
        }
        match INPUT.read_to_end() {
            Ok(bytes) => bytes,
            Err(e) => fail!("Cannot read the input: {e}"),
        }
    } else {
        let mut bytes = Vec::from(text);
        bytes.push(b'\n');
        bytes
    };
    match write(&path, &bytes) {
        Ok(()) => print!("Saved {path}, {}", size(bytes.len() as u64)),
        Err(e) => fail!("Cannot write {path}: {e}"),
    }
}

fn write(path: &str, bytes: &[u8]) -> Result<(), Error> {
    let file = File::change(path)?;
    file.set_size(0)?;
    file.write(0, bytes)?;
    file.close()
}
