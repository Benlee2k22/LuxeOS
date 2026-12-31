//! Turns the bytes of a PS/2 mouse into movements.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Movement to the right and downwards.
    pub x: i32,
    pub y: i32,
    /// Bit 0: left, bit 1: right, bit 2: middle.
    pub buttons: u8,
    /// Steps of the wheel, downwards.
    pub wheel: i32,
}

/// Collects the three or four bytes of a report.
pub struct Decoder {
    bytes: [u8; 4],
    count: usize,
    length: usize,
}

impl Decoder {
    pub const fn new(has_wheel: bool) -> Self {
        Self { bytes: [0; 4], count: 0, length: if has_wheel { 4 } else { 3 } }
    }

    pub fn push(&mut self, byte: u8) -> Option<Report> {
        const ALWAYS_SET: u8 = 1 << 3;
        const TOO_FAR: u8 = 0b11 << 6;
        // If a byte got lost, wait for one that can be the first.
        if self.count == 0 && byte & ALWAYS_SET == 0 {
            return None;
        }
        self.bytes[self.count] = byte;
        self.count += 1;
        if self.count < self.length {
            return None;
        }
        self.count = 0;
        let [first, x, y, wheel] = self.bytes;
        // The ninth bit of each movement, its sign, is in the first byte.
        let signed = |low: u8, sign: u8| i32::from(low) - (i32::from(first >> sign & 1) << 8);
        let far = first & TOO_FAR != 0;
        let has_wheel = self.length == 4;
        Some(Report {
            x: if far { 0 } else { signed(x, 4) },
            // Mice count upwards.
            y: if far { 0 } else { -signed(y, 5) },
            buttons: first & 0b111,
            wheel: if has_wheel { i32::from((wheel << 4) as i8 >> 4) } else { 0 },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(decoder: &mut Decoder, bytes: &[u8]) -> Vec<Report> {
        bytes.iter().filter_map(|&b| decoder.push(b)).collect()
    }

    #[test]
    fn movements_buttons_and_wheel() {
        let mut mouse = Decoder::new(true);
        let reports = all(&mut mouse, &[0x08, 5, 3, 0, 0x39, 0xfe, 0xff, 0x0f, 0x0c, 0, 0, 1]);
        let report = |x, y, buttons, wheel| Report { x, y, buttons, wheel };
        assert_eq!(reports, [report(5, -3, 0, 0), report(-2, 1, 1, -1), report(0, 0, 4, 1)]);
        assert_eq!(all(&mut Decoder::new(false), &[0x0a, 1, 0]), [report(1, 0, 2, 0)]);
    }

    #[test]
    fn lost_bytes_and_overflow() {
        let mut mouse = Decoder::new(false);
        // The rest of a report whose start is missing.
        assert!(all(&mut mouse, &[3, 0]).is_empty());
        assert_eq!(all(&mut mouse, &[0x08, 1, 0])[0].x, 1);
        assert_eq!(all(&mut mouse, &[0x48, 255, 0])[0].x, 0);
    }
}
