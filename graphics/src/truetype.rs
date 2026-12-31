//! Reader for TrueType fonts, at any size.
//!
//! A font file is never trusted: every access is checked, and damaged glyphs
//! are simply missing. There is no hinting, which modern screens do not need.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::Rect;
use crate::path::{Mask, PIXEL, Path, Point};

/// Position and length of a table in the file.
type Table = (usize, usize);

/// A glyph at a certain size.
pub struct Picture {
    /// Relative to the pen on the baseline.
    pub mask: Mask,
    /// Distance to the next character in 1/64 pixel.
    pub advance: i32,
}

/// A font with all glyphs that have been used so far.
pub struct Typeface {
    data: Vec<u8>,
    /// Font units per em.
    units: i32,
    long_offsets: bool,
    glyphs: u16,
    wide_metrics: usize,
    ascent: i32,
    descent: i32,
    offsets: Table,
    outlines: Table,
    metrics: Table,
    /// The part of the character map we understand, and its format.
    characters: (usize, u16),
    /// Distances between pairs of letters. The first table that we understand.
    kerning: Option<Table>,
    pictures: BTreeMap<(u16, char, u8), Picture>,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?))
}
fn i16_at(data: &[u8], at: usize) -> Option<i32> {
    u16_at(data, at).map(|value| i32::from(value as i16))
}
fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(*data.get(at..)?.first_chunk()?) as usize)
}

/// Turns font units into path coordinates, and can also stretch and move.
#[derive(Clone, Copy)]
struct Transform {
    /// Matrix in 1/16,384.
    matrix: [i64; 4],
    shift: (i64, i64),
    /// Moves everything to the right, in path coordinates.
    right: i32,
    size: i32,
    units: i32,
}

impl Transform {
    fn apply(&self, x: i32, y: i32) -> Point {
        let [a, b, c, d] = self.matrix;
        let (x, y) = (i64::from(x), i64::from(y));
        let place = |along: i64, shift: i64| {
            let units = along + (shift << 14);
            let whole = i64::from(self.units) << 14;
            let pixels = units * i64::from(self.size) * i64::from(PIXEL);
            (pixels + whole / 2).div_euclid(whole) as i32
        };
        // Fonts count upwards, screens downwards.
        Point::new(
            place(a * x + c * y, self.shift.0) + self.right,
            -place(b * x + d * y, self.shift.1),
        )
    }
}

/// Glyphs can be made of others, but not without end.
const DEEPEST: usize = 6;
const LARGEST_SIZE: u16 = 400;
/// Glyphs to keep. Enough for a few sizes of Latin text.
const MOST_PICTURES: usize = 1024;

impl Typeface {
    /// Returns `None` if this is not a TrueType font that we can use.
    pub fn parse(data: Vec<u8>) -> Option<Self> {
        let count = usize::from(u16_at(&data, 4)?);
        if u32_at(&data, 0)? != 0x0001_0000 {
            return None;
        }
        let table = |name: &[u8; 4]| -> Option<Table> {
            (0..count).map(|index| 12 + index * 16).find_map(|at| {
                if data.get(at..at + 4)? != name {
                    return None;
                }
                let (start, length) = (u32_at(&data, at + 8)?, u32_at(&data, at + 12)?);
                data.get(start..start.checked_add(length)?)?;
                Some((start, length))
            })
        };
        let head = table(b"head")?.0;
        let hhea = table(b"hhea")?.0;
        let units = i32::from(u16_at(&data, head + 18)?);
        if !(16..=16_384).contains(&units) {
            return None;
        }
        let cmap = table(b"cmap")?.0;
        let maps = usize::from(u16_at(&data, cmap + 2)?);
        let characters = (0..maps)
            .filter_map(|index| {
                let at = cmap.checked_add(u32_at(&data, cmap + 4 + index * 8 + 4)?)?;
                let format = u16_at(&data, at)?;
                matches!(format, 4 | 12).then_some((at, format))
            })
            .max_by_key(|&(_, format)| format)?;
        Some(Self {
            units,
            long_offsets: u16_at(&data, head + 50)? != 0,
            glyphs: u16_at(&data, table(b"maxp")?.0 + 4)?,
            wide_metrics: usize::from(u16_at(&data, hhea + 34)?),
            ascent: i16_at(&data, hhea + 4)?,
            descent: i16_at(&data, hhea + 6)?,
            offsets: table(b"loca")?,
            outlines: table(b"glyf")?,
            metrics: table(b"hmtx")?,
            characters,
            kerning: table(b"kern").and_then(|(start, _)| {
                let is_simple = u16_at(&data, start)? == 0 && u16_at(&data, start + 8)? == 1;
                let count = usize::from(u16_at(&data, start + 10)?);
                is_simple.then_some((start + 18, count))
            }),
            pictures: BTreeMap::new(),
            data,
        })
    }

