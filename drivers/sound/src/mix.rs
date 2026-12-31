/// One moment: left and right.
pub type Frame = [i16; 2];

pub const SILENCE: Frame = [0, 0];

/// How much of a sound remains at a volume from 0 to 100, in parts of 65,536.
///
/// Ears hear steps of loudness as multiples, so the scale is curved.
pub fn gain(volume: u8) -> u32 {
    let volume = u32::from(volume.min(100));
    volume * volume * 65_536 / 10_000
}

/// Adds sounds to what already plays. Too loud sums stop at the limit instead of
/// turning around.
pub fn add(into: &mut [Frame], from: &[Frame], gain: u32) {
    for (into, from) in into.iter_mut().zip(from) {
        for (into, from) in into.iter_mut().zip(from) {
            let part = ((i64::from(*from) * i64::from(gain)) >> 16) as i32;
            let sum = i32::from(*into) + part;
            *into = sum.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_volume_changes_nothing() {
        let mut out = [SILENCE; 2];
        add(&mut out, &[[1000, -32_768], [7, 8]], gain(100));
        assert_eq!(out, [[1000, -32_768], [7, 8]]);
        add(&mut out, &[[1; 2]; 2], gain(0));
        assert_eq!(out[0], [1000, -32_768]);
    }

    #[test]
    fn loud_sums_stop_at_the_limit() {
        let mut out = [[30_000, -30_000]];
        add(&mut out, &[[30_000, -30_000]], gain(100));
        assert_eq!(out, [[i16::MAX, i16::MIN]]);
    }

    #[test]
    fn volume_rises_steadily() {
        assert!((0..100).all(|v| gain(v) < gain(v + 1)));
        assert_eq!(gain(255), 65_536);
    }
}
