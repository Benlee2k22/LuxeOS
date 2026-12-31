use alloc::string::String;
use alloc::vec::Vec;

use luxe_graphics::{Color, Rect, Shadow, Surface, palette};
use luxe_ui::Fonts;
use luxe_window_manager::WindowId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Starts a program.
    Start(&'static str),
    Show(WindowId),
    Leave,
}

/// The menu of the desktop.
pub struct Menu {
    pub area: Rect,
    /// `None` is a line between groups.
    items: Vec<Option<(String, Choice)>>,
    pub chosen: Option<usize>,
    scale: i32,
}

const WIDTH: i32 = 220;
const ITEM: i32 = 32;
const GAP: i32 = 9;
const PADDING: i32 = 6;

impl Menu {
    pub fn new(
        windows: Vec<(String, WindowId)>,
        (x, y): (i32, i32),
        screen: Rect,
        scale: i32,
    ) -> Self {
        let mut items = Vec::from([
            Some(("Open Controls".into(), Choice::Start("gallery"))),
            Some(("Open Sketch".into(), Choice::Start("sketch"))),
            None,
        ]);
        if !windows.is_empty() {
            items.extend(
                windows
                    .into_iter()
                    .map(|(title, id)| Some((alloc::format!("Go to {title}"), Choice::Show(id)))),
            );
            items.push(None);
        }
        items.push(Some(("Back to the terminal".into(), Choice::Leave)));
        let height: i32 = items.iter().map(|item| if item.is_some() { ITEM } else { GAP }).sum();
        let (width, height) = (WIDTH * scale, (height + 2 * PADDING) * scale);
        let area = Rect::new(
            x.min(screen.right() - width - 8 * scale),
            y.min(screen.bottom() - height - 8 * scale).max(screen.y),
            width,
            height,
        );
        Self { area, items, chosen: None, scale }
    }

    fn places(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        let s = self.scale;
        let mut y = self.area.y + PADDING * s;
        self.items.iter().enumerate().map(move |(index, item)| {
            let height = if item.is_some() { ITEM * s } else { GAP * s };
            y += height;
            let place = Rect::new(
                self.area.x + PADDING * s,
                y - height,
                self.area.width - 2 * PADDING * s,
                height,
            );
            (index, place)
        })
    }

    /// Follows the mouse. Returns whether another item is chosen now.
    pub fn motion(&mut self, x: i32, y: i32) -> bool {
        let new = self
            .places()
            .find(|(index, place)| self.items[*index].is_some() && place.contains(x, y))
            .map(|(index, _)| index);
        core::mem::replace(&mut self.chosen, new) != new
    }

    /// Goes to the next item that can be chosen, or the one before.
    pub fn step(&mut self, back: bool) {
        let count = self.items.len();
        let mut index = self.chosen.unwrap_or(if back { 0 } else { count - 1 });
        loop {
            index = if back { index + count - 1 } else { index + 1 } % count;
            if self.items[index].is_some() {
                break;
            }
        }
        self.chosen = Some(index);
    }

    pub fn choice(&self) -> Option<Choice> {
        self.items.get(self.chosen?)?.as_ref().map(|(_, choice)| *choice)
    }

    pub fn draw(&self, surface: &mut Surface, fonts: &mut Fonts, shadow: &Shadow) {
        let s = self.scale;
        let radius = 8 * s;
        shadow.draw(surface, self.area.moved(0, 4 * s), self.area.inset(radius));
        surface.rounded(self.area, radius, palette::GRAPHITE);
        surface.outline(self.area, radius, s, Color(0x34_34_38));
        let size = 14 * s as u16;
        for (index, place) in self.places() {
            match &self.items[index] {
                Some((name, _)) => {
                    if self.chosen == Some(index) {
                        surface.rounded(place, 5 * s, palette::SURFACE_GREY);
                    }
                    let room = place.width - 20 * s;
                    let end = fonts.regular.fit(name, size, room);
                    let at = (place.x + 10 * s, place.y + 21 * s);
                    let color = palette::PLATINUM_WHITE;
                    surface.write((&mut fonts.regular, size), at, color, &name[..end]);
                }
                None => {
                    let line = Rect::new(place.x, place.y + 4 * s, place.width, s);
                    surface.fill(line, palette::SURFACE_GREY);
                }
            }
        }
    }
}
