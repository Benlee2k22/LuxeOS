//! Lists the devices of this computer.
#![no_std]
#![no_main]

use luxe_sdk::fail;
use luxe_sdk::system::{Report, report};

luxe_sdk::program!(main);

fn main() {
    match report(Report::Devices) {
        Ok(text) => luxe_programs::table(&text),
        Err(e) => fail!("Cannot describe the devices: {e}"),
    }
}
