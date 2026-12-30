//! Restarts the computer.
#![no_std]
#![no_main]

luxe_sdk::program!(main);

fn main() {
    let problem = luxe_sdk::system::restart();
    luxe_sdk::fail!("Cannot restart: {problem}")
}
