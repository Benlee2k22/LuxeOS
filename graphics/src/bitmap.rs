//! Pictures with transparency, such as icons and the wallpaper.
//!
//! Files use the open QOI format (https://qoiformat.org), which is lossless and
//! needs very little code. `cargo xtask` makes them from PNG files.

use alloc::vec;
use alloc::vec::Vec;

use crate::Rect;

/// No side of a picture may be longer.
const LONGEST_SIDE: usize = 8192;

/// A picture in memory. Pixels are `0xAARRGGBB`, with colours that are already
/// multiplied by their opacity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bitmap {
    pub width: i32,
    pub height: i32,
    /// Nothing shines through, so it can be copied.
    pub(crate) is_opaque: bool,
    pub(crate) pixels: Vec<u32>,
}

fn premultiply([r, g, b, a]: [u8; 4]) -> u32 {
    let part = |value: u8| (u32::from(value) * u32::from(a) + 127) / 255;
    u32::from(a) << 24 | part(r) << 16 | part(g) << 8 | part(b)
}

impl Bitmap {
    fn new(width: i32, height: i32, pixels: Vec<u32>) -> Self {
        let is_opaque = pixels.iter().all(|pixel| pixel >> 24 == 255);
        Self { width, height, is_opaque, pixels }
    }

    /// Reads a QOI file. Returns `None` if it is damaged.
    pub fn decode(file: &[u8]) -> Option<Self> {
        let (header, mut data) = file.split_at_checked(14)?;
        let side = |at: usize| {
            let side = u32::from_be_bytes(*header[at..].first_chunk()?) as usize;
            (1..=LONGEST_SIDE).contains(&side).then_some(side)
        };
        if header[..4] != *b"qoif" {
            return None;
        }
        let (width, height) = (side(4)?, side(8)?);
        let mut pixels = Vec::with_capacity(width * height);
        let mut seen = [[0u8; 4]; 64];
        let mut pixel = [0, 0, 0, 255];
        while pixels.len() < width * height {
            let (&tag, rest) = data.split_first()?;
            data = rest;
            let mut times = 1;
            let mut take = |count: usize| {
                let (taken, rest) = data.split_at_checked(count)?;
                data = rest;
                Some(taken)
            };
            match (tag >> 6, tag & 0x3f) {
                (3, 0x3e) => pixel[..3].copy_from_slice(take(3)?),
                (3, 0x3f) => pixel.copy_from_slice(take(4)?),
                (0, index) => pixel = seen[usize::from(index)],
                (1, _) => {
                    for (at, shift) in [4, 2, 0].into_iter().enumerate() {
                        pixel[at] = pixel[at].wrapping_add((tag >> shift & 3).wrapping_sub(2));
                    }
                }
                (2, green) => {
                    let next = take(1)?[0];
                    let green = green.wrapping_sub(32);
                    let change = [(next >> 4).wrapping_sub(8), 0, (next & 15).wrapping_sub(8)];
                    for (value, change) in pixel.iter_mut().zip(change) {
                        *value = value.wrapping_add(green).wrapping_add(change);
                    }
                }
                (_, run) => times = usize::from(run) + 1,
            }
            let [r, g, b, a] = pixel.map(usize::from);
            seen[(r * 3 + g * 5 + b * 7 + a * 11) % 64] = pixel;
            let times = times.min(width * height - pixels.len());
            pixels.extend(core::iter::repeat_n(premultiply(pixel), times));
        }
        Some(Self::new(width as i32, height as i32, pixels))
    }

    /// Makes a picture from red, green, blue and opacity of every pixel. Returns
    /// `None` if there are not enough of them.
    pub fn from_rgba(
        width: i32,
        height: i32,
        pixels: impl Iterator<Item = [u8; 4]>,
    ) -> Option<Self> {
        let sides = 1..=LONGEST_SIDE as i32;
        if !sides.contains(&width) || !sides.contains(&height) {
            return None;
        }
        let count = width as usize * height as usize;
        let mut all = Vec::with_capacity(count);
        all.extend(pixels.take(count).map(premultiply));
        (all.len() == count).then(|| Self::new(width, height, all))
    }

    pub fn row(&self, y: i32) -> &[u32] {
        let start = y as usize * self.width as usize;
        &self.pixels[start..start + self.width as usize]
    }

    /// A copy with another size.
    pub fn scaled(&self, width: i32, height: i32) -> Self {
        self.part_scaled(Rect::new(0, 0, self.width, self.height), width, height)
    }

    /// A copy that fills an area of this size without changing the proportions.
    /// What does not fit is cut off on both sides.
    pub fn covering(&self, width: i32, height: i32) -> Self {
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        let (to_w, to_h) = (i64::from(width.max(1)), i64::from(height.max(1)));
        let part = if w * to_h > h * to_w {
            let part = (h * to_w / to_h).max(1) as i32;
            Rect::new((self.width - part) / 2, 0, part, self.height)
        } else {
            let part = (w * to_h / to_w).max(1) as i32;
            Rect::new(0, (self.height - part) / 2, self.width, part)
        };
        self.part_scaled(part, width, height)
    }

    /// A part of the picture in another size.
    pub fn part(&self, part: Rect, width: i32, height: i32) -> Self {
        let part = part.intersect(Rect::new(0, 0, self.width, self.height));
        if part.is_empty() {
            return Self::default();
        }
        self.part_scaled(part, width, height)
    }

    /// The pixels without transparency, on black.
    pub fn opaque_pixels(&self) -> Vec<u32> {
        self.pixels.iter().map(|pixel| pixel & 0xff_ff_ff).collect()
    }

