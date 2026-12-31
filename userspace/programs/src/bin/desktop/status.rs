//! The panel above the clock: date, status and messages.

use alloc::string::String;
use alloc::vec::Vec;

use luxe_graphics::{Rect, Shadow, Surface, palette};
use luxe_ui::design::{self, space};
use luxe_ui::{Fonts, Weight};

use crate::look::{Glazing, Icons, Units, Wallpaper};

/// Something that a person should know about.
pub struct Note {
    pub title: String,
    pub text: String,
    /// The time of day.
    pub time: String,
}

/// Icon, title and explanation for the state of the network.
pub fn network(status: Option<&luxe_web::Status>) -> (&'static str, &'static str, String) {
    let (icon, title, text) = match status {
        None => ("line-no-network", "No network", "No network card that Luxe OS knows".into()),
        Some(status) if !status.has_cable => {
            ("line-no-network", "No network", "The cable is not plugged in".into())
        }
        Some(status) => match status.address {
            None => ("line-no-network", "Connecting", "Waiting for an address".into()),
            Some((address, _)) => {
                let address = alloc::format!("Address {}", luxe_web::Shown(address));
                ("line-network", "Connected", address)
            }
        },
    };
    (icon, title, text)
}

/// Older messages are forgotten.
pub const MOST_NOTES: usize = 5;

pub struct Status {
    pub area: Rect,
    units: Units,
}

const ROW: i32 = 68;

impl Status {
    pub fn new(taskbar: Rect, units: Units, notes: usize) -> Self {
        let px = |size| units.px(size);
        let height = px(60 + 2 * ROW + 60 + ROW * notes.max(1) as i32 + 24);
        let width = px(420).max(320 * units.scale);
        let area =
            Rect::new(taskbar.right() - px(8) - width, taskbar.y - px(16) - height, width, height);
        Self { area, units }
    }

    pub fn draw(
        &self,
        surface: &mut Surface,
        (date, notes, online): (&str, &Vec<Note>, Option<&luxe_web::Status>),
        fonts: &mut Fonts,
        icons: &mut Icons,
        shadow: &Shadow,
        (glazing, wallpaper): (&Glazing, &Wallpaper),
    ) {
        let (u, s) = (self.units, self.units.scale);
        let corner = u.px(28);
        shadow.draw(surface, self.area.moved(0, u.px(8)), self.area.inset(corner));
        let glass = design::panel(corner, s);
        glass.draw(surface, self.area, glazing.behind(self.area, wallpaper));
        let (white, quiet) = (palette::PLATINUM_WHITE, palette::SECONDARY_TEXT);
        let pad = u.px(space::LARGE + 4);
        let (x, width) = (self.area.x + pad, self.area.width - 2 * pad);
        let bold = (Weight::Semibold, u.text(18));
        let mut y = self.area.y + u.px(16);
        design::label(surface, fonts, Rect::new(x, y, width, u.px(36)), bold, white, date);
        y += u.px(44);
        let mut row = |y: i32, icon: Option<&str>, title: &str, text: &str, time: &str| {
            let indent = if icon.is_some() { u.px(46) } else { 0 };
            if let Some(icon) = icon {
                let place = Rect::new(x, y, u.px(30), u.px(ROW - 8));
                icons.draw(surface, icon, place, u.px(28), 220);
            }
            let line = |down: i32| Rect::new(x + indent, y + u.px(down), width - indent, u.px(24));
            design::label(surface, fonts, line(7), (Weight::Medium, u.text(15)), white, title);
            design::label(surface, fonts, line(30), (Weight::Regular, u.text(14)), quiet, text);
            let size = u.text(13);
            let wide = fonts.regular.measure(time, size);
            let place = Rect { x: x + width - wide, width: wide, ..line(7) };
            design::label(surface, fonts, place, (Weight::Regular, size), quiet, time);
        };
        let (icon, title, text) = network(online);
        row(y, Some(icon), title, &text, "");
        row(
            y + u.px(ROW),
            Some("line-no-sound"),
            "No sound",
            "Luxe OS has no sound driver yet",
            "",
        );
        y += 2 * u.px(ROW) + u.px(4);
        let top = y;
        y += u.px(12);
        if notes.is_empty() {
            row(y + u.px(40), None, "Nothing new", "Messages from programs appear here", "");
        }
        for (index, note) in notes.iter().rev().enumerate() {
            let y = y + u.px(40 + ROW * index as i32);
            row(y, None, &note.title, &note.text, &note.time);
        }
        surface.tint(Rect::new(x, top, width, s), white, 50);
        design::label(
            surface,
            fonts,
            Rect::new(x, y, width, u.px(36)),
            bold,
            white,
            "Notifications",
        );
    }
}
