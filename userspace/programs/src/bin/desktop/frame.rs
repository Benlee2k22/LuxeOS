//! Draws windows with their title bars.

use luxe_graphics::{Color, Mask, Path, Point, Rect, Shadow, Surface, palette};
use luxe_programs::settings::Quality;
use luxe_ui::design::{self, HOVER};
use luxe_ui::{Fonts, Weight};
use luxe_window_manager::{BUTTON, EDGE, Part, TITLE};

use crate::client::Buffer;
use crate::look::{Icons, Wallpaper};

const RADIUS: i32 = design::radius::WINDOW;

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
    pub icon: &'a str,
    pub buffer: &'a Buffer,
}

/// Things to draw windows with, prepared once.
pub struct Style {
    pub scale: i32,
    pub shadow: Shadow,
    quality: Quality,
    close: Mask,
    /// One row of a window's contents on its way to the screen.
    row: alloc::vec::Vec<u32>,
}

impl Style {
    pub fn new(scale: i32, quality: Quality) -> Self {
        let at = |x: i32, y: i32| Point::new(x * 128 * scale, y * 128 * scale);
        let width = 330 * scale;
        let mut close = Path::new();
        close.stroke(at(-10, -10), at(10, 10), width);
        close.stroke(at(-10, 10), at(10, -10), width);
        let (reach, strength) = if quality == Quality::Performance { (8, 90) } else { (34, 130) };
        Self {
            scale,
            shadow: Shadow::new(reach * scale, strength),
            quality,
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

    pub fn draw(
        &mut self,
        look: &Look,
        surface: &mut Surface,
        (fonts, icons): (&mut Fonts, &mut Icons),
        wallpaper: &Wallpaper,
    ) {
        let s = self.scale;
        let clip = surface.clip();
        let radius = if look.is_placed { 0 } else { RADIUS * s };
        if !look.is_placed {
            let hidden = self.solid(look.frame, false).inset(RADIUS * s);
            self.shadow.draw(surface, look.frame.moved(0, 6 * s), hidden);
        }

        // The frame shows around the contents and where they are missing.
        let frame = look.frame;
        let below = Rect { y: look.content.y, height: frame.bottom() - look.content.y, ..frame };
        surface.set_clip(clip.intersect(below));
        surface.rounded(frame, radius, palette::MIDNIGHT_BLACK);
        // The glass of the title bar shows the wallpaper, wherever the window is.
        let bar = Rect { height: TITLE * s, ..frame };
        surface.set_clip(clip.intersect(bar));
        let glass = design::title_bar(s, look.is_active);
        let glass = luxe_graphics::Glass { radius, ..glass };
        let is_glass = self.quality != Quality::Performance;
        let whole = Rect { height: 2 * TITLE * s + radius, ..frame };
        glass.draw(surface, whole, is_glass.then_some(&wallpaper.blurred));
        surface.set_clip(clip);
        self.draw_content(look, surface, radius);
        self.draw_title(look, surface, fonts, icons);
        if !look.is_placed {
            // Active windows have a little purple in their edge.
            let (color, strength) = if look.is_active {
                (palette::LIGHT_LAVENDER, 105)
            } else {
                (palette::PLATINUM_WHITE, 40)
            };
            surface.ring(frame, radius, EDGE * s, color, strength);
        }
        let line = Rect::new(frame.x + s, look.content.y - s, frame.width - 2 * s, s);
        surface.tint(line, palette::PLATINUM_WHITE, 22);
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

    fn draw_title(&self, look: &Look, surface: &mut Surface, fonts: &mut Fonts, icons: &mut Icons) {
        let s = self.scale;
        let frame = look.frame;
        let bar = Rect { height: TITLE * s, ..frame };
        if bar.intersect(surface.clip()).is_empty() {
            return;
        }
        let color = if look.is_active { palette::PLATINUM_WHITE } else { palette::SECONDARY_TEXT };
        let square = Rect::new(frame.x + 14 * s, frame.y, 22 * s, TITLE * s);
        icons.draw(surface, look.icon, square, 22 * s, if look.is_active { 255 } else { 150 });
        let x = square.right() + 10 * s;
        let room = Rect { x, width: frame.right() - 3 * BUTTON * s - 8 * s - x, ..bar };
        design::label(surface, fonts, room, (Weight::Medium, 14 * s as u16), color, look.title);

        for (index, part) in [Part::Close, Part::Maximize, Part::Minimize].into_iter().enumerate() {
            let left = frame.right() - (index as i32 + 1) * BUTTON * s;
            let button = Rect::new(left, frame.y, BUTTON * s, TITLE * s);
            let (x, y) = (button.x + BUTTON * s / 2 - 3 * s, button.y + TITLE * s / 2);
            if look.hovered == Some(part) {
                let area = Rect::new(x - 15 * s, y - 15 * s, 30 * s, 30 * s);
                design::highlight(surface, area, 9 * s, HOVER + 10);
            }
            match part {
                Part::Close => surface.mask(&self.close, x, y, color),
                Part::Maximize if look.is_placed => {
                    // Two squares, one behind the other.
                    let back = Rect::new(x - 2 * s, y - 5 * s, 8 * s, 8 * s);
                    surface.fill(Rect { height: s, ..back }, color);
                    surface.fill(Rect::new(back.right() - s, back.y, s, back.height), color);
                    surface.outline(Rect::new(x - 5 * s, y - 2 * s, 8 * s, 8 * s), 2 * s, s, color);
                }
                Part::Maximize => {
                    let square = Rect::new(x - 5 * s, y - 5 * s, 11 * s, 11 * s);
                    surface.outline(square, 3 * s, s, color);
                }
                _ => surface.fill(Rect::new(x - 5 * s, y, 11 * s, s), color),
            }
        }
    }
}