    /// Pixels above and below the baseline that text of this size needs.
    pub fn height(&self, size: u16) -> (i32, i32) {
        let scale = |units: i32| (units * i32::from(size) + self.units / 2).div_euclid(self.units);
        (scale(self.ascent), -scale(self.descent))
    }

    fn find_glyph(&self, c: char) -> Option<u16> {
        let (at, format) = self.characters;
        let data = &self.data;
        let code = c as usize;
        if format == 12 {
            let groups = u32_at(data, at + 12)?;
            let (mut low, mut high) = (0, groups);
            while low < high {
                let middle = (low + high) / 2;
                let group = at + 16 + middle * 12;
                if code > u32_at(data, group + 4)? {
                    low = middle + 1;
                } else if code < u32_at(data, group)? {
                    high = middle;
                } else {
                    return u16::try_from(u32_at(data, group + 8)? + code - u32_at(data, group)?)
                        .ok();
                }
            }
            return None;
        }
        let code = u16::try_from(code).ok()?;
        let double = usize::from(u16_at(data, at + 6)?);
        let ends = at + 14;
        for segment in (0..double).step_by(2) {
            if code > u16_at(data, ends + segment)? {
                continue;
            }
            let start = u16_at(data, ends + double + 2 + segment)?;
            if code < start {
                return None;
            }
            let delta = u16_at(data, ends + 2 * double + 2 + segment)?;
            let place = ends + 3 * double + 2 + segment;
            let glyph = match u16_at(data, place)? {
                0 => code.wrapping_add(delta),
                offset => {
                    let at = place + usize::from(offset) + usize::from(code - start) * 2;
                    match u16_at(data, at)? {
                        0 => 0,
                        glyph => glyph.wrapping_add(delta),
                    }
                }
            };
            return (glyph != 0).then_some(glyph);
        }
        None
    }

    /// The description of an outline. Empty for glyphs such as a space.
    fn outline(&self, glyph: u16) -> Option<&[u8]> {
        if glyph >= self.glyphs {
            return None;
        }
        let entry = |index: usize| {
            if self.long_offsets {
                u32_at(&self.data, self.offsets.0 + index * 4)
            } else {
                u16_at(&self.data, self.offsets.0 + index * 2).map(|half| usize::from(half) * 2)
            }
        };
        let (start, end) = (entry(glyph.into())?, entry(usize::from(glyph) + 1)?);
        self.data[self.outlines.0..][..self.outlines.1].get(start..end)
    }

