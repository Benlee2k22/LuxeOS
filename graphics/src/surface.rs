use alloc::vec::Vec;

use crate::{Bitmap, Color, Font, Image, Mask, Typeface};

/// A rectangle in whole pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self { x, y, width, height }
    }

    pub fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    pub fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    pub fn contains_rect(self, other: Self) -> bool {
        self.intersect(other) == other
    }

    /// The smallest rectangle around both. Empty ones do not count.
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let (right, bottom) = (self.right().max(other.right()), self.bottom().max(other.bottom()));
        Self::new(x, y, right - x, bottom - y)
    }

    pub fn moved(self, x: i32, y: i32) -> Self {
        Self::new(self.x + x, self.y + y, self.width, self.height)
    }

    /// Smaller by `by` on every side, or larger for negative numbers.
    pub fn inset(self, by: i32) -> Self {
        Self::new(self.x + by, self.y + by, self.width - 2 * by, self.height - 2 * by)
    }

    /// The part that both have in common. All empty results are the same, so that
    /// nobody works with a place far outside.
    pub fn intersect(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let width = self.right().min(other.right()).saturating_sub(x);
        let height = self.bottom().min(other.bottom()).saturating_sub(y);
        if width <= 0 || height <= 0 { Self::default() } else { Self::new(x, y, width, height) }
    }
}

/// A drawable block of `0x00RRGGBB` pixels. Drawing only reaches the clip area,
/// which is the whole surface at first.
pub struct Surface<'a> {
    pixels: &'a mut [u32],
    width: i32,
    height: i32,
    clip: Rect,
}

