//! The panel above the clock: date, status and messages.

use alloc::string::String;
use alloc::vec::Vec;

use luxe_graphics::{Rect, Shadow, Surface, palette};
use luxe_ui::design::{self, space};
use luxe_ui::{Fonts, Weight};

use luxe_sdk::power::{Battery, State};
use luxe_sdk::sound::Volume;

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

/// The icon for the state of the sound.
pub fn sound(volume: Option<Volume>) -> &'static str {
    match volume {
        Some(Volume { is_muted: false, level: 1.. }) => "line-sound",
        _ => "line-no-sound",
    }
}

/// The icon of a battery, filled as far as the battery is.
pub fn draw_battery(
    surface: &mut Surface,
    icons: &mut Icons,
    battery: Battery,
    place: Rect,
    (u, opacity): (Units, u8),
) {
    let size = u.px(32);
    let is_charging = battery.state == State::Charging;
    let icon = if is_charging { "line-charging" } else { "line-battery" };
    icons.draw(surface, icon, place, size, opacity);
    let Some(percent) = battery.percent.filter(|_| !is_charging) else { return };
    // The room inside of the line, in 256 parts of the icon.
    let part = |value: i32| (value * size + 128) / 256;
    let (left, top) = (place.x + (place.width - size) / 2, place.y + (place.height - size) / 2);
    let width = part(134) * i32::from(percent) / 100;
    let inside = Rect::new(left + part(50), top + part(102), width.max(u.scale), part(52));
    let color = if percent <= LOW { palette::ACCENT_PINK } else { palette::PLATINUM_WHITE };
    surface.glow(inside, part(10).min(inside.width / 2), color, opacity);
}

/// Title and explanation for the state of the battery.
pub fn battery(battery: Battery) -> (String, String) {
    let title = match battery.percent {
        Some(percent) => alloc::format!("Battery {percent}%"),
        None => "Battery".into(),
    };
    let until = battery.minutes.map(|m| alloc::format!("{}:{:02} h", m / 60, m % 60));
    let text = match (battery.state, until) {
        (State::Charging, Some(until)) => alloc::format!("Charging, full in {until}"),
        (State::Charging, None) => "Charging".into(),
        (State::Discharging, Some(until)) => alloc::format!("Lasts for {until}"),
        (State::Discharging, None) => "In use".into(),
        (State::Resting, _) => "Plugged in".into(),
    };
    (title, text)
}

/// Percent from which a battery needs attention.
pub const LOW: u8 = 10;

/// Older messages are forgotten.
pub const MOST_NOTES: usize = 5;

pub struct Status {
    pub area: Rect,
    /// Turns sound off and on.
    pub speaker: Rect,
    /// The line that shows and changes the volume.
    slider: Rect,
    /// Rows above the messages.
    rows: i32,
    units: Units,
}

const ROW: i32 = 68;

impl Status {
    pub fn new(taskbar: Rect, units: Units, notes: usize, has_battery: bool) -> Self {
        let px = |size| units.px(size);
        let rows = 2 + i32::from(has_battery);
        let height = px(60 + rows * ROW + 60 + ROW * notes.max(1) as i32 + 24);
        let width = px(420).max(320 * units.scale);
        let area =
            Rect::new(taskbar.right() - px(8) - width, taskbar.y - px(16) - height, width, height);
        let pad = px(space::LARGE + 4);
        let y = area.y + px(16 + 44 + ROW);
        let (x, width) = (area.x + pad, area.width - 2 * pad);
        let speaker = Rect::new(x - px(8), y + px(6), px(46), px(46));
        let slider = Rect::new(x + px(46), y + px(38), width - px(46), px(6));
        Self { area, speaker, slider, rows, units }
    }

    /// Whether a point is close enough to the slider to take it.
    pub fn is_on_slider(&self, x: i32, y: i32) -> bool {
        self.slider.inset(-self.units.px(12)).contains(x, y)
    }

    /// The volume that belongs to a place on the slider.
    pub fn level_at(&self, x: i32) -> u8 {
        let width = self.slider.width.max(1);
        let from_left = (x - self.slider.x).clamp(0, width);
        ((from_left * 100 + width / 2) / width) as u8
    }

    pub fn draw(
        &self,
        surface: &mut Surface,
        (date, notes, online, volume, power): (
            &str,
            &Vec<Note>,
            Option<&luxe_web::Status>,
            Option<Volume>,
            Option<Battery>,
        ),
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
            if let Some(icon) = icon.filter(|icon| !icon.is_empty()) {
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
        let icon = Some(sound(volume));
        match volume {
            None => row(y + u.px(ROW), icon, "No sound", "No sound card that Luxe OS knows", ""),
            Some(Volume { is_muted: true, .. }) => row(y + u.px(ROW), icon, "Sound is off", "", ""),
            Some(Volume { level, .. }) => {
                row(y + u.px(ROW), icon, "Volume", "", &alloc::format!("{level}%"));
            }
        }
        let battery_row = Rect::new(x, y + 2 * u.px(ROW), u.px(30), u.px(ROW - 8));
        if let Some(battery) = power {
            let (title, text) = self::battery(battery);
            // Its icon is drawn below.
            row(battery_row.y, Some(""), &title, &text, "");
        }
        y += self.rows * u.px(ROW) + u.px(4);
        let top = y;
        y += u.px(12);
        if notes.is_empty() {
            row(y + u.px(40), None, "Nothing new", "Messages from programs appear here", "");
        }
        for (index, note) in notes.iter().rev().enumerate() {
            let y = y + u.px(40 + ROW * index as i32);
            row(y, None, &note.title, &note.text, &note.time);
        }
        if let Some(battery) = power {
            draw_battery(surface, icons, battery, battery_row, (u, 220));
        }
        if let Some(Volume { level, is_muted }) = volume {
            let (track, round) = (self.slider, self.slider.height / 2);
            surface.glow(track, round, white, 60);
            let width = track.width * i32::from(level) / 100;
            let color = if is_muted { quiet } else { palette::ELECTRIC_PURPLE };
            surface.rounded(Rect { width: width.max(track.height), ..track }, round, color);
            let size = u.px(18);
            let (x, y) = (track.x + width - size / 2, track.y + round - size / 2);
            let knob = Rect::new(x.clamp(track.x, track.right() - size), y, size, size);
            surface.rounded(knob, size / 2, white);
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
