use crate::{Color, Surface};

/// Units per pixel in a [`Point`].
pub const SUBPIXELS: i32 = 256;
/// Sample lines per pixel row. Horizontal coverage is exact.
const LINES: usize = 8;
/// Most edges that may cross one sample line.
const MAX_CROSSINGS: usize = 8;

/// A position in 1/256 of a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Sorted x positions where the outline crosses the horizontal line at `y`.
fn crossings(points: &[Point], y: i32) -> ([i32; MAX_CROSSINGS], usize) {
    let mut found = [0; MAX_CROSSINGS];
    let mut count = 0;
    for (i, &a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        if (a.y <= y) != (b.y <= y) && count < MAX_CROSSINGS {
            let along = i64::from(y - a.y) * i64::from(b.x - a.x) / i64::from(b.y - a.y);
            found[count] = a.x + along as i32;
            count += 1;
        }
    }
    found[..count].sort_unstable();
    (found, count)
}

pub(crate) fn fill(surface: &mut Surface, points: &[Point], color: Color) {
    let xs = points.iter().map(|p| p.x);
    let ys = points.iter().map(|p| p.y);
    let (Some(x0), Some(x1), Some(y0), Some(y1)) =
        (xs.clone().min(), xs.max(), ys.clone().min(), ys.max())
    else {
        return;
    };
    let left = x0.div_euclid(SUBPIXELS).max(0);
    let right = (x1.div_euclid(SUBPIXELS) + 1).min(surface.width());
    let top = y0.div_euclid(SUBPIXELS).max(0);
    let bottom = (y1.div_euclid(SUBPIXELS) + 1).min(surface.height());

    for y in top..bottom {
        let step = SUBPIXELS / LINES as i32;
        let lines: [_; LINES] = core::array::from_fn(|line| {
            crossings(points, y * SUBPIXELS + line as i32 * step + step / 2)
        });
        for x in left..right {
            let start = x * SUBPIXELS;
            let mut covered = 0;
            for (positions, count) in &lines {
                for span in positions[..*count].as_chunks::<2>().0 {
                    covered += (span[1].min(start + SUBPIXELS) - span[0].max(start)).max(0);
                }
            }
            let full = SUBPIXELS * LINES as i32;
            surface.blend(x, y, color, (covered * 255 / full) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(points: &[(i32, i32)]) -> [u32; 16] {
        let points: Vec<_> = points.iter().map(|&(x, y)| Point::new(x, y)).collect();
        let mut pixels = [0; 16];
        let mut surface = Surface::new(&mut pixels, 4, 4).unwrap();
        fill(&mut surface, &points, Color(0xff));
        pixels
    }

    #[test]
    fn whole_pixels_are_solid() {
        let p = draw(&[(256, 256), (768, 256), (768, 768), (256, 768)]);
        assert_eq!(p, [0, 0, 0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn half_covered_pixels_are_half_bright() {
        let p = draw(&[(128, 0), (256, 0), (256, 256), (128, 256)]);
        assert_eq!(p[0], 127);
        let diagonal = draw(&[(0, 0), (256, 0), (0, 256)]);
        assert!((124..=130).contains(&diagonal[0]), "{}", diagonal[0]);
    }

    #[test]
    fn shapes_outside_the_surface_are_ignored() {
        assert_eq!(draw(&[(-900, -900), (-300, -900), (-300, -300)]), [0; 16]);
        assert_eq!(draw(&[]), [0; 16]);
    }
}