    fn trace(&self, glyph: u16, transform: Transform, depth: usize, path: &mut Path) -> Option<()> {
        let data = self.outline(glyph)?;
        if data.is_empty() {
            return Some(());
        }
        let contours = i16_at(data, 0)?;
        if contours < 0 {
            return self.trace_parts(data, transform, depth, path);
        }
        let contours = contours as usize;
        let ends: Vec<usize> = (0..contours)
            .map(|index| u16_at(data, 10 + index * 2).map(usize::from))
            .collect::<Option<_>>()?;
        let count = ends.last().map_or(0, |last| last + 1);
        let mut at = 10 + contours * 2;
        at += 2 + usize::from(u16_at(data, at)?);

        const ON_CURVE: u8 = 1;
        const REPEAT: u8 = 1 << 3;
        let mut flags = Vec::with_capacity(count);
        while flags.len() < count {
            let flag = *data.get(at)?;
            at += 1;
            flags.push(flag);
            if flag & REPEAT != 0 {
                let times = usize::from(*data.get(at)?);
                at += 1;
                flags.extend((0..times.min(count - flags.len())).map(|_| flag));
            }
        }
        let mut read_axis = |short: u8, same: u8| -> Option<Vec<i32>> {
            let mut value = 0;
            flags
                .iter()
                .map(|flag| {
                    if flag & short != 0 {
                        let step = i32::from(*data.get(at)?);
                        at += 1;
                        value += if flag & same != 0 { step } else { -step };
                    } else if flag & same == 0 {
                        value += i16_at(data, at)?;
                        at += 2;
                    }
                    Some(value)
                })
                .collect()
        };
        let xs = read_axis(1 << 1, 1 << 4)?;
        let ys = read_axis(1 << 2, 1 << 5)?;

        let mut first = 0;
        for end in ends {
            if end < first {
                return None;
            }
            let points: Vec<(Point, bool)> = (first..=end)
                .map(|i| (transform.apply(xs[i], ys[i]), flags[i] & ON_CURVE != 0))
                .collect();
            trace_contour(&points, path);
            first = end + 1;
        }
        Some(())
    }

    /// A glyph that is put together from others, such as "é".
    fn trace_parts(
        &self,
        data: &[u8],
        transform: Transform,
        depth: usize,
        path: &mut Path,
    ) -> Option<()> {
        const WORDS: u16 = 1;
        const OFFSETS: u16 = 1 << 1;
        const SCALE: u16 = 1 << 3;
        const MORE: u16 = 1 << 5;
        const TWO_SCALES: u16 = 1 << 6;
        const MATRIX: u16 = 1 << 7;
        if depth >= DEEPEST {
            return None;
        }
        let mut at = 10;
        loop {
            let (flags, glyph) = (u16_at(data, at)?, u16_at(data, at + 2)?);
            at += 4;
            let (x, y) = if flags & WORDS != 0 {
                at += 4;
                (i16_at(data, at - 4)?, i16_at(data, at - 2)?)
            } else {
                at += 2;
                (i32::from(*data.get(at - 2)? as i8), i32::from(*data.get(at - 1)? as i8))
            };
            let mut part = [1 << 14, 0, 0, 1 << 14];
            let mut next = || {
                at += 2;
                i16_at(data, at - 2).map(i64::from)
            };
            if flags & SCALE != 0 {
                part[0] = next()?;
                part[3] = part[0];
            } else if flags & TWO_SCALES != 0 {
                (part[0], part[3]) = (next()?, next()?);
            } else if flags & MATRIX != 0 {
                part = [next()?, next()?, next()?, next()?];
            }
            // Positions can also refer to points, which fonts rarely use.
            let (x, y) = if flags & OFFSETS != 0 { (x, y) } else { (0, 0) };
            let [a, b, c, d] = transform.matrix;
            let multiply = |p: i64, q: i64, r: i64, s: i64| (p * q + r * s) >> 14;
            let combined = Transform {
                matrix: [
                    multiply(a, part[0], c, part[1]),
                    multiply(b, part[0], d, part[1]),
                    multiply(a, part[2], c, part[3]),
                    multiply(b, part[2], d, part[3]),
                ],
                shift: (
                    transform.shift.0 + ((a * i64::from(x) + c * i64::from(y)) >> 14),
                    transform.shift.1 + ((b * i64::from(x) + d * i64::from(y)) >> 14),
                ),
                ..transform
            };
            self.trace(glyph, combined, depth + 1, path)?;
            if flags & MORE == 0 {
                return Some(());
            }
        }
    }

