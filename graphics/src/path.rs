//! Filled shapes with smooth edges.
//!
//! All arithmetic uses whole numbers, because neither the kernel nor programs
//! use the floating point unit. Coordinates count 1/256 of a pixel.

use alloc::vec;
use alloc::vec::Vec;

use crate::Rect;

/// One pixel in path coordinates.
pub const PIXEL: i32 = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// A point at whole pixels.
    pub const fn pixels(x: i32, y: i32) -> Self {
        Self { x: x * PIXEL, y: y * PIXEL }
    }

    fn between(self, other: Self, part: i32, whole: i32) -> Self {
        let mix = |a: i32, b: i32| {
            let step = i64::from(b - a) * i64::from(part);
            // Round to the nearest instead of towards zero.
            a + (2 * step + i64::from(whole)).div_euclid(2 * i64::from(whole)) as i32
        };
        Self::new(mix(self.x, other.x), mix(self.y, other.y))
    }
}

/// How much of each pixel a shape covers, from 0 to 255.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mask {
    /// Where it belongs, in whole pixels.
    pub area: Rect,
    pub coverage: Vec<u8>,
}

/// An outline made of closed parts. Every part counts, wherever parts with the
/// same direction overlap. A part with the opposite direction cuts a hole.
#[derive(Clone, Debug, Default)]
pub struct Path {
    lines: Vec<(Point, Point)>,
    start: Point,
    last: Point,
}

impl Path {
    pub fn new() -> Self {
        Self::default()
    }

    /// Closes the current part and starts a new one.
    pub fn move_to(&mut self, to: Point) {
        self.close();
        (self.start, self.last) = (to, to);
    }

    pub fn line_to(&mut self, to: Point) {
        if to != self.last {
            self.lines.push((self.last, to));
        }
        self.last = to;
    }

    /// A curve that is pulled towards one point.
    pub fn curve_to(&mut self, pull: Point, to: Point) {
        let from = self.last;
        // How far the curve is from a straight line decides how many pieces it
        // needs to look round.
        let bend = |a: i32, b: i32, c: i32| i64::from(a) - 2 * i64::from(b) + i64::from(c);
        let deviation = bend(from.x, pull.x, to.x).abs() + bend(from.y, pull.y, to.y).abs();
        let pieces = ((deviation / 24).isqrt() + 1).min(64) as i32;
        for piece in 1..pieces {
            let first = from.between(pull, piece, pieces);
            let second = pull.between(to, piece, pieces);
            self.line_to(first.between(second, piece, pieces));
        }
        self.line_to(to);
    }

    pub fn close(&mut self) {
        self.line_to(self.start);
    }

    /// Adds a circle.
    pub fn circle(&mut self, center: Point, radius: i32) {
        // Eight curves. The numbers are the tangent of 22.5° and the sine of
        // 45°, times 65,536.
        let part = |factor: i64| ((i64::from(radius) * factor + 32_768) >> 16) as i32;
        let (t, s) = (part(27_146), part(46_341));
        let r = radius;
        let at = |x: i32, y: i32| Point::new(center.x + x, center.y + y);
        self.move_to(at(r, 0));
        for (pull, to) in [
            ((r, t), (s, s)),
            ((t, r), (0, r)),
            ((-t, r), (-s, s)),
            ((-r, t), (-r, 0)),
            ((-r, -t), (-s, -s)),
            ((-t, -r), (0, -r)),
            ((t, -r), (s, -s)),
            ((r, -t), (r, 0)),
        ] {
            self.curve_to(at(pull.0, pull.1), at(to.0, to.1));
        }
    }

    /// Adds a straight stroke with flat ends.
    pub fn stroke(&mut self, from: Point, to: Point, width: i32) {
        let (dx, dy) = (i64::from(to.x - from.x), i64::from(to.y - from.y));
        let length = (dx * dx + dy * dy).isqrt();
        if length == 0 {
            return;
        }
        // Half the width, at a right angle to the stroke.
        let across = |d: i64| ((d * i64::from(width) + length) / (2 * length)) as i32;
        let (x, y) = (across(-dy), across(dx));
        self.move_to(Point::new(from.x + x, from.y + y));
        self.line_to(Point::new(from.x - x, from.y - y));
        self.line_to(Point::new(to.x - x, to.y - y));
        self.line_to(Point::new(to.x + x, to.y + y));
        self.close();
    }