    fn part_scaled(&self, part: Rect, width: i32, height: i32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        if (part.width, part.height) == (width, height) && part.width == self.width {
            let start = (part.y * self.width) as usize;
            let pixels = self.pixels[start..start + (width * height) as usize].to_vec();
            return Self::new(width, height, pixels);
        }
        let columns = weights(part.x, part.width, width, self.width);
        let rows = weights(part.y, part.height, height, self.height);
        // First across, only for rows that are needed, then down.
        let mut lines: Vec<(i32, Vec<[u32; 4]>)> = Vec::new();
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for (first, shares) in &rows {
            lines.retain(|(y, _)| y >= first);
            for y in *first..first + shares.len() as i32 {
                if !lines.iter().any(|(there, _)| *there == y) {
                    lines.push((y, across(self.row(y), &columns)));
                }
            }
            let mut sums = vec![[0u32; 4]; width as usize];
            for (y, line) in &lines {
                let Some(&share) = shares.get((y - first) as usize) else { continue };
                for (sum, value) in sums.iter_mut().zip(line) {
                    (0..4).for_each(|at| sum[at] += value[at] * share);
                }
            }
            pixels.extend(sums.iter().map(|sum| {
                // 8 bits of colour, 6 more from the first step and 12 from the
                // second.
                let part = |at: usize| ((sum[at] + (1 << 17)) >> 18).min(255);
                part(3) << 24 | part(2) << 16 | part(1) << 8 | part(0)
            }));
        }
        Self::new(width, height, pixels)
    }
}

/// Shares add up to this.
const WHOLE: i64 = 4096;

/// For every new pixel: the first old one, and the shares of it and the next.
fn weights(start: i32, from: i32, to: i32, limit: i32) -> Vec<(i32, Vec<u32>)> {
    let (from, to) = (i64::from(from), i64::from(to));
    (0..to)
        .map(|index| {
            // In units of 1 / (2 * to) of an old pixel.
            let middle = (2 * index + 1) * from;
            let reach = from.max(to) * 2;
            let center = |old: i64| (2 * old + 1) * to;
            let first = (middle - reach).div_euclid(2 * to);
            let last = (middle + reach).div_euclid(2 * to);
            // Every old pixel counts less the further away it is.
            let clamp = |old: i64| (old + i64::from(start)).clamp(0, i64::from(limit) - 1) as i32;
            let base = clamp(first);
            let mut shares = vec![0i64; (clamp(last) - base) as usize + 1];
            for old in first..=last {
                shares[(clamp(old) - base) as usize] +=
                    (reach - (center(old) - middle).abs()).max(0);
            }
            let sum: i64 = shares.iter().sum::<i64>().max(1);
            let mut shares: Vec<i64> = shares.iter().map(|share| share * WHOLE / sum).collect();
            // Rounding must not make anything darker.
            let missing = WHOLE - shares.iter().sum::<i64>();
            let largest = (0..shares.len()).max_by_key(|&at| shares[at]).unwrap_or(0);
            shares[largest] += missing;
            (base, shares.into_iter().map(|share| share as u32).collect())
        })
        .collect()
}

fn across(row: &[u32], columns: &[(i32, Vec<u32>)]) -> Vec<[u32; 4]> {
    columns
        .iter()
        .map(|(first, shares)| {
            let mut sum = [0u32; 4];
            for (pixel, share) in row[*first as usize..].iter().zip(shares) {
                (0..4).for_each(|at| sum[at] += (pixel >> (8 * at) & 0xff) * share);
            }
            sum.map(|value| (value + 32) >> 6)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(width: u32, height: u32, data: &[u8]) -> Vec<u8> {
        let mut file = b"qoif".to_vec();
        file.extend(width.to_be_bytes());
        file.extend(height.to_be_bytes());
        file.extend([4, 0]);
        file.extend(data);
        file
    }

    #[test]
    fn all_kinds_of_chunks_are_read() {
        let data = [
            0xfe,
            10,
            20,
            30,            // a colour
            0b01_11_10_01, // a little more red, less blue
            0b10_100001,
            0x88, // one more of everything
            0xc1, // twice again
            0xff,
            200,
            100,
            0,
            0, // nothing to see
        ];
        let picture = Bitmap::decode(&file(3, 2, &data)).unwrap();
        let expected = [0xff0a141e, 0xff0b141d, 0xff0c151e, 0xff0c151e, 0xff0c151e, 0];
        assert_eq!(picture.pixels, expected);
        assert!(Bitmap::decode(&file(3, 3, &data)).is_none());
        assert!(Bitmap::decode(&file(0, 3, &data)).is_none());
        assert!(Bitmap::decode(b"qoif").is_none());
    }

    #[test]
    fn scaling_keeps_colours() {
        let picture = Bitmap::new(40, 30, vec![0xff6496c8; 1200]);
        for (width, height) in [(7, 5), (40, 30), (90, 61), (1, 1)] {
            let scaled = picture.scaled(width, height);
            assert_eq!(scaled.pixels, vec![0xff6496c8; (width * height) as usize]);
            assert_eq!(picture.covering(width, height), scaled);
        }
    }

    #[test]
    fn covering_cuts_the_sides() {
        // Red, green, green, blue.
        let pixels = [0xffff0000, 0xff00ff00, 0xff00ff00, 0xff0000ff].to_vec();
        let picture = Bitmap::new(4, 1, pixels).scaled(400, 100);
        let cut = picture.covering(200, 100);
        assert_eq!(cut.row(50)[100], 0xff00ff00);
        assert_eq!((cut.width, cut.height), (200, 100));
    }
}
