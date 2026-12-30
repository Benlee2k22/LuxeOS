//! Writes a text file: `write note.txt Hello`. Replaces old contents.
#![no_std]
#![no_main]

use luxe_sdk::files::File;
use luxe_sdk::{Arguments, Error, TextLine, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut arguments = Arguments::get();
    let mut path = TextLine::new();
    match arguments.next_word() {
        Some(word) => path.push(format_args!("{word}")),
        None => fail!("What? For example: write note.txt Hello"),
    }
    let (path, text) = (path.as_str(), arguments.rest());
    match write(path, text) {
        Ok(()) => print!("Saved {path}, {} bytes", text.len()),
        Err(e) => fail!("Cannot write {path}: {e}"),
    }
}

fn write(path: &str, text: &str) -> Result<(), Error> {
    let file = File::change(path)?;
    file.set_size(0)?;
    file.write(0, text.as_bytes())?;
    file.close()
}
