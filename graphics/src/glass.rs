//! Luxe Glass: dark, polished glass in front of a blurred picture.
//!
//! See DESIGN_SYSTEM.md for the look and its values.

use alloc::vec;
use alloc::vec::Vec;

use crate::surface::corner_coverage;
use crate::{Color, Rect, Surface};

/// Blurred pictures are stored smaller by this factor. Nobody can see that, and
/// it makes everything about sixteen times faster.
const STEP: i32 = 4;

/// What shines through glass: a blurred copy of a part of the screen.
pub struct Backdrop {
    /// The part of the screen that it shows.
    area: Rect,
    width: i32,
    height: i32,
    pixels: Vec<u32>,
}

/// The parts of a colour in two numbers, so that they can be added up quickly.
fn split(pixel: u32) -> (u32, u32) {
    (pixel & 0xff00ff, pixel >> 8 & 0xff)
}

impl Backdrop {
    /// Blurs a part of a surface. `radius` is in pixels.
    pub fn new(surface: &Surface, area: Rect, radius: i32) -> Self {
        let area = area.intersect(surface.bounds());
        let width = (area.width + STEP - 1) / STEP;
        let height = (area.height + STEP - 1) / STEP;
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                let (mut both, mut green, mut count) = (0, 0, 0);
                for row in 0..STEP {
                    let from = area.x + x * STEP;
                    let to = (from + STEP).min(area.right());
                    let y = (area.y + y * STEP + row).min(area.bottom() - 1);
                    for &pixel in surface.row(y, from, to - from) {
                        let (a, b) = split(pixel);
                        (both, green, count) = (both + a, green + b, count + 1);
                    }
                }
                let part = |sum: u32| sum / count.max(1);
                pixels.push(part(both >> 16) << 16 | part(green) << 8 | part(both & 0xffff));
            }
        }
        let mut backdrop = Self { area, width, height, pixels };
        // Three simple blurs together look like a perfect one.
        for _ in 0..3 {
            backdrop.blur_rows((radius / STEP / 2).max(1));
        }
        backdrop.pixels.iter_mut().for_each(|pixel| *pixel = saturate(*pixel));
        backdrop
    }

    /// Shows nothing but black.
    pub fn empty() -> Self {
        Self { area: Rect::default(), width: 0, height: 0, pixels: Vec::new() }
    }

    /// Blurs in both directions.
    fn blur_rows(&mut self, reach: i32) {
        for _ in 0..2 {
            let (width, height) = (self.width as usize, self.height as usize);
            // Turns the picture as well, so doing it twice covers both directions.
            let mut turned = vec![0; self.pixels.len()];
            let count = (2 * reach + 1) as u32;
            for (y, row) in self.pixels.chunks_exact(width.max(1)).enumerate() {
                let at = |x: i32| split(row[x.clamp(0, width as i32 - 1) as usize]);
                let (mut both, mut green) = (0, 0);
                for x in -reach..=reach {
                    let (a, b) = at(x);
                    (both, green) = (both + a, green + b);
                }
                for x in 0..width {
                    let part = |sum: u32| (sum + count / 2) / count;
                    turned[x * height + y] =
                        part(both >> 16) << 16 | part(green) << 8 | part(both & 0xffff);
                    let (new, old) = (at(x as i32 + reach + 1), at(x as i32 - reach));
                    (both, green) = (both + new.0 - old.0, green + new.1 - old.1);
                }
            }
            self.pixels = turned;
            (self.width, self.height) = (self.height, self.width);
        }
    }

    pub fn area(&self) -> Rect {
        self.area
    }

    /// Calls `each` with the colours of a row of the screen.
    fn row(&self, y: i32, x: i32, count: i32, mut each: impl FnMut(i32, u32)) {
        if self.pixels.is_empty() {
            return (0..count).for_each(|index| each(index, 0));
        }
        // Places between stored pixels, in 1/8 of one.
        let place = |at: i32, start: i32, size: i32| {
            let at = ((at - start) * 2 + 1 - STEP).clamp(0, (size - 1) * 2 * STEP);
            let first = at / (2 * STEP);
            (first as usize, (first + 1).min(size - 1) as usize, (at % (2 * STEP)) as u32)
        };
        let width = self.width as usize;
        let (top, bottom, down) = place(y, self.area.y, self.height);
        let (top, bottom) = (&self.pixels[top * width..], &self.pixels[bottom * width..]);
        for index in 0..count {
            let (left, right, along) = place(x + index, self.area.x, self.width);
            let mut sums = (0, 0);
            for (row, down) in [(top, 8 - down), (bottom, down)] {
                for (column, along) in [(left, 8 - along), (right, along)] {
                    let (both, green) = split(row[column]);
                    sums.0 += both * down * along;
                    sums.1 += green * down * along;
                }
            }
            each(index, (sums.0 >> 6 & 0xff00ff) | (sums.1 >> 6 & 0xff) << 8);
        }
    }
}

