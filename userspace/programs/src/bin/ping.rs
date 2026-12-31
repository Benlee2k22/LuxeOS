//! Measures how fast another computer answers: `ping example.com`.
#![no_std]
#![no_main]

use luxe_sdk::{arguments, fail, print, sleep};
use luxe_web::{Problem, Shown, ping};

luxe_sdk::program!(main);

fn main() {
    let mut words = arguments();
    let Some(host) = words.next() else { fail!("For example: ping example.com") };
    let count = words.next().map_or(Some(4), |count| count.parse().ok());
    let Some(count @ 1..=1000) = count else {
        fail!("How often? For example: ping example.com 10")
    };
    let mut answers = 0;
    for number in 1..=count {
        match ping(&host) {
            Ok((address, micros)) => {
                let tenths = (micros + 50) / 100;
                answers += 1;
                print!("{} answered after {}.{} ms", Shown(address), tenths / 10, tenths % 10);
            }
            Err(Problem::NoAnswer) => print!("No answer"),
            Err(problem) => fail!("Cannot reach {host}: {problem}"),
        }
        if number < count {
            sleep(700_000);
        }
    }
    if answers == 0 {
        fail!("{host} does not answer. Many computers ignore ping on purpose");
    }
}
