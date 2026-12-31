//! Plays a song or a tone: `play song.mp3`, `play tone 440`.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;

use luxe_music::Song;
use luxe_sdk::sound::{RATE, Sound};
use luxe_sdk::{Error, arguments, fail, files, print};

luxe_sdk::program!(main);

fn main() {
    let words: Vec<_> = arguments().collect();
    let words: Vec<&str> = words.iter().map(AsRef::as_ref).collect();
    let sound = || match Sound::open() {
        Ok(sound) => sound,
        Err(Error::NotFound) => fail!("There is no sound card that Luxe OS knows."),
        Err(e) => fail!("Cannot play: {e}"),
    };
    match words[..] {
        ["tone", height] => {
            let Some(height) = height.parse().ok().filter(|h| (20..=20_000).contains(h)) else {
                fail!("The height of a tone is a number from 20 to 20000.");
            };
            tone(&sound(), height);
        }
        [path] => {
            let bytes = match files::read(path) {
                Ok(bytes) => bytes,
                Err(e) => fail!("Cannot play {path}: {e}"),
            };
            let Ok(mut song) = Song::new(bytes) else {
                fail!("Cannot play {path}: it is neither WAV nor MP3, or of an unusual kind.");
            };
            let seconds = song.length() / u64::from(RATE);
            print!("{} Hz, {}:{:02}. Ctrl+C stops it.", song.rate, seconds / 60, seconds % 60);
            let sound = sound();
            for start in (0..song.length()).step_by(4800) {
                if sound.play(&song.read(start, 4800)).is_err() {
                    return;
                }
            }
        }
        _ => fail!("Say what to play: play song.mp3, or play tone 440"),
    }
}

/// One second of an even tone, which starts and ends softly.
fn tone(sound: &Sound, height: u32) {
    // A point goes round in a circle, computed with whole numbers.
    const ONE: i64 = 1 << 30;
    let angle = 2.0 * core::f64::consts::PI * f64::from(height) / f64::from(RATE);
    // The first members of the well-known series are exact enough, because the
    // angle is below 3.
    let (mut sine, mut cosine) = (0.0, 0.0);
    let mut member = 1.0;
    for index in 0..30 {
        match index % 4 {
            0 => cosine += member,
            1 => sine += member,
            2 => cosine -= member,
            _ => sine -= member,
        }
        member *= angle / f64::from(index + 1);
    }
    let (sine, cosine) = ((sine * ONE as f64) as i64, (cosine * ONE as f64) as i64);
    let (mut x, mut y) = (ONE, 0i64);
    let frames: Vec<[i16; 2]> = (0..i64::from(RATE))
        .map(|index| {
            (x, y) = ((x * cosine - y * sine) >> 30, (x * sine + y * cosine) >> 30);
            let edge = index.min(i64::from(RATE) - index).min(2400);
            [((y >> 16) * edge / 2400) as i16; 2]
        })
        .collect();
    let _ = sound.play(&frames);
}
