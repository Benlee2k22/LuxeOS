//! Shows how long the system has been running. Sleeps in between.
#![no_std]
#![no_main]

use luxe_sdk::{print, sleep, time};

luxe_sdk::program!(main);

fn main(_: u64) {
    loop {
        let seconds = time() / 1_000_000;
        print!("Up for {} min {:02} s", seconds / 60, seconds % 60);
        sleep((seconds + 1) * 1_000_000 - time().min((seconds + 1) * 1_000_000));
    }
}
