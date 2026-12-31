//! The floating taskbar.

use alloc::vec::Vec;

use luxe_graphics::{Rect, Surface, palette};
use luxe_programs::settings::App;
use luxe_sdk::power::Battery;
use luxe_ui::design::{self, HOVER, SELECTED};
use luxe_ui::{Fonts, Weight};

use crate::look::{Glazing, Icons, Units, Wallpaper};
use crate::status;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Start,
    Search,
    /// Index in the list of programs.
    App(usize),
    Network,
    Sound,
    /// Only with a battery.
    Battery,
    Clock,
}

pub struct Taskbar {
    pub area: Rect,
    items: Vec<(Item, Rect)>,
    separators: [Rect; 2],
    pub hovered: Option<Item>,
    units: Units,
}

/// What the taskbar shows apart from its own state.
pub struct Contents<'a> {
    pub apps: &'a [App],
    /// For every program: whether it has windows, and whether one is active.
    pub states: &'a [(bool, bool)],
    pub clock: &'a str,
    pub start_is_open: bool,
    pub panel_is_open: bool,
    /// The icon that shows its state.
    pub network: &'static str,
    pub sound: &'static str,
    pub battery: Option<Battery>,
    /// Something happened that nobody has seen yet.
    pub has_news: bool,
}

/// Width of the clock, for the longest time.
const CLOCK: i32 = 96;

impl Taskbar {
    pub fn new(screen: Rect, units: Units, apps: &[usize], has_battery: bool) -> Self {
        let px = |size| units.px(size);
        let (margin, height) = (px(16), px(76));
        let area = Rect::new(
            screen.x + margin,
            screen.bottom() - margin - height,
            screen.width - 2 * margin,
            height,
        );
        let place =
            |x: i32, width: i32| Rect::new(x, area.y + (height - px(60)) / 2, width, px(60));
        let mut items = Vec::new();
        let left = area.x + px(26);
        items.push((Item::Start, place(left, px(64))));
        items.push((Item::Search, place(left + px(90), px(56))));
        // The middle does not depend on both sides.
        let step = px(72);
        let first = area.x + (area.width - step * apps.len() as i32) / 2;
        for (place_index, &index) in apps.iter().enumerate() {
            let x = first + step * place_index as i32 + (step - px(62)) / 2;
            items.push((Item::App(index), place(x, px(62))));
        }
        let clock = area.right() - px(24) - px(CLOCK);
        items.push((Item::Clock, place(clock, px(CLOCK))));
        items.push((Item::Sound, place(clock - px(66), px(48))));
        items.push((Item::Network, place(clock - px(120), px(48))));
        if has_battery {
            items.push((Item::Battery, place(clock - px(174), px(48))));
        }
        let line = |x: i32, height: i32| {
            Rect::new(x, area.y + (area.height - height) / 2, units.scale, height)
        };
        let separators = [line(left + px(76), px(42)), line(clock - px(8), px(30))];
        Self { area, items, separators, hovered: None, units }
    }

    pub fn at(&self, x: i32, y: i32) -> Option<Item> {
        self.items.iter().find(|(_, place)| place.contains(x, y)).map(|(item, _)| *item)
    }

    pub fn place(&self, item: Item) -> Rect {
        self.items.iter().find(|(there, _)| *there == item).map_or(self.area, |(_, place)| *place)
    }

    pub fn draw(
        &self,
        surface: &mut Surface,
        contents: &Contents,
        fonts: &mut Fonts,
        icons: &mut Icons,
        (glazing, wallpaper): (&Glazing, &Wallpaper),
    ) {
        let (u, s) = (self.units, self.units.scale);
        let glass = design::panel(self.area.height / 2, s);
        glass.draw(surface, self.area, glazing.behind(self.area, wallpaper));
        for line in self.separators {
            surface.tint(line, palette::PLATINUM_WHITE, 70);
        }
        for &(item, place) in &self.items {
            if place.intersect(surface.clip()).is_empty() {
                continue;
            }
            let (is_open, is_active) = match item {
                Item::App(index) => contents.states.get(index).copied().unwrap_or_default(),
                Item::Start => (false, contents.start_is_open),
                Item::Clock => (false, contents.panel_is_open),
                _ => (false, false),
            };
            let strength = match (is_active, self.hovered == Some(item)) {
                (true, _) => SELECTED,
                (false, true) => HOVER,
                (false, false) => 0,
            };
            if strength > 0 {
                design::highlight(surface, place, u.px(16), strength);
                if is_active {
                    surface.ring(place, u.px(16), s, palette::PLATINUM_WHITE, 60);
                }
            }
            match item {
                Item::Start => icons.draw(surface, "logo", place, u.px(52), 255),
                Item::Search => icons.draw(surface, "line-search", place, u.px(30), 240),
                Item::App(index) => {
                    let Some(app) = contents.apps.get(index) else { continue };
                    icons.draw(surface, &app.icon, place, u.px(48), 255);
                    if is_open {
                        let dot = u.px(6).max(4);
                        let (x, y) = (place.x + (place.width - dot) / 2, place.bottom() - dot / 3);
                        surface.rounded(
                            Rect::new(x, y, dot, dot),
                            dot / 2,
                            palette::PLATINUM_WHITE,
                        );
                    }
                }
                Item::Network => icons.draw(surface, contents.network, place, u.px(30), 210),
                Item::Sound => {
                    let opacity = if contents.sound == "line-sound" { 210 } else { 150 };
                    icons.draw(surface, contents.sound, place, u.px(30), opacity);
                }
                Item::Battery => {
                    if let Some(battery) = contents.battery {
                        status::draw_battery(surface, icons, battery, place, (u, 210));
                    }
                }
                Item::Clock => {
                    let font = (Weight::Medium, u.text(18));
                    let color = palette::PLATINUM_WHITE;
                    design::centered(surface, fonts, place, font, color, contents.clock);
                    if contents.has_news {
                        let dot = u.px(8);
                        let (x, y) = (place.right() - dot, place.y + u.px(12));
                        surface.rounded(Rect::new(x, y, dot, dot), dot / 2, palette::ACCENT_PINK);
                    }
                }
            }
        }
    }
}
