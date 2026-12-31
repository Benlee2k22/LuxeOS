//! Icons on the desktop.

use alloc::format;
use alloc::string::String;

use luxe_graphics::{Rect, Surface, palette};
use luxe_programs::settings::{App, Shortcut, file_icon};
use luxe_ui::design::{self, HOVER, SELECTED};
use luxe_ui::{Fonts, Weight};

use crate::look::{Icons, Units};

/// The grid of the desktop.
pub struct Grid {
    screen: Rect,
    units: Units,
}

const CELL: (i32, i32) = (126, 138);
const MARGIN: i32 = 20;

impl Grid {
    /// `screen` is the part above the taskbar.
    pub fn new(screen: Rect, units: Units) -> Self {
        Self { screen, units }
    }

    fn cell(&self) -> (i32, i32) {
        (self.units.px(CELL.0), self.units.px(CELL.1))
    }

    fn size(&self) -> (i32, i32) {
        let (width, height) = self.cell();
        let margin = self.units.px(MARGIN);
        (
            ((self.screen.width - margin) / width).max(1),
            ((self.screen.height - margin) / height).max(1),
        )
    }

    /// Where a cell is. Cells of a larger screen end up at the edge.
    pub fn place(&self, (column, row): (i32, i32)) -> Rect {
        let (width, height) = self.cell();
        let (columns, rows) = self.size();
        let margin = self.units.px(MARGIN);
        Rect::new(
            self.screen.x + margin + column.min(columns - 1) * width,
            self.screen.y + margin + row.min(rows - 1) * height,
            width - self.units.px(6),
            height - self.units.px(6),
        )
    }

    /// The cell that is nearest to a point.
    pub fn nearest(&self, x: i32, y: i32) -> (i32, i32) {
        let (width, height) = self.cell();
        let (columns, rows) = self.size();
        let margin = self.units.px(MARGIN);
        (
            ((x - self.screen.x - margin) / width).clamp(0, columns - 1),
            ((y - self.screen.y - margin) / height).clamp(0, rows - 1),
        )
    }

    /// A free cell, starting with the wanted one.
    pub fn free(&self, wanted: (i32, i32), taken: impl Fn((i32, i32)) -> bool) -> (i32, i32) {
        let (columns, rows) = self.size();
        let all = (0..columns).flat_map(|column| (0..rows).map(move |row| (column, row)));
        core::iter::once(wanted).chain(all).find(|&cell| !taken(cell)).unwrap_or(wanted)
    }

    pub fn draw(
        &self,
        surface: &mut Surface,
        (icon, name): (&str, &str),
        place: Rect,
        (hovered, selected, opacity): (bool, bool, u8),
        (fonts, icons): (&mut Fonts, &mut Icons),
    ) {
        if place.intersect(surface.clip()).is_empty() {
            return;
        }
        let u = self.units;
        let white = palette::PLATINUM_WHITE;
        if selected || hovered {
            let strength = if selected { SELECTED } else { HOVER };
            design::highlight(surface, place, u.px(14), strength);
            let edge = if selected { 80 } else { 40 };
            surface.ring(place, u.px(14), u.scale, white, edge);
        }
        let size = u.px(74);
        let square = Rect { height: u.px(94), ..place };
        icons.draw(surface, icon, square, size, opacity);
        let label =
            Rect::new(place.x + u.px(4), place.y + u.px(92), place.width - u.px(8), u.px(28));
        let font = (Weight::Medium, u.text(16));
        // A soft shadow, so that names can be read on every wallpaper.
        for (x, y) in [(0, 2), (1, 1), (-1, 1), (0, 1)] {
            let place = label.moved(x * u.scale, y * u.scale);
            design::centered(surface, fonts, place, font, palette::BACKGROUND_BLACK, name);
        }
        design::centered(surface, fonts, label, font, white, name);
    }
}

/// Icon and name of a shortcut.
pub fn describe(shortcut: &Shortcut, apps: &[App]) -> (String, String) {
    let target = shortcut.target.as_str();
    match target {
        "computer" => ("computer".into(), "This PC".into()),
        "bin" => ("bin".into(), "Bin".into()),
        path if path.starts_with('/') => {
            let is_folder = luxe_sdk::files::info(path).is_ok_and(|info| info.is_folder());
            let name = path.rsplit('/').next().unwrap_or(path);
            (if is_folder { "files" } else { file_icon(name) }.into(), name.into())
        }
        program => match apps.iter().find(|app| app.program == program) {
            Some(app) => (app.icon.clone(), app.name.clone()),
            None => ("file".into(), format!("{program} is missing")),
        },
    }
}

/// The program and its arguments that open a shortcut, unless it is a file.
pub fn command(target: &str) -> Option<(String, String)> {
    Some(match target {
        "computer" => ("files".into(), "computer".into()),
        "bin" => ("files".into(), format!("\"{}\"", luxe_programs::settings::BIN)),
        // The desktop finds the program for files.
        path if path.starts_with('/') => return None,
        program => (program.into(), String::new()),
    })
}
