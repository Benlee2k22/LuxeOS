use crate::{Color, Font, Image};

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

    pub fn intersect(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.x.saturating_add(self.width).min(other.x.saturating_add(other.width));
        let bottom = self.y.saturating_add(self.height).min(other.y.saturating_add(other.height));
        Self::new(x, y, right.saturating_sub(x).max(0), bottom.saturating_sub(y).max(0))
    }
}

/// A drawable block of `0x00RRGGBB` pixels. Drawing is clipped to its edges.
pub struct Surface<'a> {
    pixels: &'a mut [u32],
    width: i32,
    height: i32,
}

impl<'a> Surface<'a> {
    /// Returns `None` if `pixels` is too small for the given size.
    pub fn new(pixels: &'a mut [u32], width: u32, height: u32) -> Option<Self> {
        let needed = (width as usize).checked_mul(height as usize)?;
        if pixels.len() < needed {
            return None;
        }
        Some(Self {
            pixels,
            width: i32::try_from(width).ok()?,
            height: i32::try_from(height).ok()?,
        })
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
        let r = rect.intersect(self.bounds());
        for y in r.y..r.y + r.height {
            let start = y as usize * self.width as usize + r.x as usize;
            self.pixels[start..start + r.width as usize].fill(color.0);
        }
    }

    fn blend(&mut self, x: i32, y: i32, color: Color, coverage: u8) {
        if coverage == 0 || x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        let pixel = &mut self.pixels[y as usize * self.width as usize + x as usize];
        *pixel = color.over(Color(*pixel), coverage).0;
    }

    /// Draws a picture with its top left corner at `x, y`.
    pub fn image(&mut self, image: &Image, x: i32, y: i32) {
        let r = Rect::new(x, y, image.width, image.height).intersect(self.bounds());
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
