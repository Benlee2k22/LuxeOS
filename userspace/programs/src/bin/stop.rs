//! Stops programs by name or number: `stop primes`.
#![no_std]
#![no_main]

use luxe_sdk::programs::stop;
use luxe_sdk::system::{Report, report};
use luxe_sdk::{arguments, fail, print, process_id};

luxe_sdk::program!(main);

fn main() {
    let Some(wanted) = arguments().next() else { fail!("Which program? For example: stop primes") };
    let text = report(Report::Programs).unwrap_or_default();
    let mut stopped = 0;
    for line in text.lines() {
        let mut parts = line.split('\t');
        let number = parts.next().unwrap_or("");
        let name = parts.nth(4).unwrap_or("");
        let Ok(id) = number.parse::<u64>() else { continue };
        if (number != wanted && !name.eq_ignore_ascii_case(&wanted)) || id == process_id() {
            continue;
        }
        match stop(id) {
            Ok(()) => stopped += 1,
            Err(e) => fail!("Cannot stop {name}: {e}"),
        }
    }
    match stopped {
        0 => fail!("{wanted} is not running"),
        1 => print!("Stopped {wanted}"),
        _ => print!("Stopped {wanted}, {stopped} times"),
    }
}
