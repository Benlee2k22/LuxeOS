//! Shows date and time.
#![no_std]
#![no_main]

luxe_sdk::program!(main);

fn main() {
    luxe_sdk::print!("{}", luxe_sdk::system::date());
}
