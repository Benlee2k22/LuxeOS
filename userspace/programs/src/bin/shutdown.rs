//! Turns the computer off.
#![no_std]
#![no_main]

luxe_sdk::program!(main);

fn main() {
    let problem = luxe_sdk::system::shut_down();
    luxe_sdk::fail!("Cannot turn off: {problem}")
}
