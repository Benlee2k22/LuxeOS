use alloc::vec::Vec;

use crate::{Frame, RATE, SILENCE};

/// The sound of a new message: two soft notes that fade away, 200 ms in total.
pub fn chime() -> Vec<Frame> {
    const LENGTH: usize = RATE as usize / 5;
    const LATER: usize = LENGTH / 4;
    let mut frames = Vec::from([SILENCE; LENGTH]);
    // E and B, one after the other, which overlap.
    note(&mut frames, 659, 5000);
    note(&mut frames[LATER..], 988, 6000);
    frames
}

/// Adds a tone that starts softly and dies away.
fn note(frames: &mut [Frame], height: i64, strength: i64) {
    const RISE: i64 = 240;
    let length = frames.len() as i64;
    for (at, frame) in frames.iter_mut().enumerate() {
        let at = at as i64;
        let left = length - at;
        let loud = strength * left / length * left / length * at.min(RISE) / RISE;
        let part = ((wave(at * height) * loud) >> 15) as i16;
        *frame = frame.map(|old| old.saturating_add(part));
    }
}

/// A smooth wave from -32768 to 32768, close to a sine. `place` counts parts of
/// a round, `RATE` for a whole one.
fn wave(place: i64) -> i64 {
    let half = i64::from(RATE) / 2;
    let (round, place) = (place / half % 2, place % half);
    // The parabola through both ends of half a round.
    let height = place * (half - place) * 4 * 32_768 / (half * half);
    if round == 0 { height } else { -height }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_and_ends_in_silence() {
        let frames = chime();
        assert!(frames.len() <= RATE as usize / 5);
        let loudest = frames.iter().map(|f| f[0].unsigned_abs()).max().unwrap();
        assert!((3000..12_000).contains(&loudest));
        // No jump that would sound like a click.
        let jump = |f: &[Frame]| f[0][0].abs_diff(f[1][0]);
        assert!(frames.windows(2).map(jump).max().unwrap() < 1500);
        assert!(frames[0][0].abs() < 50 && frames.last().unwrap()[0].abs() < 50);
    }
}
