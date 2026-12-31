//! Finds the address of a name: `lookup example.com`.
#![no_std]
#![no_main]

use luxe_sdk::{arguments, fail, print};
use luxe_web::{Shown, lookup};

luxe_sdk::program!(main);

fn main() {
    let Some(host) = arguments().next() else { fail!("For example: lookup example.com") };
    match lookup(&host) {
        Ok(address) => print!("{}", Shown(address)),
        Err(problem) => fail!("Cannot find {host}: {problem}"),
    }
}
