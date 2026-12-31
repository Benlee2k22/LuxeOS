//! Draws windows with their title bars.

use luxe_graphics::{Color, Mask, Path, Point, Rect, Shadow, Surface, palette};
use luxe_ui::Fonts;
use luxe_window_manager::{BUTTON, EDGE, Part, TITLE};

use crate::client::Buffer;

const RADIUS: i32 = 9;
const LINE: Color = Color(0x34_34_38);

/// A window as it looks at one moment.
pub struct Look<'a> {
    pub frame: Rect,
    /// The part of the frame for the program.
    pub content: Rect,
    /// It fills a part of the screen, so it needs no round corners.
    pub is_placed: bool,
    pub is_active: bool,
    pub hovered: Option<Part>,
    pub title: &'a str,
    pub buffer: &'a Buffer,
}

/// Things to draw windows with, prepared once.
pub struct Style {
    pub scale: i32,
    pub shadow: Shadow,
    close: Mask,
    /// One row of a window's contents on its way to the screen.
    row: alloc::vec::Vec<u32>,
}

impl Style {
    pub fn new(scale: i32) -> Self {
        let at = |x: i32, y: i32| Point::new(x * 128 * scale, y * 128 * scale);
        let width = 300 * scale;
        let mut close = Path::new();
        close.stroke(at(-9, -9), at(9, 9), width);
        close.stroke(at(-9, 9), at(9, -9), width);
        Self {
            scale,
            shadow: Shadow::new(22 * scale, 150),
            close: close.fill(),
            row: alloc::vec::Vec::new(),
        }
    }

    /// Everything that a window at this place can touch.
    pub fn area(&self, frame: Rect, is_placed: bool) -> Rect {
        if is_placed {
            return frame;
        }
        self.shadow.area(frame.moved(0, 6 * self.scale)).union(frame)
    }

    /// A part of the window that hides everything behind it.
    pub fn solid(&self, frame: Rect, is_placed: bool) -> Rect {
        if is_placed { frame } else { frame.inset(RADIUS * self.scale / 3) }
    }

    pub fn draw(&mut self, look: &Look, surface: &mut Surface, fonts: &mut Fonts) {
        let s = self.scale;
        let clip = surface.clip();
        let radius = if look.is_placed { 0 } else { RADIUS * s };
        if !look.is_placed {
            let hidden = self.solid(look.frame, false).inset(RADIUS * s);
            self.shadow.draw(surface, look.frame.moved(0, 6 * s), hidden);
        }

        // The frame shows around the contents and where they are missing.
        surface.rounded(look.frame, radius, palette::GRAPHITE);
        self.draw_content(look, surface, radius);
        surface.set_clip(clip);
        self.draw_title(look, surface, fonts);
        if !look.is_placed {
            surface.outline(look.frame, radius, EDGE * s, LINE);
        }
        let line = Rect::new(look.frame.x + s, look.content.y - s, look.frame.width - 2 * s, s);
        surface.fill(line, palette::SURFACE_GREY);
    }

    fn draw_content(&mut self, look: &Look, surface: &mut Surface, radius: i32) {
        let content = look.content;
        let there = Rect::new(content.x, content.y, look.buffer.width, look.buffer.height);
        let visible = there.intersect(content).intersect(surface.clip());
        // The corners at the bottom follow the frame.
        let straight = content.bottom() - radius;
        self.row.resize(visible.width.max(0) as usize, 0);
        for y in visible.y..visible.bottom() {
            let (from_x, from_y) = (visible.x - content.x, y - content.y);
            if y < straight {
                let target = surface.row_mut(y, visible.x, visible.width);
                look.buffer.row(from_x, from_y, target);
                continue;
            }
            look.buffer.row(from_x, from_y, &mut self.row);
            // The inner corner is smaller by the width of the edge.
            let inner = radius - EDGE * self.scale;
            let from_bottom = content.bottom() - 1 - y;
            for (index, &pixel) in self.row.iter().enumerate() {
                let x = visible.x + index as i32;
                let from_side = (x - content.x).min(content.right() - 1 - x);
                surface.corner_pixel(x, y, Color(pixel), inner, from_side, from_bottom);
            }
        }
    }

    fn draw_title(&self, look: &Look, surface: &mut Surface, fonts: &mut Fonts) {
        let s = self.scale;
        let frame = look.frame;
        let bar = Rect { height: TITLE * s, ..frame };
        if bar.intersect(surface.clip()).is_empty() {
            return;
        }
        let color = if look.is_active { palette::PLATINUM_WHITE } else { palette::SECONDARY_TEXT };
        let size = 13 * s as u16;
        let room = frame.width - 3 * BUTTON * s - 30 * s;
        let end = fonts.medium.fit(look.title, size, room);
        let place = (frame.x + 15 * s, frame.y + 23 * s);
        surface.write((&mut fonts.medium, size), place, color, &look.title[..end]);

        for (index, part) in [Part::Close, Part::Maximize, Part::Minimize].into_iter().enumerate() {
            let left = frame.right() - (index as i32 + 1) * BUTTON * s;
            let button = Rect::new(left, frame.y, BUTTON * s, TITLE * s);
            let is_hovered = look.hovered == Some(part);
            if is_hovered {
                let area = Rect::new(button.x + 5 * s, button.y + 5 * s, 32 * s, 26 * s);
                surface.rounded(area, 5 * s, palette::SURFACE_GREY);
            }
            let color = if is_hovered || look.is_active {
                palette::PLATINUM_WHITE
            } else {
                palette::SECONDARY_TEXT
            };
            let (x, y) = (button.x + 21 * s, button.y + 18 * s);
            match part {
                Part::Close => surface.mask(&self.close, x, y, color),
                Part::Maximize if look.is_placed => {
                    surface.outline(Rect::new(x - 2 * s, y - 5 * s, 8 * s, 8 * s), 2 * s, s, color);
                    let front = Rect::new(x - 5 * s, y - 2 * s, 8 * s, 8 * s);
                    let behind = if is_hovered { palette::SURFACE_GREY } else { palette::GRAPHITE };
                    surface.rounded(front, 2 * s, behind);
                    surface.outline(front, 2 * s, s, color);
                }
                Part::Maximize => {
                    let square = Rect::new(x - 5 * s, y - 5 * s, 10 * s, 10 * s);
                    surface.outline(square, 2 * s, s, color);
                }
                _ => surface.fill(Rect::new(x - 5 * s, y, 10 * s, s), color),
            }
        }
    }
}
