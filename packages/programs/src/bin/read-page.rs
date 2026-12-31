//! Shows the text of a web page: `read-page example.com`.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

use luxe_package_logic::page::{text, title};
use luxe_sdk::streams::{OUTPUT, Writer};
use luxe_sdk::{arguments, fail};
use luxe_web::{Failure, Url, get};

luxe_sdk::program!(main);

/// Longer pages are cut off.
const LONGEST: usize = 8 << 20;

fn main() {
    let Some(address) = arguments().next() else { fail!("For example: read-page example.com") };
    let Some(url) = Url::parse(&address) else { fail!("{address} is not a web address") };
    let mut page = Vec::new();
    let result = get(
        &url,
        |_| Ok(()),
        |bytes| {
            page.extend_from_slice(bytes);
            if page.len() > LONGEST { Err(Failure::Stopped) } else { Ok(()) }
        },
    );
    match result {
        Ok(()) | Err(Failure::Stopped) => {}
        Err(failure) => fail!("Cannot read {url}: {failure}"),
    }
    let page = String::from_utf8_lossy(&page);
    let mut out = Writer::new(OUTPUT);
    if let Some(title) = title(&page) {
        let line = if OUTPUT.is_console() { format!("\x1b[95m{title}\x1b[0m") } else { title };
        let _ = writeln!(out, "{line}\n");
    }
    let _ = writeln!(out, "{}", text(&page));
}
