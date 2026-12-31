//! The Start menu.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use luxe_graphics::{Color, Rect, Shadow, Surface, palette};
use luxe_programs::settings::{App, ago, file_icon, recent};
use luxe_ui::design::{self, HOVER, SELECTED, radius, space};
use luxe_ui::{Fonts, Weight};

use crate::look::{Glazing, Icons, Units, Wallpaper};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Search,
    App(usize),
    /// A file to open.
    File(String),
    /// Shows all programs, or goes back.
    AllApps,
    Lock,
    Power,
}

pub struct Start {
    pub area: Rect,
    units: Units,
    apps: Vec<App>,
    recent: Vec<(u64, String)>,
    /// Names of files, for searching. Collected with the first letter.
    files: Option<Vec<String>>,
    query: String,
    shows_all: bool,
    /// The first program in the list of all.
    first: usize,
    hits: Vec<(Hit, Rect)>,
    pub hovered: Option<usize>,
    name: String,
}

/// Only this many files are searched, so that typing stays quick.
const MOST_FILES: usize = 3000;
/// Programs on the first page.
const PINNED: usize = 8;

/// Nobody looks for the files of programs.
fn is_hidden(folder: &str) -> bool {
    ["/system", "/programs", "/settings/programs"].iter().any(|place| folder.starts_with(place))
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Start {
    pub fn new(taskbar: Rect, screen: Rect, units: Units, apps: Vec<App>, name: String) -> Self {
        let px = |size| units.px(size);
        let height = px(690).min(taskbar.y - screen.y - 2 * px(16));
        let width = px(600).max(440 * units.scale).min(screen.width - 2 * px(16));
        // Next to the icons on the desktop, if there is room.
        let x = (taskbar.x + px(120)).min(screen.right() - width - px(16));
        let area = Rect::new(x, taskbar.y - px(16) - height, width, height);
        let mut start = Self {
            area,
            units,
            apps,
            recent: recent(),
            files: None,
            query: String::new(),
            shows_all: false,
            first: 0,
            hits: Vec::new(),
            hovered: None,
            name,
        };
        start.arrange();
        start
    }

    fn inside(&self) -> Rect {
        self.area.inset(self.units.px(space::PANEL))
    }

    fn search_place(&self) -> Rect {
        Rect { height: self.units.px(52), ..self.inside() }
    }

    fn footer(&self) -> Rect {
        let (inside, height) = (self.inside(), self.units.px(52));
        Rect::new(inside.x, inside.bottom() - height + self.units.px(8), inside.width, height)
    }

    /// Top of the heading, the grid and the recent files.
    fn sections(&self) -> (i32, i32, i32) {
        let u = self.units;
        let heading = self.search_place().bottom() + u.px(24);
        let grid = heading + u.px(44);
        let rows = (self.apps.len().min(PINNED).div_ceil(4) as i32).max(1);
        (heading, grid, grid + rows * u.px(118) + u.px(16))
    }

    fn is_searching(&self) -> bool {
        !self.query.is_empty()
    }

    /// Finds a place for everything that can be clicked.
    fn arrange(&mut self) {
        let u = self.units;
        let inside = self.inside();
        let mut hits = Vec::from([(Hit::Search, self.search_place())]);
        let footer = self.footer();
        let side = footer.height;
        let line =
            |y: i32, height: i32| Rect::new(inside.x - u.px(8), y, inside.width + u.px(16), height);
        let (heading, grid, below) = self.sections();
        if self.is_searching() {
            let height = u.px(52);
            let mut y = heading;
            for hit in self.results() {
                if y + height > footer.y - u.px(16) {
                    break;
                }
                hits.push((hit, line(y, height)));
                y += height;
            }
        } else {
            if self.shows_all {
                let height = u.px(56);
                for index in 0..self.visible().min(self.apps.len()) {
                    let y = grid + index as i32 * height;
                    hits.push((Hit::App(self.first + index), line(y, height)));
                }
            } else {
                let width = inside.width / 4;
                for index in 0..self.apps.len().min(PINNED) as i32 {
                    let (column, row) = (index % 4, index / 4);
                    let height = u.px(118);
                    let place = Rect::new(
                        inside.x + column * width + u.px(4),
                        grid + row * height,
                        width - u.px(8),
                        height - u.px(6),
                    );
                    hits.push((Hit::App(index as usize), place));
                }
                let height = u.px(54);
                let mut y = below + u.px(20) + u.px(38);
                for (_, path) in &self.recent {
                    if y + height > footer.y - u.px(18) {
                        break;
                    }
                    hits.push((Hit::File(path.clone()), line(y, height)));
                    y += height;
                }
            }
        }
        if !self.is_searching() {
            let button = u.px(100);
            let place = Rect::new(inside.right() - button, heading - u.px(4), button, u.px(34));
            hits.push((Hit::AllApps, place));
        }
        let right = footer.right() + u.px(8);
        hits.push((Hit::Lock, Rect::new(right - 2 * side - u.px(6), footer.y, side, side)));
        hits.push((Hit::Power, Rect::new(right - side, footer.y, side, side)));
        self.hits = hits;
        self.hovered = None;
    }

    /// How many programs there is room for in the list of all.
    fn visible(&self) -> usize {
        let room = self.footer().y - self.units.px(16) - self.sections().1;
        (room / self.units.px(56)).max(1) as usize
    }

    /// Moves the list of all programs.
    pub fn scroll(&mut self, by: i32) {
        if self.shows_all && !self.is_searching() {
            let last = self.apps.len().saturating_sub(self.visible());
            self.first = self.first.saturating_add_signed(by as isize).min(last);
            self.arrange();
        }
    }

    fn results(&mut self) -> Vec<Hit> {
        let wanted = self.query.to_lowercase();
        let fits = |name: &str| name.to_lowercase().contains(&wanted);
        let mut found: Vec<Hit> = (0..self.apps.len())
            .filter(|&index| fits(&self.apps[index].name))
            .map(Hit::App)
            .collect();
        let files = self.files.get_or_insert_with(|| {
            let mut files = Vec::new();
            // The walk stops early if there are very many.
            let _ = luxe_programs::walk("/", &mut |folder, name, info| {
                if !info.is_folder() && !is_hidden(folder) {
                    files.push(luxe_programs::child(folder, name));
                }
                let is_full = files.len() >= MOST_FILES;
                if is_full { Err(luxe_sdk::Error::TooLarge) } else { Ok(()) }
            });
            files
        });
        found.extend(files.iter().filter(|p| fits(file_name(p))).map(|p| Hit::File(p.clone())));
        found
    }

    /// Follows the mouse. Returns whether something else is under it now.
    pub fn motion(&mut self, x: i32, y: i32) -> bool {
        let new = self.hits.iter().position(|(_, place)| place.contains(x, y));
        core::mem::replace(&mut self.hovered, new) != new
    }

    pub fn hit(&self) -> Option<&Hit> {
        self.hits.get(self.hovered?).map(|(hit, _)| hit)
    }

    pub fn program(&self, index: usize) -> Option<&str> {
        self.apps.get(index).map(|app| app.program.as_str())
    }

    pub fn place_of(&self, hit: &Hit) -> Option<Rect> {
        self.hits.iter().find(|(there, _)| there == hit).map(|(_, place)| *place)
    }

    pub fn show_all(&mut self) {
        self.shows_all = !self.shows_all;
        self.first = 0;
        self.arrange();
    }

    pub fn push(&mut self, c: char) {
        if self.query.chars().count() < 60 && !(self.query.is_empty() && c == ' ') {
            self.query.push(c);
            self.arrange();
            // Enter opens the first result.
            self.hovered = (self.hits.len() > 3).then_some(1);
        }
    }

    pub fn backspace(&mut self) {
        self.query.pop();
        self.arrange();
        self.hovered = (self.is_searching() && self.hits.len() > 3).then_some(1);
    }

    pub fn step(&mut self, by: isize) {
        let count = self.hits.len();
        let new = match self.hovered {
            Some(index) => (index + count).wrapping_add_signed(by) % count,
            None if by > 0 => 1.min(count - 1),
            None => count - 1,
        };
        // The list of all programs moves along at its ends.
        let app = |index: usize| match self.hits.get(index) {
            Some((Hit::App(app), _)) => Some(*app),
            _ => None,
        };
        let old = self.hovered.and_then(app);
        let next = old.and_then(|old| old.checked_add_signed(by));
        if self.shows_all
            && !self.is_searching()
            && app(new).is_none()
            && let Some(next) = next.filter(|&next| next < self.apps.len())
        {
            self.scroll(by as i32);
            self.hovered = self.hits.iter().position(|(hit, _)| *hit == Hit::App(next));
            return;
        }
        self.hovered = Some(new);
    }

    pub fn draw(
        &self,
        surface: &mut Surface,
        fonts: &mut Fonts,
        icons: &mut Icons,
        shadow: &Shadow,
        (glazing, wallpaper): (&Glazing, &Wallpaper),
    ) {
        let (u, s) = (self.units, self.units.scale);
        let corner = u.px(radius::PANEL);
        shadow.draw(surface, self.area.moved(0, u.px(8)), self.area.inset(corner));
        let glass = design::panel(corner, s);
        glass.draw(surface, self.area, glazing.behind(self.area, wallpaper));
        let (white, quiet) = (palette::PLATINUM_WHITE, palette::SECONDARY_TEXT);
        let inside = self.inside();

        // The search field.
        let field = self.search_place();
        surface.glow(field, field.height / 2, white, 16);
        let edge = if self.is_searching() { palette::SOFT_PURPLE } else { white };
        surface.ring(field, field.height / 2, s, edge, if self.is_searching() { 200 } else { 70 });
        let square = Rect { width: field.height, ..field }.moved(u.px(8), 0);
        icons.draw(surface, "line-search", square, u.px(26), 240);
        let x = field.x + u.px(66);
        let text = Rect { x, width: field.right() - x - u.px(20), ..field };
        let font = (Weight::Regular, u.text(18));
        if self.is_searching() {
            design::label(surface, fonts, text, font, white, &self.query);
            let end = x + fonts.regular.measure(&self.query, font.1).min(text.width);
            let caret = Rect::new(end + 2 * s, field.y + u.px(15), 2 * s, field.height - u.px(30));
            surface.fill(caret, palette::SOFT_PURPLE);
        } else {
            design::label(surface, fonts, text, font, Color(0xe4_e1_ee), "Search apps and files");
        }

        let (heading, _, below) = self.sections();
        let title = |y: i32| Rect::new(inside.x + u.px(2), y, inside.width / 2, u.px(28));
        let bold = (Weight::Semibold, u.text(21));
        let separator = |surface: &mut Surface, y: i32| {
            surface.tint(Rect::new(inside.x, y, inside.width, s), white, 56);
        };
        if !self.is_searching() {
            let name = if self.shows_all { "All apps" } else { "Pinned" };
            design::label(surface, fonts, title(heading), bold, white, name);
            if !self.shows_all {
                separator(surface, below);
                design::label(surface, fonts, title(below + u.px(20)), bold, white, "Recent");
                if self.recent.is_empty() {
                    let place = title(below + u.px(62));
                    let place = Rect { width: inside.width, ..place };
                    let font = (Weight::Regular, u.text(16));
                    let text = "Files that you open appear here";
                    design::label(surface, fonts, place, font, quiet, text);
                }
            }
        } else if self.hits.len() == 3 {
            let place = Rect { width: inside.width, ..title(heading) };
            let font = (Weight::Regular, u.text(16));
            design::label(surface, fonts, place, font, quiet, "Nothing fits");
        }

        if self.shows_all && !self.is_searching() {
            let (visible, top) = (self.visible() as i32, self.sections().1);
            let bar = Rect::new(inside.right() + u.px(14), top, u.px(5), visible * u.px(56));
            let handle = design::scrollbar(bar, visible, self.apps.len() as i32, self.first as i32);
            if let Some(handle) = handle {
                surface.glow(handle, handle.width / 2, white, 90);
            }
        }

        for (index, (hit, place)) in self.hits.iter().enumerate() {
            let place = *place;
            if place.intersect(surface.clip()).is_empty() || *hit == Hit::Search {
                continue;
            }
            if self.hovered == Some(index) {
                let strength = if self.is_searching() { SELECTED } else { HOVER };
                design::highlight(surface, place, u.px(14), strength);
            }
            let is_row = self.is_searching() || self.shows_all;
            let normal = (Weight::Regular, u.text(17));
            let row = |indent: i32, right: i32| {
                let x = place.x + u.px(indent);
                Rect { x, width: place.right() - u.px(right) - x, ..place }
            };
            match hit {
                Hit::Search => {}
                Hit::App(app) if is_row => {
                    let icon = Rect { width: u.px(56), ..place };
                    icons.draw(surface, &self.apps[*app].icon, icon, u.px(36), 255);
                    design::label(surface, fonts, row(68, 8), normal, white, &self.apps[*app].name);
                }
                Hit::App(app) => {
                    let icon = Rect { height: u.px(80), ..place };
                    icons.draw(surface, &self.apps[*app].icon, icon, u.px(58), 255);
                    let label = Rect::new(place.x, place.y + u.px(76), place.width, u.px(24));
                    let font = (Weight::Regular, u.text(16));
                    design::centered(surface, fonts, label, font, white, &self.apps[*app].name);
                }
                Hit::File(path) => {
                    let icon = Rect { width: u.px(56), ..place }.moved(u.px(4), 0);
                    icons.draw(surface, file_icon(path), icon, u.px(38), 255);
                    design::label(surface, fonts, row(68, 130), normal, white, file_name(path));
                    let time = self.recent.iter().find(|(_, other)| other == path);
                    if let Some((time, _)) = time {
                        let text = ago(*time);
                        let font = (Weight::Regular, u.text(15));
                        let width = fonts.regular.measure(&text, font.1);
                        let x = place.right() - u.px(12) - width;
                        let at = Rect { x, width, ..place };
                        design::label(surface, fonts, at, font, quiet, &text);
                    }
                }
                Hit::AllApps => {
                    let font = (Weight::Medium, u.text(16));
                    let text = if self.shows_all { "Back" } else { "All apps  ›" };
                    design::centered(surface, fonts, place, font, white, text);
                }
                Hit::Lock => icons.draw(surface, "line-lock", place, u.px(28), 240),
                Hit::Power => icons.draw(surface, "line-power", place, u.px(30), 240),
            }
        }

        // The person.
        let footer = self.footer();
        separator(surface, footer.y - u.px(12));
        let size = u.px(48);
        let circle = Rect::new(footer.x, footer.y + (footer.height - size) / 2, size, size);
        surface.rounded(circle, size / 2, palette::SOFT_PURPLE);
        let letter = self.name.chars().next().map_or('U', |c| c.to_ascii_uppercase());
        let font = (Weight::Semibold, u.text(21));
        design::centered(surface, fonts, circle, font, white, &format!("{letter}"));
        let name = Rect { x: footer.x + u.px(66), width: footer.width / 2, ..footer };
        design::label(surface, fonts, name, (Weight::Regular, u.text(18)), white, &self.name);
    }
}
