//! Reader for `.lxf` bitmap fonts.
//!
//! `cargo xtask fonts` renders the fonts ahead of time, so the kernel needs no
//! outline parser, no floating point and no allocator to show smooth text.
//!
//! Layout, all numbers little-endian:
//!
//! - header, 16 bytes: `LXF1`, glyph count `u32`, ascent `i16`, descent `i16`,
//!   line height `u16`, reserved `u16`
//! - one 20-byte record per glyph, sorted by character: character `u32`,
//!   coverage offset `u32`, width `u16`, height `u16`, left `i16`, top `i16`,
//!   advance in 1/64 pixel `u16`, reserved `u16`
//! - coverage, one byte per pixel

const HEADER: usize = 16;
const RECORD: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontError {
    TooShort,
    WrongFormat,
    BadGlyph,
}

#[derive(Clone, Copy, Debug)]
pub struct Font<'a> {
    records: &'a [u8],
    coverage: &'a [u8],
    pub ascent: i32,
    pub descent: i32,
    pub line_height: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct Glyph<'a> {
    pub coverage: &'a [u8],
    pub width: usize,
    /// Pixels from the pen position to the left edge.
    pub left: i32,
    /// Pixels from the baseline up to the top edge.
    pub top: i32,
    /// Distance to the next character in 1/64 pixel.
    pub advance: i32,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn i16_at(b: &[u8], at: usize) -> i32 {
    i32::from(u16_at(b, at) as i16)
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

impl<'a> Font<'a> {
    /// Checks every record, so drawing can never read outside the font.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, FontError> {
        let header = bytes.get(..HEADER).ok_or(FontError::TooShort)?;
        if header[..4] != *b"LXF1" {
            return Err(FontError::WrongFormat);
        }
        let table = (u32_at(header, 4) as usize).checked_mul(RECORD).ok_or(FontError::TooShort)?;
        let body = &bytes[HEADER..];
        if body.len() < table {
            return Err(FontError::TooShort);
        }
        let (records, coverage) = body.split_at(table);
        let mut previous = None;
        for record in records.as_chunks::<RECORD>().0 {
            let character = u32_at(record, 0);
            let size = usize::from(u16_at(record, 8)) * usize::from(u16_at(record, 10));
            let end = (u32_at(record, 4) as usize).checked_add(size);
            if previous >= Some(character) || end.is_none_or(|end| end > coverage.len()) {
                return Err(FontError::BadGlyph);
            }
            previous = Some(character);
        }
        Ok(Self {
            records,
            coverage,
            ascent: i16_at(header, 8),
            descent: i16_at(header, 10),
            line_height: i32::from(u16_at(header, 12)),
        })
    }

    /// The glyph for `c`, or the one for `?` if the font does not have it.
    pub fn glyph(&self, c: char) -> Option<Glyph<'a>> {
        self.find(c).or_else(|| self.find('?'))
    }

    fn find(&self, c: char) -> Option<Glyph<'a>> {
        let (mut low, mut high) = (0, self.records.len() / RECORD);
        while low < high {
            let middle = (low + high) / 2;
            let record = &self.records[middle * RECORD..][..RECORD];
            match u32_at(record, 0).cmp(&(c as u32)) {
                core::cmp::Ordering::Less => low = middle + 1,
                core::cmp::Ordering::Greater => high = middle,
                core::cmp::Ordering::Equal => {
                    let width = usize::from(u16_at(record, 8));
                    let size = width * usize::from(u16_at(record, 10));
                    return Some(Glyph {
                        coverage: &self.coverage[u32_at(record, 4) as usize..][..size],
                        width,
                        left: i16_at(record, 12),
                        top: i16_at(record, 14),
                        advance: i32::from(u16_at(record, 16)),
                    });
                }
            }
        }
        None
    }

    /// Width of `text` in pixels.
    pub fn measure(&self, text: &str) -> i32 {
        let width: i32 = text.chars().filter_map(|c| self.glyph(c)).map(|g| g.advance).sum();
        (width + 63) / 64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Surface};

    fn sample() -> Vec<u8> {
        let mut f = b"LXF1".to_vec();
        f.extend(2u32.to_le_bytes());
        for v in [8i16, -2, 12, 0] {
            f.extend(v.to_le_bytes());
        }
        for (c, offset, w, h) in [('?', 0u32, 1u16, 1u16), ('A', 1, 2, 2)] {
            f.extend((c as u32).to_le_bytes());
            f.extend(offset.to_le_bytes());
            for v in [w, h, 0, h, w * 64 + 64, 0] {
                f.extend(v.to_le_bytes());
            }
        }
        f.extend([255, 255, 0, 0, 255]);
        f
    }

    #[test]
    fn draws_and_measures() {
        let bytes = sample();
        let font = Font::parse(&bytes).unwrap();
        assert_eq!(font.measure("AA"), 6);
        assert_eq!(font.measure("é"), 2, "missing characters use ?");
        let mut pixels = [0; 6];
        let mut s = Surface::new(&mut pixels, 3, 2).unwrap();
        assert_eq!(s.text(&font, 0, 2, Color(9), "A"), 3);
        assert_eq!(pixels, [9, 0, 0, 0, 9, 0]);
    }

    #[test]
    fn damaged_fonts_are_refused() {
        let good = sample();
        for len in 0..good.len() {
            assert!(Font::parse(&good[..len]).is_err(), "length {len}");
        }
        let mut unsorted = good.clone();
        unsorted[HEADER] = 0xff;
        assert_eq!(Font::parse(&unsorted).unwrap_err(), FontError::BadGlyph);
    }
}