/// Makes colours a little stronger, as blurring and dark glass take some away.
fn saturate(pixel: u32) -> u32 {
    let [_, r, g, b] = pixel.to_be_bytes().map(i32::from);
    let light = (r * 77 + g * 150 + b * 29) >> 8;
    let part = |value: i32| (light + (value - light) * 5 / 4).clamp(0, 255) as u32;
    part(r) << 16 | part(g) << 8 | part(b)
}

/// How a piece of glass looks. Strengths run from 0 to 255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glass {
    pub radius: i32,
    pub tint: Color,
    /// How much the tint hides what is behind.
    pub opacity: u8,
    /// White light on the edge, one pixel wide or more.
    pub edge: u8,
    pub edge_width: i32,
    /// A soft light inside of the edge and from above.
    pub shine: u8,
}

impl Glass {
    /// Draws a piece of glass. Without a backdrop it is a plain, solid surface.
    pub fn draw(&self, surface: &mut Surface, area: Rect, backdrop: Option<&Backdrop>) {
        let visible = area.intersect(surface.clip());
        if visible.is_empty() {
            return;
        }
        let radius = self.radius.min(area.width / 2).min(area.height / 2).max(0);
        let line = self.edge_width.max(1);
        // The light inside of the edge fades over this distance.
        let depth = (line * 14).min(area.height / 2).max(1);
        let height = area.height.max(1);
        let mut colors = vec![0; visible.width as usize];
        for y in visible.y..visible.bottom() {
            let from_top = y - area.y;
            let from_end = from_top.min(area.bottom() - 1 - y);
            match backdrop {
                Some(backdrop) => {
                    let opacity = self.opacity;
                    backdrop.row(y, visible.x, visible.width, |index, pixel| {
                        colors[index as usize] = self.tint.over(Color(pixel), opacity).0;
                    });
                }
                None => colors.fill(self.tint.0),
            }
            // Light falls from above, and a little comes back from below.
            let shine = i32::from(self.shine);
            let from_above = shine * (height - 2 * from_top).max(0) / height / 2;
            let edge_light = i32::from(self.edge) * (3 * height - 2 * from_top) / (3 * height);
            let white = Color(0xff_ff_ff);
            // The edge has a touch of lavender.
            let rim = Color(0xe6_de_ff);
            for (index, color) in colors.iter_mut().enumerate() {
                let x = visible.x + index as i32;
                let from_side = (x - area.x).min(area.right() - 1 - x);
                let is_corner = from_side < radius && from_end < radius;
                // Distance from the edge, along the curve in the corners.
                let distance = if is_corner {
                    let (dx, dy) = (radius - from_side, radius - from_end);
                    (radius - (dx * dx + dy * dy).isqrt()).max(0)
                } else {
                    from_side.min(from_end)
                };
                let near = (depth - distance).max(0);
                let light = from_above + shine * near * near / (depth * depth);
                let mut new = *color;
                if light > 0 {
                    new = white.over(Color(new), light.min(255) as u8).0;
                }
                let coverage = if is_corner {
                    let outer = corner_coverage(radius, from_side, from_end);
                    let inner = if from_side < line || from_end < line {
                        0
                    } else {
                        let radius = (radius - line).max(0);
                        corner_coverage(radius, from_side - line, from_end - line)
                    };
                    let on_line = i32::from(outer.saturating_sub(inner));
                    if on_line > 0 && outer > 0 {
                        let light = edge_light * on_line / i32::from(outer);
                        new = rim.over(Color(new), light as u8).0;
                    }
                    outer
                } else {
                    if distance < line {
                        new = rim.over(Color(new), edge_light as u8).0;
                    }
                    255
                };
                *color = coverage_and(new, coverage);
            }
            for (pixel, color) in
                surface.row_mut(y, visible.x, visible.width).iter_mut().zip(&colors)
            {
                *pixel = Color(color & 0xff_ff_ff).over(Color(*pixel), (color >> 24) as u8).0;
            }
        }
    }
}

