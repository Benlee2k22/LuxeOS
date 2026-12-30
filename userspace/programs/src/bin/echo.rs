//! Repeats a text: `echo Hello`.
#![no_std]
#![no_main]

luxe_sdk::program!(main);

fn main() {
    luxe_sdk::print!("{}", luxe_sdk::arguments().rest());
}
