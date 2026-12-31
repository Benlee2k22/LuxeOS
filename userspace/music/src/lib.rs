//! Songs: WAV and MP3 files, at the rate at which Luxe OS plays everything.
//!
//! Such files come from anywhere. `nanomp3` decodes MP3 without unsafe code.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod mp3;

use alloc::boxed::Box;
use alloc::vec::Vec;

use luxe_sound::wav::Wav;
use luxe_sound::{Frame, RATE};

use mp3::Mp3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Neither WAV nor MP3.
    Unknown,
    /// Nothing in it can be heard.
    Empty,
}

enum Kind {
    Wav(Vec<u8>),
    Mp3(Box<Mp3>),
}

pub struct Song {
    kind: Kind,
    length: u64,
    /// The rate in the file, which can be another one.
    pub rate: u32,
}

/// Whether a file with this name may be a song.
pub fn is_song(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    ["wav", "mp3"].iter().any(|known| ending.eq_ignore_ascii_case(known))
}

impl Song {
    pub fn new(file: Vec<u8>) -> Result<Self, Problem> {
        let (kind, length, rate) = if file.starts_with(b"RIFF") {
            let wav = Wav::parse(&file).map_err(|_| Problem::Unknown)?;
            let (length, rate) = (wav.length(), wav.rate);
            (Kind::Wav(file), length, rate)
        } else {
            let song = Mp3::new(file).ok_or(Problem::Unknown)?;
            let (length, rate) = (at_our_rate(song.length, song.rate), song.rate);
            (Kind::Mp3(Box::new(song)), length, rate)
        };
        if length == 0 { Err(Problem::Empty) } else { Ok(Self { kind, length, rate }) }
    }

    /// Number of frames. `RATE` of them are a second.
    pub fn length(&self) -> u64 {
        self.length
    }

    /// The part of the song that starts at a frame. Shorter at the end.
    pub fn read(&mut self, start: u64, count: usize) -> Vec<Frame> {
        match &mut self.kind {
            Kind::Wav(file) => Wav::parse(file).map_or(Vec::new(), |wav| wav.read(start, count)),
            Kind::Mp3(song) => {
                let end = self.length.min(start.saturating_add(count as u64));
                let (from, to) = (u64::from(song.rate), u64::from(RATE));
                (start..end)
                    .map(|at| {
                        // Straight lines between the samples of the file.
                        let (place, part) = (at * from / to, (at * from % to) as i64);
                        let (here, next) = (song.frame(place), song.frame(place + 1));
                        [0, 1].map(|side| {
                            let (here, next) = (i64::from(here[side]), i64::from(next[side]));
                            (here + (next - here) * part / to as i64) as i16
                        })
                    })
                    .collect()
            }
        }
    }
}

fn at_our_rate(frames: u64, rate: u32) -> u64 {
    frames * u64::from(RATE) / u64::from(rate.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three seconds of 440 Hz at 44.1 kHz, made with LAME.
    const TONE: &[u8] = include_bytes!("../tests/tone.mp3");

    /// How often a wave crosses zero upwards, per second.
    fn height(frames: &[Frame]) -> f64 {
        let ups = frames.windows(2).filter(|w| w[0][0] < 0 && w[1][0] >= 0).count();
        ups as f64 * f64::from(RATE) / frames.len() as f64
    }

    #[test]
    fn plays_an_mp3_file() {
        let mut song = Song::new(TONE.to_vec()).unwrap();
        assert_eq!(song.rate, 44_100);
        // Without what the encoder added at both ends.
        assert!(song.length().abs_diff(3 * u64::from(RATE)) < 50, "{}", song.length());
        let all = song.read(0, usize::MAX);
        assert_eq!(all.len() as u64, song.length());
        assert!((height(&all) - 440.0).abs() < 1.0, "{}", height(&all));
        let loudest = all.iter().map(|f| f[0].unsigned_abs()).max().unwrap();
        assert!((3_500..4_700).contains(&loudest), "{loudest}");
    }

    #[test]
    fn jumping_gives_the_same_sound() {
        let mut song = Song::new(TONE.to_vec()).unwrap();
        let all = song.read(0, usize::MAX);
        for start in [100_000, 5, 70_001, 143_000, 0] {
            let part = song.read(start, 900);
            let expected = &all[start as usize..start as usize + 900];
            let largest = part.iter().zip(expected).map(|(a, b)| a[0].abs_diff(b[0])).max();
            assert!(largest <= Some(2), "at {start}: {largest:?}");
        }
        assert!(song.read(u64::MAX - 1, 10).is_empty());
    }

    #[test]
    fn damaged_files_do_no_harm() {
        assert_eq!(Song::new(Vec::new()).err(), Some(Problem::Unknown));
        assert_eq!(Song::new(vec![0; 9000]).err(), Some(Problem::Unknown));
        let mut chance = 7u32;
        let mut next = || {
            chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (chance >> 8) as usize
        };
        for _ in 0..60 {
            let mut file = TONE[..next() % TONE.len()].to_vec();
            for _ in 0..next() % 40 {
                if !file.is_empty() {
                    let at = next() % file.len();
                    file[at] = next() as u8;
                }
            }
            if let Ok(mut song) = Song::new(file) {
                song.read(song.length() / 2, 30_000);
                song.read(0, 5_000);
            }
        }
    }

    #[test]
    fn knows_songs_by_their_names() {
        assert!(is_song("a.b.MP3") && is_song("x.wav"));
        assert!(!is_song("mp3") && !is_song("a.txt"));
    }
}
