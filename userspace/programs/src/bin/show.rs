//! Shows text files, or its input: `show note.txt`.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec;

use luxe_sdk::files::File;
use luxe_sdk::streams::{INPUT, OUTPUT, Writer};
use luxe_sdk::{Error, arguments, fail};

luxe_sdk::program!(main);

fn main() {
    let mut out = Writer::new(OUTPUT);
    let mut last = b'\n';
    let mut buffer = vec![0; 64 * 1024];
    let mut show = |bytes: &[u8]| {
        out.push(bytes);
        last = *bytes.last().unwrap_or(&last);
    };
    let mut paths = arguments().peekable();
    if paths.peek().is_none() {
        if INPUT.is_console() {
            fail!("Which file? For example: show note.txt");
        }
        loop {
            match INPUT.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => show(&buffer[..read]),
                Err(e) => fail!("Cannot read the input: {e}"),
            }
        }
    }
    for path in paths {
        let mut copy = || -> Result<(), Error> {
            let file = File::open(&path)?;
            let mut offset = 0;
            loop {
                match file.read(offset, &mut buffer)? {
                    0 => return Ok(()),
                    read => {
                        show(&buffer[..read]);
                        offset += read as u64;
                    }
                }
            }
        };
        if let Err(e) = copy() {
            drop(out);
            fail!("Cannot show {path}: {e}")
        }
    }
    // Keep the next prompt on a line of its own.
    if last != b'\n' && OUTPUT.is_console() {
        out.push(b"\n");
    }
}
