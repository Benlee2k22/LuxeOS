//! Shows the kernel log.
#![no_std]
#![no_main]

use luxe_sdk::streams::{OUTPUT, Writer};
use luxe_sdk::system::{Report, report};

luxe_sdk::program!(main);

fn main() {
    match report(Report::Log) {
        Ok(text) => Writer::new(OUTPUT).push(text.as_bytes()),
        Err(e) => luxe_sdk::fail!("Cannot read the log: {e}"),
    }
}
