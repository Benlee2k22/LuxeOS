//! Lets the computer sleep until somebody presses a key.
#![no_std]
#![no_main]

luxe_sdk::program!(main);

fn main() {
    if let Err(problem) = luxe_sdk::power::sleep() {
        luxe_sdk::fail!("The computer cannot sleep: {problem}")
    }
}
