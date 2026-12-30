//! Counts lines, words and bytes: `count note.txt`.
#![no_std]
#![no_main]

use luxe_sdk::streams::INPUT;
use luxe_sdk::{arguments, fail, files, print};

luxe_sdk::program!(main);

fn main() {
    let path = arguments().next();
    if path.is_none() && INPUT.is_console() {
        fail!("Which file? For example: count note.txt");
    }
    let bytes = match &path {
        Some(path) => files::read(path),
        None => INPUT.read_to_end(),
    };
    let bytes = match bytes {
        Ok(bytes) => bytes,
        Err(e) => fail!("Cannot read {}: {e}", path.as_deref().unwrap_or("the input")),
    };
    // A last line without an end counts as well.
    let ends = bytes.iter().filter(|&&b| b == b'\n').count();
    let lines = ends + usize::from(bytes.last().is_some_and(|&b| b != b'\n'));
    let words = bytes.split(u8::is_ascii_whitespace).filter(|word| !word.is_empty()).count();
    print!("{lines} lines, {words} words, {} bytes", bytes.len());
}
