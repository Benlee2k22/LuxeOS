//! Small menus that open at the mouse.

use alloc::string::String;
use alloc::vec::Vec;

use luxe_graphics::{Rect, Shadow, Surface, palette};
use luxe_ui::design::{self, SELECTED, radius};
use luxe_ui::{Fonts, Weight};
use luxe_window_manager::WindowId;

use crate::look::{Glazing, Units, Wallpaper};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Opens a program with arguments.
    Start(String, String),
    /// Opens what a shortcut on the desktop stands for.
    OpenShortcut(usize),
    RemoveShortcut(usize),
    /// Puts the usual shortcuts back in their places.
    ArrangeShortcuts,
    EmptyBin,
    Show(WindowId),
    Close(WindowId),
    Lock,
    Screenshot,
    /// Goes back to the terminal without a desktop.
    Leave,
    Sleep,
    Restart,
    ShutDown,
}

pub struct Menu {
    pub area: Rect,
    /// `None` is a line between groups.
    items: Vec<Option<(String, Choice)>>,
    pub chosen: Option<usize>,
    units: Units,
}

const WIDTH: i32 = 236;
const ITEM: i32 = 38;
const GAP: i32 = 11;
const PADDING: i32 = 8;

impl Menu {
    /// Opens as near to a point as the screen allows.
    pub fn new(
        items: Vec<Option<(String, Choice)>>,
        (x, y): (i32, i32),
        screen: Rect,
        units: Units,
    ) -> Self {
        let height: i32 =
            items.iter().map(|item| units.px(if item.is_some() { ITEM } else { GAP })).sum::<i32>()
                + 2 * units.px(PADDING);
        let (width, edge) = (units.px(WIDTH).max(200 * units.scale), units.px(8));
        // Upwards if there is not enough room below.
        let y = if y + height > screen.bottom() - edge { y - height } else { y };
        let area = Rect::new(
            x.min(screen.right() - width - edge).max(screen.x + edge),
            y.min(screen.bottom() - height - edge).max(screen.y + edge),
            width,
            height,
        );
        Self { area, items, chosen: None, units }
    }

    fn places(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        let padding = self.units.px(PADDING);
        let mut y = self.area.y + padding;
        self.items.iter().enumerate().map(move |(index, item)| {
            let height = self.units.px(if item.is_some() { ITEM } else { GAP });
            y += height;
            let width = self.area.width - 2 * padding;
            (index, Rect::new(self.area.x + padding, y - height, width, height))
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
        self.items.get(self.chosen?)?.as_ref().map(|(_, choice)| choice.clone())
    }

    pub fn draw(
        &self,
        surface: &mut Surface,
        fonts: &mut Fonts,
        shadow: &Shadow,
        (glazing, wallpaper): (&Glazing, &Wallpaper),
    ) {
        let (u, s) = (self.units, self.units.scale);
        let corner = u.px(radius::MENU);
        shadow.draw(surface, self.area.moved(0, u.px(6)), self.area.inset(corner));
        let glass = design::menu(corner, s);
        glass.draw(surface, self.area, glazing.behind(self.area, wallpaper));
        for (index, place) in self.places() {
            let Some((name, _)) = &self.items[index] else {
                let line =
                    Rect::new(place.x + s, place.y + place.height / 2, place.width - 2 * s, s);
                surface.tint(line, palette::PLATINUM_WHITE, 36);
                continue;
            };
            if self.chosen == Some(index) {
                design::highlight(surface, place, u.px(10), SELECTED);
            }
            let text = Rect::new(place.x + u.px(14), place.y, place.width - u.px(28), place.height);
            let font = (Weight::Regular, u.text(15));
            design::label(surface, fonts, text, font, palette::PLATINUM_WHITE, name);
        }
    }
}