    /// Calculates how much of each pixel lies inside.
    pub fn fill(mut self) -> Mask {
        self.close();
        let points = || self.lines.iter().flat_map(|&(a, b)| [a, b]);
        let (Some(left), Some(right)) = (points().map(|p| p.x).min(), points().map(|p| p.x).max())
        else {
            return Mask::default();
        };
        let top = points().map(|p| p.y).min().unwrap_or(0).div_euclid(PIXEL);
        let bottom = points().map(|p| p.y).max().unwrap_or(0).div_euclid(PIXEL) + 1;
        let left = left.div_euclid(PIXEL);
        let right = right.div_euclid(PIXEL) + 1;
        let (width, height) = ((right - left) as usize, (bottom - top) as usize);

        let mut raster = Raster { cells: vec![0; (width + 2) * height], stride: width + 2 };
        let origin = Point::pixels(left, top);
        for &(a, b) in &self.lines {
            raster.line(a, b, origin);
        }
        let mut coverage = Vec::with_capacity(width * height);
        for row in raster.cells.chunks_exact(width + 2) {
            let mut sum = 0i64;
            coverage.extend(row[..width].iter().map(|cell| {
                sum += i64::from(*cell);
                ((sum.abs().min(ONE) * 255 + ONE / 2) >> SHIFT) as u8
            }));
        }
        Mask { area: Rect::new(left, top, width as i32, height as i32), coverage }
    }
}

const SHIFT: u32 = 16;
const ONE: i64 = 1 << SHIFT;

/// Each cell holds the change of coverage from the pixel before it.
struct Raster {
    cells: Vec<i32>,
    stride: usize,
}

impl Raster {
    fn line(&mut self, a: Point, b: Point, origin: Point) {
        if a.y == b.y {
            return;
        }
        let scale = |p: Point| {
            let part = |value: i32, zero: i32| i64::from(value - zero) * (ONE / i64::from(PIXEL));
            (part(p.x, origin.x), part(p.y, origin.y))
        };
        let (direction, (x0, y0), (x1, y1)) =
            if a.y < b.y { (1, scale(a), scale(b)) } else { (-1, scale(b), scale(a)) };
        let x_at = |y: i64| x0 + (x1 - x0) * (y - y0) / (y1 - y0);
        for row in y0 >> SHIFT..=(y1 - 1) >> SHIFT {
            let top = y0.max(row << SHIFT);
            let bottom = y1.min((row + 1) << SHIFT);
            let (xa, xb) = (x_at(top), x_at(bottom));
            let start = row as usize * self.stride;
            let cells = &mut self.cells[start..start + self.stride];
            Self::span(cells, xa.min(xb), xa.max(xb), (bottom - top) * direction);
        }
    }