    fn advance(&self, glyph: u16, size: u16) -> i32 {
        let index = usize::from(glyph).min(self.wide_metrics.saturating_sub(1));
        let units = u16_at(&self.data[self.metrics.0..][..self.metrics.1], index * 4);
        (i32::from(units.unwrap_or(0)) * i32::from(size) * 64 + self.units / 2) / self.units
    }

    /// Whether the font can show this character.
    pub fn has(&self, c: char) -> bool {
        self.find_glyph(c).is_some()
    }

    /// How much closer two characters come, in 1/64 pixel. Usually negative.
    pub fn kerning(&self, before: Option<char>, c: char, size: u16) -> i32 {
        let find = || {
            let (start, count) = self.kerning?;
            let left = self.find_glyph(before?)?;
            let wanted = usize::from(left) << 16 | usize::from(self.find_glyph(c)?);
            let (mut low, mut high) = (0, count);
            while low < high {
                let middle = (low + high) / 2;
                let at = start + middle * 6;
                match u32_at(&self.data, at)?.cmp(&wanted) {
                    core::cmp::Ordering::Less => low = middle + 1,
                    core::cmp::Ordering::Greater => high = middle,
                    core::cmp::Ordering::Equal => return i16_at(&self.data, at + 4),
                }
            }
            None
        };
        find().unwrap_or(0) * i32::from(size.min(LARGEST_SIZE)) * 64 / self.units
    }

    /// Returns a glyph, or the one for unknown characters.
    pub fn picture(&mut self, c: char, size: u16) -> &Picture {
        self.picture_at(c, size, 0)
    }

    /// The same, moved to the right by some quarters of a pixel.
    pub fn picture_at(&mut self, c: char, size: u16, quarters: u8) -> &Picture {
        let size = size.min(LARGEST_SIZE);
        let key = (size, c, quarters);
        let missing = !self.pictures.contains_key(&key);
        if missing {
            if self.pictures.len() >= MOST_PICTURES {
                self.pictures.clear();
            }
            // A tab is as wide as four spaces.
            let is_tab = c == '\t';
            let glyph = self.find_glyph(if is_tab { ' ' } else { c }).unwrap_or(0);
            let transform = Transform {
                matrix: [1 << 14, 0, 0, 1 << 14],
                shift: (0, 0),
                right: i32::from(quarters) * PIXEL / 4,
                size: size.into(),
                units: self.units,
            };
            let mut path = Path::new();
            let whole = self.trace(glyph, transform, 0, &mut path).is_some();
            let mask = if whole { path.fill() } else { Mask::default() };
            let advance = self.advance(glyph, size) * if is_tab { 4 } else { 1 };
            self.pictures.insert(key, Picture { mask, advance });
        }
        &self.pictures[&key]
    }

    /// Width of a text in pixels.
    pub fn measure(&mut self, text: &str, size: u16) -> i32 {
        let mut before = None;
        let mut width = 0;
        for c in text.chars() {
            width += self.kerning(before, c, size) + self.picture(c, size).advance;
            before = Some(c);
        }
        (width + 63) / 64
    }

    /// The longest start of a text that fits, in bytes.
    pub fn fit(&mut self, text: &str, size: u16, width: i32) -> usize {
        let mut used = 0;
        let mut before = None;
        for (at, c) in text.char_indices() {
            used += self.kerning(before, c, size);
            before = Some(c);
            used += self.picture(c, size).advance;
            if used > width * 64 {
                return at;
            }
        }
        text.len()
    }

    /// The area that a text can touch, for a pen that starts at `x` on `baseline`.
    pub fn bounds(&mut self, text: &str, size: u16, x: i32, baseline: i32) -> Rect {
        let (above, below) = self.height(size);
        // Some letters reach a little beyond their own width.
        let extra = i32::from(size) / 4 + 1;
        let width = self.measure(text, size) + 2 * extra;
        Rect::new(x - extra, baseline - above, width, above + below)
    }
}