fn coverage_and(color: u32, coverage: u8) -> u32 {
    u32::from(coverage) << 24 | color & 0xff_ff_ff
}

#[cfg(test)]
mod tests {
    use super::*;

    const GLASS: Glass = Glass {
        radius: 12,
        tint: Color(0x101018),
        opacity: 150,
        edge: 90,
        edge_width: 1,
        shine: 20,
    };

    #[test]
    fn blurring_keeps_plain_colours() {
        let mut pixels = vec![0x808080; 90 * 70];
        let surface = Surface::new(&mut pixels, 90, 70).unwrap();
        let backdrop = Backdrop::new(&surface, surface.bounds(), 24);
        backdrop.row(33, 0, 90, |_, pixel| assert_eq!(pixel, 0x808080));
        backdrop.row(69, -5, 200, |_, pixel| assert_eq!(pixel, 0x808080));
    }

    #[test]
    fn blurring_makes_edges_soft() {
        let mut pixels = vec![0; 200 * 40];
        pixels.chunks_mut(200).for_each(|row| row[100..].fill(0xffffff));
        let surface = Surface::new(&mut pixels, 200, 40).unwrap();
        let backdrop = Backdrop::new(&surface, surface.bounds(), 24);
        let mut row = Vec::new();
        backdrop.row(20, 0, 200, |_, pixel| row.push(pixel & 0xff));
        assert!(row.is_sorted() && row[0] == 0 && row[199] == 255);
        assert!((90..165).contains(&row[100]));
    }

    #[test]
    fn glass_is_the_same_in_pieces() {
        let draw = |parts: &[Rect]| {
            let mut pixels: Vec<u32> = (0..100 * 80).map(|n| (n * 97) & 0xffffff).collect();
            let mut surface = Surface::new(&mut pixels, 100, 80).unwrap();
            let backdrop = Backdrop::new(&surface, surface.bounds(), 16);
            for &part in parts {
                surface.set_clip(part);
                GLASS.draw(&mut surface, Rect::new(5, 6, 80, 60), Some(&backdrop));
            }
            pixels
        };
        let whole = draw(&[Rect::new(0, 0, 100, 80)]);
        let parts = [Rect::new(0, 0, 37, 80), Rect::new(37, 0, 63, 11), Rect::new(37, 11, 63, 69)];
        assert!(whole == draw(&parts));
        // Outside of the round corner nothing changes.
        assert_eq!(whole[6 * 100 + 5], (6 * 100 + 5) * 97);
        assert_ne!(whole[40 * 100 + 40], ((40 * 100 + 40) * 97) & 0xffffff);
    }

    #[test]
    fn small_and_hidden_glass_is_fine() {
        let mut pixels = vec![7; 100];
        let mut surface = Surface::new(&mut pixels, 10, 10).unwrap();
        let backdrop = Backdrop::new(&surface, Rect::new(50, 50, 9, 9), 24);
        for area in [Rect::new(3, 3, 1, 1), Rect::new(-50, 2, 20, 20), Rect::default()] {
            GLASS.draw(&mut surface, area, Some(&backdrop));
            GLASS.draw(&mut surface, area, None);
        }
        assert_eq!(pixels.iter().filter(|&&pixel| pixel != 7).count(), 1);
    }
}
