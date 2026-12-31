use alloc::vec;
use alloc::vec::Vec;

use crate::{Color, Rect, Surface};

/// A soft shadow for rectangles of any size.
///
/// Only one corner and one step of the edges are calculated. The rest repeats.
pub struct Shadow {
    /// How far it reaches beyond the rectangle.
    reach: i32,
    /// Side of the square that is stored: the reach outside and inside.
    side: i32,
    corner: Vec<u8>,
}

impl Shadow {
    /// `strength` is the darkest value, from 0 to 255.
    pub fn new(reach: i32, strength: u8) -> Self {
        let reach = reach.max(1);
        let side = 2 * reach;
        // Along one axis, light falls off smoothly from outside to inside.
        let profile: Vec<i32> = (0..side)
            .map(|at| {
                // Smooth step from 0 to 256.
                let t = (2 * at + 1) * 256 / (2 * side);
                (t * t * (768 - 2 * t)) >> 16
            })
            .collect();
        let mut corner = vec![0; (side * side) as usize];
        for y in 0..side {
            for x in 0..side {
                let value = profile[x as usize] * profile[y as usize] * i32::from(strength);
                corner[(y * side + x) as usize] = (value >> 16) as u8;
            }
        }
        Self { reach, side, corner }
    }

    /// Everything that the shadow of a rectangle can touch.
    pub fn area(&self, rect: Rect) -> Rect {
        rect.inset(-self.reach)
    }

    /// Draws the shadow of `rect`, except where `hidden` covers it anyway.
    pub fn draw(&self, surface: &mut Surface, rect: Rect, hidden: Rect) {
        let area = self.area(rect);
        let visible = area.intersect(surface.clip());
        // Distance from the nearest edge, up to where the shadow is full.
        let place =
            |at: i32, start: i32, end: i32| (at - start).min(end - 1 - at).min(self.side - 1);
        for y in visible.y..visible.bottom() {
            let row = place(y, area.y, area.bottom()) * self.side;
            let covered = y >= hidden.y && y < hidden.bottom();
            for x in visible.x..visible.right() {
                if covered && x >= hidden.x && x < hidden.right() {
                    continue;
                }
                let strength = self.corner[(row + place(x, area.x, area.right())) as usize];
                if let [pixel] = surface.row_mut(y, x, 1) {
                    *pixel = Color(0).over(Color(*pixel), strength).0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadows_fade_outwards() {
        let mut pixels = vec![0xffffff; 100 * 100];
        let mut s = Surface::new(&mut pixels, 100, 100).unwrap();
        let rect = Rect::new(30, 30, 40, 40);
        Shadow::new(10, 200).draw(&mut s, rect, rect.inset(4));
        let row: Vec<u32> = s.row(50, 0, 100).iter().map(|p| p & 0xff).collect();
        assert_eq!((row[19], row[80], row[50]), (255, 255, 255));
        assert!(row[20..34].is_sorted_by(|a, b| a >= b) && row[33] < 150);
        assert!(row[20..34].iter().eq(row[66..80].iter().rev()));
    }
}
