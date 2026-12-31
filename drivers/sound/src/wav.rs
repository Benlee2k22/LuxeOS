//! WAV files. They come from anywhere, so nothing in them is trusted.

use alloc::vec::Vec;

use crate::{Frame, RATE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NotWav,
    /// Compressed, or an unusual kind of numbers.
    Unknown,
}

/// The sound in a file.
pub struct Wav<'a> {
    pub rate: u32,
    pub channels: u16,
    bytes_per_sample: usize,
    is_float: bool,
    data: &'a [u8],
}

impl<'a> Wav<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Self, Problem> {
        let rest = file.strip_prefix(b"RIFF").and_then(|rest| rest.get(4..));
        let mut rest = rest.and_then(|rest| rest.strip_prefix(b"WAVE")).ok_or(Problem::NotWav)?;
        let mut format = None;
        while let Some((head, body)) = rest.split_at_checked(8) {
            let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
            // Recordings that were cut off promise more than there is.
            let content = &body[..length.min(body.len())];
            match &head[..4] {
                b"fmt " => format = Some(content),
                b"data" => return Self::new(format.ok_or(Problem::NotWav)?, content),
                _ => {}
            }
            // Parts have an even length.
            let next = length.saturating_add(length & 1);
            rest = body.get(next..).unwrap_or(&[]);
        }
        Err(Problem::NotWav)
    }

    fn new(format: &[u8], data: &'a [u8]) -> Result<Self, Problem> {
        const EXTENSIBLE: u16 = 0xfffe;
        let word = |at: usize| Some(u16::from_le_bytes([*format.get(at)?, *format.get(at + 1)?]));
        let all = || {
            let rate = u32::from(word(4)?) | u32::from(word(6)?) << 16;
            Some((word(0)?, word(2)?, rate, word(14)?))
        };
        let (mut kind, channels, rate, bits) = all().ok_or(Problem::NotWav)?;
        if kind == EXTENSIBLE {
            kind = word(24).ok_or(Problem::NotWav)?;
        }
        let is_float = kind == 3;
        let is_known = matches!((kind, bits), (1, 8 | 16 | 24 | 32) | (3, 32));
        if !is_known || !(1..=8).contains(&channels) || !(1_000..=384_000).contains(&rate) {
            return Err(Problem::Unknown);
        }
        Ok(Self { rate, channels, bytes_per_sample: usize::from(bits) / 8, is_float, data })
    }

    /// Number of frames in the file, at its own rate.
    pub fn frames(&self) -> u64 {
        (self.data.len() / (self.bytes_per_sample * usize::from(self.channels))) as u64
    }

    /// Number of frames at the rate at which everything plays.
    pub fn length(&self) -> u64 {
        self.frames() * u64::from(RATE) / u64::from(self.rate)
    }

    fn sample(&self, frame: u64, channel: u16) -> i32 {
        let index = frame as usize * usize::from(self.channels) + usize::from(channel);
        let at = index * self.bytes_per_sample;
        match self.data.get(at..at + self.bytes_per_sample) {
            Some(&[a]) => (i32::from(a) - 128) << 8,
            Some(&[a, b]) => i32::from(i16::from_le_bytes([a, b])),
            Some(&[_, a, b]) => i32::from(i16::from_le_bytes([a, b])),
            Some(&[a, b, c, d]) if self.is_float => {
                // Turning a number that is none into an integer gives 0.
                (f32::from_le_bytes([a, b, c, d]).clamp(-1.0, 1.0) * 32_767.0) as i32
            }
            Some(&[_, _, a, b]) => i32::from(i16::from_le_bytes([a, b])),
            _ => 0,
        }
    }

    /// Computes sound at the common rate. `start` counts frames at that rate.
    /// Between the samples of the file, it follows straight lines.
    pub fn read(&self, start: u64, count: usize) -> Vec<Frame> {
        let (from, to) = (u64::from(self.rate), u64::from(RATE));
        let last = self.frames().saturating_sub(1);
        let end = self.length().min(start.saturating_add(count as u64));
        let right = u16::from(self.channels > 1);
        (start..end)
            .map(|at| {
                let place = at * from;
                let (frame, part) = (place / to, (place % to) as i64);
                [0, right].map(|channel| {
                    let here = i64::from(self.sample(frame, channel));
                    if part == 0 {
                        return here as i16;
                    }
                    let next = i64::from(self.sample((frame + 1).min(last), channel));
                    (here + (next - here) * part / to as i64) as i16
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(kind: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut f = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0".to_vec();
        f.extend(kind.to_le_bytes());
        f.extend(channels.to_le_bytes());
        f.extend(rate.to_le_bytes());
        f.extend([0; 6]);
        f.extend(bits.to_le_bytes());
        f.extend(b"data");
        f.extend((data.len() as u32).to_le_bytes());
        f.extend(data);
        f
    }

    #[test]
    fn reads_all_kinds_of_numbers() {
        let one = |kind, bits, data: &[u8]| {
            Wav::parse(&file(kind, 1, RATE, bits, data)).map(|wav| wav.read(0, 10)).unwrap()
        };
        assert_eq!(one(1, 8, &[128, 255, 0]), [[0; 2], [0x7f00; 2], [-0x8000; 2]]);
        assert_eq!(one(1, 16, &[1, 0, 0xff, 0xff]), [[1; 2], [-1; 2]]);
        assert_eq!(one(1, 24, &[9, 1, 0]), [[1; 2]]);
        assert_eq!(one(1, 32, &[9, 9, 1, 0]), [[1; 2]]);
        let floats: Vec<u8> =
            [1.0f32, -5.0, f32::NAN].iter().flat_map(|f| f.to_le_bytes()).collect();
        assert_eq!(one(3, 32, &floats), [[32_767; 2], [-32_767; 2], [0; 2]]);
    }

    #[test]
    fn changes_the_rate() {
        let data: Vec<u8> = [0i16, 100, 200, 300].iter().flat_map(|s| s.to_le_bytes()).collect();
        let bytes = file(1, 1, RATE / 2, 16, &data);
        let wav = Wav::parse(&bytes).unwrap();
        let left: Vec<i16> = wav.read(0, 100).iter().map(|f| f[0]).collect();
        assert_eq!(left, [0, 50, 100, 150, 200, 250, 300, 300]);
        assert_eq!(wav.read(2, 2), [[100; 2], [150; 2]]);
        assert!(wav.read(u64::MAX, 5).is_empty());
    }

    #[test]
    fn damaged_files_do_no_harm() {
        assert_eq!(Wav::parse(b"RIFF").err(), Some(Problem::NotWav));
        assert_eq!(Wav::parse(&file(85, 2, RATE, 16, &[])).err(), Some(Problem::Unknown));
        assert_eq!(Wav::parse(&file(1, 0, RATE, 16, &[])).err(), Some(Problem::Unknown));
        let good = file(1, 2, 44_100, 16, &[7; 64]);
        for length in 0..good.len() {
            if let Ok(wav) = Wav::parse(&good[..length]) {
                wav.read(0, 1000);
            }
        }
        for at in 0..good.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut bad = good.clone();
                bad[at] = value;
                if let Ok(wav) = Wav::parse(&bad) {
                    wav.read(0, 1000);
                }
            }
        }
    }
}
