//! Shows what is running.
#![no_std]
#![no_main]

extern crate alloc;

use luxe_programs::size;
use luxe_sdk::system::{Report, report};
use luxe_sdk::{fail, print};

luxe_sdk::program!(main);

fn main() {
    let text = match report(Report::Programs) {
        Ok(text) => text,
        Err(e) => fail!("Cannot list the programs: {e}"),
    };
    print!("{:>6}  {:<12}{:>10}{:>12}{:>9}", "Number", "Name", "Memory", "Processor", "Threads");
    for line in text.lines() {
        let mut parts = line.split('\t');
        let mut next = || parts.next().unwrap_or("");
        let (number, threads, memory, time) = (next(), next(), next(), next());
        let (place, name, arguments) = (next(), next(), next());
        let time: u64 = time.parse().unwrap_or(0);
        let time = alloc::format!("{}.{:02} s", time / 1_000_000, time / 10_000 % 100);
        let memory = size(memory.parse().unwrap_or(0));
        let place = if place == "back" { "in the background " } else { "" };
        print!("{number:>6}  {name:<12}{memory:>10}{time:>12}{threads:>9}  {place}{arguments}");
    }
}