/// Points between two curves are often left out. They lie in the middle.
fn trace_contour(points: &[(Point, bool)], path: &mut Path) {
    let middle = |a: Point, b: Point| Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
    let Some(&(first, first_on)) = points.first() else { return };
    let &(last, last_on) = points.last().unwrap_or(&points[0]);
    let start = match (first_on, last_on) {
        (true, _) => first,
        (false, true) => last,
        (false, false) => middle(first, last),
    };
    path.move_to(start);
    let mut pull = None;
    for &(point, on) in points.iter().chain([&(start, true)]) {
        match (pull, on) {
            (None, true) => path.line_to(point),
            (None, false) => pull = Some(point),
            (Some(control), true) => {
                path.curve_to(control, point);
                pull = None;
            }
            (Some(control), false) => {
                path.curve_to(control, middle(control, point));
                pull = Some(point);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font(name: &str) -> Vec<u8> {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/fonts/source/");
        std::fs::read(format!("{folder}{name}")).unwrap()
    }

    #[test]
    fn letters_look_right() {
        let mut face = Typeface::parse(font("Geist-Regular.ttf")).unwrap();
        let picture = face.picture('I', 100);
        let mask = &picture.mask;
        // One solid stroke as high as the letter.
        assert!(mask.area.height > 65 && mask.area.width < 15, "{:?}", mask.area);
        let middle = (mask.area.height / 2 * mask.area.width + mask.area.width / 2) as usize;
        assert_eq!(mask.coverage[middle], 255);
        let o = face.picture('o', 100);
        let middle = (o.mask.area.height / 2 * o.mask.area.width + o.mask.area.width / 2) as usize;
        assert_eq!(o.mask.coverage[middle], 0, "the letter o has a hole");
        assert!(face.picture(' ', 100).mask.coverage.is_empty());
        assert!(face.picture(' ', 100).advance > 0);
        // Made of two parts, so higher than the letter alone.
        let plain = face.picture('e', 40).mask.area.height;
        assert!(face.picture('é', 40).mask.area.height > plain + 5);
        assert!(!face.has('字') && face.has('€'));
    }

    #[test]
    fn text_is_measured() {
        let mut face = Typeface::parse(font("GeistMono-Regular.ttf")).unwrap();
        assert_eq!(face.measure("0123456789", 15), 90);
        assert_eq!(face.fit("0123456789", 15, 50), 5);
        assert_eq!(face.fit("é1", 15, 50), 3);
        let (above, below) = face.height(15);
        assert!(above > 10 && (2..8).contains(&below));
    }

    #[test]
    fn pairs_come_closer() {
        let mut face = Typeface::parse(font("Inter-Regular.ttf")).unwrap();
        assert!(face.kerning(Some('A'), 'V', 100) < -200);
        assert_eq!(face.kerning(None, 'V', 100), 0);
        assert_eq!(face.kerning(Some('字'), 'V', 100), 0);
        assert!(face.measure("AV", 100) < face.measure("A", 100) + face.measure("V", 100));
        // A quarter of a pixel further, the same letter covers other pixels.
        let first = face.picture_at('l', 14, 0).mask.coverage.clone();
        assert_ne!(first, face.picture_at('l', 14, 2).mask.coverage);
    }

    #[test]
    fn damaged_fonts_never_crash() {
        let good = font("Geist-Medium.ttf");
        assert!(Typeface::parse(good[..200].to_vec()).is_none());
        let mut random = 1u64;
        for _ in 0..150 {
            let mut data = good.clone();
            for _ in 0..200 {
                random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let value = (random >> 24) as usize;
                // Half of the damage goes to the tables at the start.
                let limit = if value & 1 == 0 { 400 } else { data.len() };
                let at = (value >> 9) % limit;
                data[at] = (value >> 1) as u8;
            }
            let Some(mut face) = Typeface::parse(data) else { continue };
            face.kerning(Some('A'), 'V', 14);
            for c in ('A'..='z').chain("é€ß".chars()) {
                face.picture(c, 14);
            }
        }
    }
}