impl<'a> Surface<'a> {
    /// Returns `None` if `pixels` is too small for the given size.
    pub fn new(pixels: &'a mut [u32], width: u32, height: u32) -> Option<Self> {
        let needed = (width as usize).checked_mul(height as usize)?;
        if pixels.len() < needed {
            return None;
        }
        let (width, height) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
        Some(Self { pixels, width, height, clip: Rect::new(0, 0, width, height) })
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    pub fn clip(&self) -> Rect {
        self.clip
    }

    /// Limits drawing to a part of the surface.
    pub fn set_clip(&mut self, clip: Rect) {
        self.clip = clip.intersect(self.bounds());
    }

    /// The same as `row`, to write to. Clipped to the clip area.
    pub fn row_mut(&mut self, y: i32, x: i32, width: i32) -> &mut [u32] {
        let r = Rect::new(x, y, width, 1).intersect(self.clip);
        if r.is_empty() {
            return &mut [];
        }
        let start = r.y as usize * self.width as usize + r.x as usize;
        &mut self.pixels[start..start + r.width as usize]
    }

    /// The pixels of row `y` from `x` to `x + width`, clipped to the surface.
    pub fn row(&self, y: i32, x: i32, width: i32) -> &[u32] {
        let r = Rect::new(x, y, width, 1).intersect(self.bounds());
        if r.width == 0 || r.height == 0 {
            return &[];
        }
        let start = r.y as usize * self.width as usize + r.x as usize;
        &self.pixels[start..start + r.width as usize]
    }

    pub fn fill(&mut self, rect: Rect, color: Color) {
        let r = rect.intersect(self.clip);
        for y in r.y..r.y + r.height {
            let start = y as usize * self.width as usize + r.x as usize;
            self.pixels[start..start + r.width as usize].fill(color.0);
        }
    }

    fn blend(&mut self, x: i32, y: i32, color: Color, coverage: u8) {
        if coverage == 0 || !self.clip.contains(x, y) {
            return;
        }
        let pixel = &mut self.pixels[y as usize * self.width as usize + x as usize];
        *pixel = color.over(Color(*pixel), coverage).0;
    }

    /// Mixes a colour over an area. `strength` runs from 0 to 255.
    pub fn tint(&mut self, rect: Rect, color: Color, strength: u8) {
        let r = rect.intersect(self.clip);
        for y in r.y..r.bottom() {
            for pixel in self.row_mut(y, r.x, r.width) {
                *pixel = color.over(Color(*pixel), strength).0;
            }
        }
    }

    /// Draws a shape, moved by `x, y`.
    pub fn mask(&mut self, mask: &Mask, x: i32, y: i32, color: Color) {
        let place = mask.area.moved(x, y);
        let r = place.intersect(self.clip);
        for row in r.y..r.bottom() {
            let from = ((row - place.y) * place.width + (r.x - place.x)) as usize;
            let coverage = &mask.coverage[from..from + r.width as usize];
            for (pixel, &coverage) in self.row_mut(row, r.x, r.width).iter_mut().zip(coverage) {
                match coverage {
                    0 => {}
                    255 => *pixel = color.0,
                    coverage => *pixel = color.over(Color(*pixel), coverage).0,
                }
            }
        }
    }

    /// Draws a pixel that lies near a round corner. Its distance from the two
    /// edges decides how much of it shows.
    pub fn corner_pixel(
        &mut self,
        x: i32,
        y: i32,
        color: Color,
        radius: i32,
        from_side: i32,
        from_end: i32,
    ) {
        self.blend(x, y, color, corner_coverage(radius, from_side, from_end));
    }

    /// Fills a rectangle with round corners.
    pub fn rounded(&mut self, rect: Rect, radius: i32, color: Color) {
        if rect.intersect(self.clip).is_empty() {
            return;
        }
        let radius = radius.min(rect.width / 2).min(rect.height / 2).max(0);
        self.fill(Rect::new(rect.x, rect.y + radius, rect.width, rect.height - 2 * radius), color);
        for step in 0..radius {
            for y in [rect.y + step, rect.bottom() - 1 - step] {
                if y < self.clip.y || y >= self.clip.bottom() {
                    continue;
                }
                let inner = Rect::new(rect.x + radius, y, rect.width - 2 * radius, 1);
                self.fill(inner, color);
                for column in 0..radius {
                    let coverage = corner_coverage(radius, column, step);
                    self.blend(rect.x + column, y, color, coverage);
                    self.blend(rect.right() - 1 - column, y, color, coverage);
                }
            }
        }
    }

    /// Mixes a colour over a rectangle with round corners.
    pub fn glow(&mut self, rect: Rect, radius: i32, color: Color, strength: u8) {
        let radius = radius.min(rect.width / 2).min(rect.height / 2).max(0);
        let r = rect.intersect(self.clip);
        for y in r.y..r.bottom() {
            let from_end = (y - rect.y).min(rect.bottom() - 1 - y);
            if from_end >= radius {
                self.tint(Rect::new(r.x, y, r.width, 1), color, strength);
                continue;
            }
            for x in r.x..r.right() {
                let from_side = (x - rect.x).min(rect.right() - 1 - x);
                let coverage = u32::from(corner_coverage(radius, from_side, from_end));
                self.blend(x, y, color, (coverage * u32::from(strength) / 255) as u8);
            }
        }
    }

    /// Draws the edge of a rectangle with round corners, one pixel or more wide.
    pub fn outline(&mut self, rect: Rect, radius: i32, width: i32, color: Color) {
        self.ring(rect, radius, width, color, 255);
    }

    /// Like `outline`, with a colour that lets some of the ground through.
    pub fn ring(&mut self, rect: Rect, radius: i32, width: i32, color: Color, strength: u8) {
        let radius = radius.min(rect.width / 2).min(rect.height / 2).max(0);
        let corner = radius.max(width);
        for along in 0..width {
            let line = Rect::new(rect.x + corner, rect.y + along, rect.width - 2 * corner, 1);
            self.tint(line, color, strength);
            self.tint(line.moved(0, rect.height - 1 - 2 * along), color, strength);
            let line = Rect::new(rect.x + along, rect.y + corner, 1, rect.height - 2 * corner);
            self.tint(line, color, strength);
            self.tint(line.moved(rect.width - 1 - 2 * along, 0), color, strength);
        }
        for row in 0..corner {
            for column in 0..corner {
                let outer = corner_coverage(radius, column, row);
                let inner = if column < width || row < width {
                    0
                } else {
                    corner_coverage((radius - width).max(0), column - width, row - width)
                };
                let coverage = outer.saturating_sub(inner);
                let coverage = (u32::from(coverage) * u32::from(strength) / 255) as u8;
                for x in [rect.x + column, rect.right() - 1 - column] {
                    for y in [rect.y + row, rect.bottom() - 1 - row] {
                        self.blend(x, y, color, coverage);
                    }
                }
            }
        }
    }

    /// Writes a line of text with a font at any size. Returns the x position
    /// after the last character.
    pub fn write(
        &mut self,
        font: (&mut Typeface, u16),
        (x, baseline): (i32, i32),
        color: Color,
        text: &str,
    ) -> i32 {
        let (face, size) = font;
        let mut pen = x * 64;
        let mut before = None;
        for c in text.chars() {
            pen += face.kerning(before, c, size);
            before = Some(c);
            // Letters can start on every quarter of a pixel.
            let quarters = (pen + 8).div_euclid(16);
            let picture = face.picture_at(c, size, quarters.rem_euclid(4) as u8);
            self.mask(&picture.mask, quarters.div_euclid(4), baseline, color);
            pen += picture.advance;
        }
        (pen + 32).div_euclid(64)
    }

    /// Draws a picture with transparency. `opacity` runs from 0 to 255.
    pub fn bitmap(&mut self, bitmap: &Bitmap, x: i32, y: i32, opacity: u8) {
        let r = Rect::new(x, y, bitmap.width, bitmap.height).intersect(self.clip);
        for row in r.y..r.bottom() {
            let source = &bitmap.row(row - y)[(r.x - x) as usize..];
            if bitmap.is_opaque && opacity == 255 {
                let target = self.row_mut(row, r.x, r.width);
                let source = &source[..target.len()];
                target.copy_from_slice(source);
                target.iter_mut().for_each(|pixel| *pixel &= 0xff_ff_ff);
                continue;
            }
            for (pixel, &top) in self.row_mut(row, r.x, r.width).iter_mut().zip(source) {
                *pixel = match (top >> 24, opacity) {
                    (0, _) => continue,
                    (255, 255) => top & 0xff_ff_ff,
                    _ => add_layer(*pixel, top, opacity),
                };
            }
        }
    }

    /// Mixes another picture of the same area over this one, made smaller around
    /// its middle and moved down. `size` is in thousandths. This is how windows
    /// and menus appear and disappear.
    pub fn mix(&mut self, picture: &[u32], area: Rect, size: i32, down: i32, opacity: u8) {
        if picture.len() < (area.width.max(0) as usize) * (area.height.max(0) as usize) {
            return;
        }
        let r = area.intersect(self.clip);
        let size = i64::from(size.max(1));
        // Places in the picture, in 1/256 of a pixel.
        let place = |at: i32, length: i32| {
            let from_middle = i64::from(2 * at - length + 1) * 128;
            let place = from_middle * 1000 / size + i64::from(length - 1) * 128;
            (place.div_euclid(256) as i32, (place.rem_euclid(256)) as u8)
        };
        // Places repeat in every row, and dividing is slow.
        let columns: Vec<_> = (r.x..r.right()).map(|x| place(x - area.x, area.width)).collect();
        let width = area.width as usize;
        for y in r.y..r.bottom() {
            let (row, down_part) = place(y - area.y - down, area.height);
            if row < 0 || row >= area.height {
                continue;
            }
            let next = (row + 1).min(area.height - 1) as usize;
            let (upper, lower) = (&picture[row as usize * width..], &picture[next * width..]);
            let (upper, lower) = (&upper[..width], &lower[..width]);
            for (pixel, &(column, along)) in self.row_mut(y, r.x, r.width).iter_mut().zip(&columns)
            {
                if column < 0 || column >= area.width {
                    continue;
                }
                let column = column as usize;
                let after = (column + 1).min(width - 1);
                let top = Color(upper[after]).over(Color(upper[column]), along);
                let bottom = Color(lower[after]).over(Color(lower[column]), along);
                *pixel = bottom.over(top, down_part).over(Color(*pixel), opacity).0;
            }
        }
    }

    /// Draws a picture with its top left corner at `x, y`.
    pub fn image(&mut self, image: &Image, x: i32, y: i32) {
        let r = Rect::new(x, y, image.width, image.height).intersect(self.clip);
        for row in r.y..r.y + r.height {
            let from = ((row - y) * image.width + (r.x - x)) as usize;
            let to = row as usize * self.width as usize + r.x as usize;
            let width = r.width as usize;
            let target = &mut self.pixels[to..to + width];
            for (pixel, light) in target.iter_mut().zip(&image.pixels[from..from + width]) {
                *pixel = Color(*pixel).lit_by(*light).0;
            }
        }
    }

    /// Draws one line of text with its baseline at `y`. Returns the x position
    /// after the last character.
    pub fn text(&mut self, font: &Font, x: i32, y: i32, color: Color, text: &str) -> i32 {
        let mut pen = x * 64;
        for c in text.chars() {
            let Some(glyph) = font.glyph(c) else { continue };
            let left = (pen + 32).div_euclid(64) + glyph.left;
            let top = y - glyph.top;
            if glyph.width > 0 {
                for (row, line) in glyph.coverage.chunks_exact(glyph.width).enumerate() {
                    for (column, &coverage) in line.iter().enumerate() {
                        self.blend(left + column as i32, top + row as i32, color, coverage);
                    }
                }
            }
            pen += glyph.advance;
        }
        (pen + 32).div_euclid(64)
    }

    /// Like [`Self::text`], but shortens text wider than `max_width` with "…".
    pub fn text_within(
        &mut self,
        font: &Font,
        (x, y): (i32, i32),
        max_width: i32,
        color: Color,
        text: &str,
    ) -> i32 {
        if font.measure(text) <= max_width {
            return self.text(font, x, y, color, text);
        }
        let room = max_width - font.measure("…");
        let mut end = 0;
        for (at, c) in text.char_indices() {
            let next = at + c.len_utf8();
            if font.measure(&text[..next]) > room {
                break;
            }
            end = next;
        }
        let x = self.text(font, x, y, color, text[..end].trim_end());
        self.text(font, x, y, color, "…")
    }
}

/// Adds a pixel with transparency, whose colours are multiplied already.
fn add_layer(below: u32, top: u32, opacity: u8) -> u32 {
    let strength = u32::from(opacity);
    let hidden = 255 - ((top >> 24) * strength + 127) / 255;
    let part = |shift: u32| {
        let light = (top >> shift & 0xff) * strength + (below >> shift & 0xff) * hidden;
        ((light + 127) / 255).min(255) << shift
    };
    part(16) | part(8) | part(0)
}

/// How much of a pixel lies inside a round corner. Columns and rows count from
/// the outside.
pub(crate) fn corner_coverage(radius: i32, column: i32, row: i32) -> u8 {
    const STEPS: i32 = 8;
    if column >= radius || row >= radius {
        return 255;
    }
    // Most pixels lie completely inside or outside.
    let square = |x: i32, y: i32| x * x + y * y;
    if square(radius - column, radius - row) <= radius * radius {
        return 255;
    }
    if square(radius - column - 1, radius - row - 1) >= radius * radius {
        return 0;
    }
    // Look at 64 places in the pixel, measured in 1/16 of a pixel.
    let limit = (radius * 2 * STEPS) * (radius * 2 * STEPS);
    let distance = |along: i32, step: i32| (radius - along) * 2 * STEPS - (2 * step + 1);
    let mut inside = 0;
    for step_y in 0..STEPS {
        let y = distance(row, step_y);
        inside += (0..STEPS)
            .filter(|&step_x| {
                let x = distance(column, step_x);
                x * x + y * y <= limit
            })
            .count();
    }
    (inside * 255 / (STEPS * STEPS) as usize) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_are_clipped() {
        let mut pixels = [0; 16];
        let mut s = Surface::new(&mut pixels, 4, 4).unwrap();
        s.fill(Rect::new(-2, -2, 4, 4), Color(1));
        s.fill(Rect::new(3, 3, 100, i32::MAX), Color(2));
        s.fill(Rect::new(50, 50, 4, 4), Color(3));
        assert_eq!(pixels, [1, 1, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
    }

    #[test]
    fn round_corners() {
        let mut pixels = [0; 400];
        let mut s = Surface::new(&mut pixels, 20, 20).unwrap();
        s.rounded(Rect::new(0, 0, 20, 20), 6, Color(255));
        let row: Vec<u32> = s.row(0, 0, 20).to_vec();
        assert_eq!((row[0], row[10], row[19]), (0, 255, 0));
        assert!(row[4] > 0 && row[4] < 255);
        assert!(row.iter().eq(row.iter().rev()));
        assert_eq!(s.row(10, 0, 20), [255; 20]);

        let mut pixels = [0; 400];
        let mut s = Surface::new(&mut pixels, 20, 20).unwrap();
        s.outline(Rect::new(1, 1, 18, 18), 5, 1, Color(255));
        assert_eq!(s.row(1, 8, 4), [255; 4]);
        assert_eq!(s.row(10, 0, 4), [0, 255, 0, 0]);
        assert_eq!(s.row(1, 1, 1), [0]);
    }

    #[test]
    fn the_clip_area_limits_everything() {
        let mut pixels = [0; 100];
        let mut s = Surface::new(&mut pixels, 10, 10).unwrap();
        s.set_clip(Rect::new(2, 2, 3, 3));
        let all = Rect::new(-5, -5, 30, 30);
        s.fill(all, Color(1));
        s.tint(all, Color(0xff), 128);
        s.rounded(Rect::new(0, 0, 10, 10), 4, Color(7));
        s.outline(Rect::new(0, 0, 10, 10), 4, 2, Color(7));
        assert_eq!(pixels.iter().filter(|&&p| p != 0).count(), 9);
    }

    #[test]
    fn shapes_outside_change_nothing() {
        let mut pixels = [0; 100];
        let mut s = Surface::new(&mut pixels, 10, 10).unwrap();
        let mask = Mask { area: Rect::new(0, 0, 9, 9), coverage: vec![255; 81] };
        for (x, y) in [(50, 0), (50, 9), (0, 50), (-50, 5), (5, -50), (50, 50)] {
            s.mask(&mask, x, y, Color(1));
            s.fill(Rect::new(x, y, 9, 9), Color(1));
            s.tint(Rect::new(x, y, 9, 9), Color(1), 255);
            s.rounded(Rect::new(x, y, 9, 9), 3, Color(1));
            s.outline(Rect::new(x, y, 9, 9), 3, 1, Color(1));
            crate::Shadow::new(3, 255).draw(&mut s, Rect::new(x, y, 9, 9), Rect::default());
        }
        assert_eq!(pixels, [0; 100]);
    }

    #[test]
    fn rectangles_combine() {
        let (a, b) = (Rect::new(0, 0, 4, 4), Rect::new(10, 2, 2, 9));
        assert_eq!(a.union(b), Rect::new(0, 0, 12, 11));
        assert_eq!(a.union(Rect::default()), a);
        assert!(a.union(b).contains_rect(b) && !a.contains_rect(b));
        assert_eq!(a.inset(-1), Rect::new(-1, -1, 6, 6));
    }

    #[test]
    fn layers_are_mixed() {
        assert_eq!(add_layer(0x204060, 0x80402010, 255), 0x504040);
        assert_eq!(add_layer(0x204060, 0xffffffff, 0), 0x204060);
        let mut pixels = [0; 100];
        let mut s = Surface::new(&mut pixels, 10, 10).unwrap();
        let area = Rect::new(1, 1, 8, 8);
        s.mix(&[0xffffff; 64], area, 1000, 0, 255);
        assert_eq!(
            (s.row(1, 1, 1)[0], s.row(8, 8, 1)[0], s.row(0, 0, 1)[0]),
            (0xffffff, 0xffffff, 0)
        );
        s.mix(&[0; 64], area, 500, 0, 255);
        assert_eq!((s.row(1, 1, 1)[0], s.row(5, 5, 1)[0]), (0xffffff, 0));
        s.mix(&[0; 63], area, 500, 0, 255);
    }

    #[test]
    fn small_buffers_are_refused() {
        assert!(Surface::new(&mut [0; 15], 4, 4).is_none());
    }

    #[test]
    fn rows_outside_are_empty() {
        let mut pixels = [7; 4];
        let s = Surface::new(&mut pixels, 2, 2).unwrap();
        assert!(s.row(2, 0, 2).is_empty());
        assert_eq!(s.row(1, 1, 9), &[7]);
    }
}
