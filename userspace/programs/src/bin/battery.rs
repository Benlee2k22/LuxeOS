//! Shows batteries and temperatures.
#![no_std]
#![no_main]

extern crate alloc;

use luxe_sdk::power::{Power, State};
use luxe_sdk::print;

luxe_sdk::program!(main);

fn main() {
    let power = Power::read();
    if power.batteries.is_empty() {
        print!("This computer has no battery, or does not tell about it.");
    }
    for battery in &power.batteries {
        let percent = battery.percent.map_or("?".into(), |p| alloc::format!("{p}%"));
        let (state, until) = match battery.state {
            State::Charging => ("charging", "full"),
            State::Discharging => ("in use", "empty"),
            State::Resting => ("not in use", ""),
        };
        match battery.minutes {
            Some(m) => print!("Battery {percent}, {state}, {until} in {}:{:02} h", m / 60, m % 60),
            None => print!("Battery {percent}, {state}"),
        }
    }
    match power.is_plugged_in {
        Some(true) => print!("The computer is plugged in."),
        Some(false) => print!("The computer is not plugged in."),
        None => {}
    }
    for (name, value) in &power.temperatures {
        print!("{name}: {}.{} °C", value / 10, (value % 10).abs());
    }
    if power.temperatures.is_empty() {
        print!("There is no temperature sensor that Luxe OS knows.");
    }
}
