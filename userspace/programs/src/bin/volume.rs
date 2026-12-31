//! Shows or changes the volume: `volume 50`, `volume off`, `volume on`.
#![no_std]
#![no_main]

use luxe_sdk::sound::{Volume, set_volume, volume};
use luxe_sdk::{arguments, fail, print};

luxe_sdk::program!(main);

fn main() {
    let Some(old) = volume() else { fail!("There is no sound card that Luxe OS knows.") };
    let new = match arguments().next().as_deref() {
        None => old,
        Some("off") => Volume { is_muted: true, ..old },
        Some("on") => Volume { is_muted: false, ..old },
        Some(word) => match word.trim_end_matches('%').parse() {
            Ok(level @ 0..=100) => Volume { level, is_muted: false },
            _ => fail!("The volume is a number from 0 to 100, or on, or off."),
        },
    };
    if new != old
        && let Err(e) = set_volume(new)
    {
        fail!("Cannot change the volume: {e}");
    }
    let muted = if new.is_muted { ", but sound is off" } else { "" };
    print!("Volume {}{muted}", new.level);
}