    /// Spreads the height `d` of an edge that runs from `x0` to `x1` in one row.
    fn span(cells: &mut [i32], x0: i64, x1: i64, d: i64) {
        let first = x0 >> SHIFT;
        let last = (x1 + ONE - 1) >> SHIFT;
        let at = first as usize;
        let mut add = |index: usize, share: i64| cells[index] += ((d * share) >> SHIFT) as i32;
        if last <= first + 1 {
            // Within one pixel: what is to the right of the middle counts.
            let middle = (x0 + x1) / 2 - (first << SHIFT);
            let share = (d * middle) >> SHIFT;
            cells[at] += (d - share) as i32;
            cells[at + 1] += share as i32;
            return;
        }
        // The edge crosses several pixels, each by the same height.
        let slope = (ONE << SHIFT) / (x1 - x0);
        let enter = ONE - (x0 - (first << SHIFT));
        let leave = x1 - ((last - 1) << SHIFT);
        let half_square = |length: i64| (((length * length) >> SHIFT) * slope) >> (SHIFT + 1);
        let start = half_square(enter);
        let end = half_square(leave);
        let mut total = start;
        add(at, start);
        let mut before = start;
        for index in first + 1..last - 1 {
            // Covered area up to and including this pixel.
            let middle = (index << SHIFT) + ONE / 2 - x0;
            let covered = (middle * slope) >> SHIFT;
            add(index as usize, covered - before);
            total += covered - before;
            before = covered;
        }
        let left = last as usize;
        add(left - 1, ONE - end - total);
        add(left, end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(mask: &Mask) -> f64 {
        mask.coverage.iter().map(|&c| f64::from(c) / 255.0).sum()
    }

    fn rectangle(x0: i32, y0: i32, x1: i32, y1: i32) -> Path {
        let mut path = Path::new();
        path.move_to(Point::new(x0, y0));
        path.line_to(Point::new(x1, y0));
        path.line_to(Point::new(x1, y1));
        path.line_to(Point::new(x0, y1));
        path
    }

    #[test]
    fn rectangles_cover_parts_of_pixels() {
        let mask = rectangle(128, 0, 3 * 256, 256 + 64).fill();
        assert_eq!((mask.area.x, mask.area.y), (0, 0));
        let row = |y: i32| {
            let start = (y * mask.area.width) as usize;
            &mask.coverage[start..start + 3]
        };
        assert_eq!(row(0), [128, 255, 255]);
        assert_eq!(row(1), [32, 64, 64]);
    }

    #[test]
    fn shapes_have_the_right_area() {
        let mut circle = Path::new();
        circle.circle(Point::new(5000, -3000), 20 * 256 + 77);
        // Curves of this kind come within half a percent of a real circle.
        let radius = 20.0 + 77.0 / 256.0;
        assert!((area(&circle.fill()) - radius * radius * core::f64::consts::PI).abs() < 6.5);

        let mut triangle = Path::new();
        triangle.move_to(Point::pixels(-7, 3));
        triangle.line_to(Point::pixels(40, 9));
        triangle.line_to(Point::pixels(2, 30));
        // Half of the cross product of two sides.
        assert!((area(&triangle.fill()) - (47.0 * 27.0 - 6.0 * 9.0) / 2.0).abs() < 1.5);

        let mut stroke = Path::new();
        stroke.stroke(Point::pixels(0, 0), Point::pixels(30, 40), 3 * 256);
        assert!((area(&stroke.fill()) - 150.0).abs() < 1.0);
    }

    #[test]
    fn holes_and_overlaps() {
        let mut path = rectangle(0, 0, 2560, 2560);
        // The other way round.
        path.move_to(Point::pixels(2, 2));
        path.line_to(Point::pixels(2, 5));
        path.line_to(Point::pixels(5, 5));
        path.line_to(Point::pixels(5, 2));
        assert!((area(&path.fill()) - 91.0).abs() < 0.1);
        let mut twice = rectangle(0, 0, 2560, 2560);
        twice.close();
        twice.lines.extend(twice.lines.clone());
        assert!((area(&twice.fill()) - 100.0).abs() < 0.1);
        assert_eq!(Path::new().fill(), Mask::default());
    }

    #[test]
    fn nothing_leaks_to_the_right() {
        // Flat slopes are the hard case for rounding.
        let mut random = 9u64;
        for _ in 0..2000 {
            let mut next = |limit: i32| {
                random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (random >> 33) as i32 % limit
            };
            let mut path = Path::new();
            path.move_to(Point::new(next(9000), next(900)));
            for _ in 0..5 {
                path.line_to(Point::new(next(9000), next(900)));
            }
            path.move_to(Point::pixels(60, 2));
            path.line_to(Point::pixels(61, 2));
            path.line_to(Point::pixels(61, 3));
            let mask = path.fill();
            for y in 0..mask.area.height {
                let index = (y * mask.area.width + 50 - mask.area.x) as usize;
                assert!(mask.coverage[index] <= 1, "{}", mask.coverage[index]);
            }
        }
    }
}
