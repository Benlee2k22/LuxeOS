//! The Luxe OS mark: an L made of two mitred bars.
//!
//! The bars meet on a 45 degree line and never touch. The upright is platinum
//! and the foot is electric purple. Both free ends are cut at the same angle.

use crate::{Point, SUBPIXELS, Surface, palette};

/// Side of the grid the mark is designed on.
const GRID: i32 = 64;

const UPRIGHT: [(i32, i32); 4] = [(0, 14), (14, 0), (14, 40), (0, 54)];
const FOOT: [(i32, i32); 4] = [(18, 44), (58, 44), (44, 58), (4, 58)];

/// Draws the mark in a `size` by `size` pixel square with its corner at `x, y`.
pub fn draw(surface: &mut Surface, x: i32, y: i32, size: i32) {
    let place = |points: [(i32, i32); 4]| {
        points.map(|(px, py)| {
            Point::new(
                x * SUBPIXELS + px * size * SUBPIXELS / GRID,
                y * SUBPIXELS + py * size * SUBPIXELS / GRID,
            )
        })
    };
    surface.fill_polygon(&place(UPRIGHT), palette::PLATINUM_WHITE);
    surface.fill_polygon(&place(FOOT), palette::ELECTRIC_PURPLE);
}
