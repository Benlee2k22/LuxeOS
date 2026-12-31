use luxe_desktop_protocol::Cursor;
use luxe_graphics::{Mask, Path, Point, Rect, Surface, palette};
use luxe_window_manager::Sides;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Arrow,
    Text,
    Cross,
    Horizontal,
    Vertical,
    /// From the top left to the bottom right.
    Falling,
    Rising,
}

impl From<Cursor> for Shape {
    fn from(cursor: Cursor) -> Self {
        match cursor {
            Cursor::Arrow => Self::Arrow,
            Cursor::Text => Self::Text,
            Cursor::Cross => Self::Cross,
        }
    }
}

impl From<Sides> for Shape {
    fn from(sides: Sides) -> Self {
        match (sides.left || sides.right, sides.top || sides.bottom) {
            (true, false) => Self::Horizontal,
            (false, _) => Self::Vertical,
            _ if sides.left == sides.top => Self::Falling,
            _ => Self::Rising,
        }
    }
}

type Line = ((i32, i32), (i32, i32));

/// A shape in white with a dark edge, so that it shows on every background.
pub struct Pointer {
    pub shape: Shape,
    edge: Mask,
    inside: Mask,
}

impl Pointer {
    pub fn new(shape: Shape, scale: i32) -> Self {
        // In tenths of a pixel.
        let at = |x: i32, y: i32| Point::new(x * 256 * scale / 10, y * 256 * scale / 10);
        let width = |tenths: i32| tenths * 256 * scale / 10;
        let draw = |lines: &[Line], thick: i32| {
            let mut path = Path::new();
            for &((x0, y0), (x1, y1)) in lines {
                path.stroke(at(x0, y0), at(x1, y1), width(thick));
                // Round ends and corners.
                path.circle(at(x0, y0), width(thick) / 2);
                path.circle(at(x1, y1), width(thick) / 2);
            }
            path
        };
        const ARROW: [(i32, i32); 7] =
            [(0, 0), (0, 165), (38, 130), (62, 185), (86, 174), (62, 120), (113, 120)];
        let (edge, inside) = match shape {
            Shape::Arrow => {
                let next = |index: usize| ARROW[(index + 1) % ARROW.len()];
                let sides: [_; 7] = core::array::from_fn(|index| (ARROW[index], next(index)));
                let mut inside = Path::new();
                inside.move_to(at(0, 0));
                ARROW.iter().for_each(|&(x, y)| inside.line_to(at(x, y)));
                (draw(&sides, 24), inside)
            }
            Shape::Text => {
                let lines = [((0, -75), (0, 75)), ((-28, -80), (28, -80)), ((-28, 80), (28, 80))];
                (draw(&lines, 32), draw(&lines, 13))
            }
            Shape::Cross => {
                let lines = [((-85, 0), (85, 0)), ((0, -85), (0, 85))];
                (draw(&lines, 32), draw(&lines, 13))
            }
            Shape::Horizontal | Shape::Vertical | Shape::Falling | Shape::Rising => {
                // One arrow in both directions, turned as needed.
                let turn = |(x, y): (i32, i32)| match shape {
                    Shape::Vertical => (y, x),
                    // The sine of 45° is about 0.707.
                    Shape::Falling => ((x - y) * 707 / 1000, (x + y) * 707 / 1000),
                    Shape::Rising => ((x + y) * 707 / 1000, (y - x) * 707 / 1000),
                    _ => (x, y),
                };
                let lines = [
                    ((-85, 0), (85, 0)),
                    ((-85, 0), (-50, -35)),
                    ((-85, 0), (-50, 35)),
                    ((85, 0), (50, -35)),
                    ((85, 0), (50, 35)),
                ]
                .map(|(a, b)| (turn(a), turn(b)));
                (draw(&lines, 36), draw(&lines, 15))
            }
        };
        Self { shape, edge: edge.fill(), inside: inside.fill() }
    }

    /// The area it covers when it points at `x, y`.
    pub fn area(&self, x: i32, y: i32) -> Rect {
        self.edge.area.union(self.inside.area).moved(x, y)
    }

    pub fn draw(&self, surface: &mut Surface, x: i32, y: i32) {
        surface.mask(&self.edge, x, y, palette::MIDNIGHT_BLACK);
        surface.mask(&self.inside, x, y, palette::PLATINUM_WHITE);
    }
}
