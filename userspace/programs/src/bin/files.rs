//! Shows folders, the computer and text files, and puts files in the bin.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use luxe_graphics::{Bitmap, Damage, Rect, Surface, palette};
use luxe_programs::settings::{self, BIN, Settings, Shortcut, ago};
use luxe_programs::{child, size};
use luxe_sdk::abi::{Info, Key};
use luxe_sdk::system::{Report, report};
use luxe_sdk::{Error, arguments, files, time};
use luxe_ui::design::{self, HOVER, SELECTED, radius};
use luxe_ui::{Fonts, Weight};
use luxe_window::{Action, Event, Window, load_fonts};

luxe_sdk::program!(main);

const SIDE: i32 = 178;
const BAR: i32 = 56;
const ROW: i32 = 44;
const LINE: i32 = 22;
/// Longer texts are cut.
const LONGEST_TEXT: usize = 512 * 1024;
const DOUBLE_CLICK: u64 = 400_000;

enum Page {
    Computer(Vec<(String, String)>),
    Folder(Vec<(String, Info)>),
    Text(Vec<String>),
    /// Something that cannot be shown, with the reason.
    Problem(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Back,
    Up,
    NewFolder,
    AddToDesktop,
    Delete,
    Side(usize),
    Row(usize),
}

const PLACES: [(&str, &str, &str); 4] = [
    ("This PC", "computer", "computer"),
    ("Files", "files", "/"),
    ("System", "files", "/system"),
    ("Bin", "bin", BIN),
];

struct App {
    fonts: Fonts,
    icons: Vec<(String, i32, Bitmap)>,
    /// A path, or `computer`.
    place: String,
    before: Vec<String>,
    page: Page,
    chosen: Option<usize>,
    hovered: Option<Button>,
    /// First visible row or line, in pixels.
    scrolled: i32,
    message: String,
    /// Deleting for good needs a second click.
    is_sure: bool,
    last_click: (u64, usize),
    size: (i32, i32),
    scale: i32,
}

fn main() {
    if let Err(e) = run() {
        luxe_programs::explain_window_error(e);
    }
}

fn run() -> Result<(), Error> {
    let place = arguments().next().unwrap_or("/".into());
    let mut app = App {
        fonts: load_fonts()?,
        icons: Vec::new(),
        place: String::new(),
        before: Vec::new(),
        page: Page::Problem(String::new()),
        chosen: None,
        hovered: None,
        scrolled: 0,
        message: String::new(),
        is_sure: false,
        last_click: (0, 0),
        size: (0, 0),
        scale: 1,
    };
    app.open(&place);
    let mut window = Window::open("files", &app.title(), (860, 540), (560, 320))?;
    let mut title = app.title();
    loop {
        (app.size, app.scale) = (window.size(), window.scale);
        app.draw(&mut window.surface());
        let mut damage = Damage::new();
        damage.add(Rect::new(0, 0, app.size.0, app.size.1));
        window.present(&damage)?;
        if app.title() != title {
            title = app.title();
            window.set_title(&title)?;
        }
        // Wait for something that makes a difference.
        let mut until = None;
        let mut changed = false;
        while !changed || until.is_some() {
            let Some(event) = window.next_event(until)? else { break };
            (app.size, app.scale) = (window.size(), window.scale);
            let shortcuts = app.message.len();
            changed |= match event {
                Event::Close => return Ok(()),
                Event::Configure { .. } => true,
                Event::Pointer { x, y, action } => app.pointer(x, y, action),
                Event::Key { key, .. } => app.key(key),
                Event::Frame => false,
            };
            if app.message.len() != shortcuts && app.message.ends_with("on the desktop") {
                window.reload_desktop()?;
            }
            if changed {
                until = Some(0);
            }
        }
    }
}

impl App {
    fn title(&self) -> String {
        match self.place.as_str() {
            "computer" => "This PC".into(),
            "/" => "Files".into(),
            path => path.rsplit('/').next().unwrap_or(path).into(),
        }
    }

    fn open(&mut self, place: &str) {
        let place = match place {
            "computer" => place.into(),
            path => match path.trim_end_matches('/') {
                "" => "/".into(),
                path => String::from(path),
            },
        };
        if !self.place.is_empty() && place != self.place {
            self.before.push(core::mem::take(&mut self.place));
        }
        self.place = place;
        self.message.clear();
        self.load();
    }

    /// Reads the current place again.
    fn load(&mut self) {
        (self.chosen, self.scrolled, self.is_sure) = (None, 0, false);
        self.hovered = None;
        if self.place == "computer" {
            let text = report(Report::System).unwrap_or_default();
            let lines = text.lines().filter_map(|line| line.split_once('\t'));
            self.page = Page::Computer(lines.map(|(a, b)| (a.into(), b.into())).collect());
            return;
        }
        self.page = match files::list(&self.place) {
            Ok(mut items) => {
                let key = |(name, info): &(String, Info)| (!info.is_folder(), name.to_lowercase());
                items.sort_by_cached_key(key);
                Page::Folder(items)
            }
            Err(Error::NotFound) if self.place == BIN => Page::Folder(Vec::new()),
            Err(Error::WrongKind) => self.read_text(),
            Err(e) => Page::Problem(format!("Cannot open this place: {e}")),
        };
    }

    fn read_text(&self) -> Page {
        let bytes = match files::info(&self.place) {
            Ok(info) if info.size > LONGEST_TEXT as u64 => {
                return Page::Problem(format!(
                    "This file is too large to show: {}",
                    size(info.size)
                ));
            }
            _ => match files::read(&self.place) {
                Ok(bytes) => bytes,
                Err(e) => return Page::Problem(format!("Cannot open this file: {e}")),
            },
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return Page::Problem("This file is not a text".into());
        };
        if text.contains('\0') {
            return Page::Problem("This file is not a text".into());
        }
        if !self.place.starts_with("/system") {
            settings::remember_recent(&self.place);
        }
        Page::Text(text.lines().map(|line| line.replace('\t', "    ")).collect())
    }

    fn list_area(&self) -> Rect {
        let s = self.scale;
        Rect::new(SIDE * s, BAR * s, self.size.0 - SIDE * s, self.size.1 - (BAR + 34) * s)
    }

    /// Height of everything in the list.
    fn length(&self) -> i32 {
        let s = self.scale;
        match &self.page {
            Page::Computer(lines) => (110 + lines.len() as i32 * 32) * s,
            Page::Folder(items) => (items.len() as i32 * ROW + 16) * s,
            Page::Text(lines) => (lines.len() as i32 * LINE + 40) * s,
            Page::Problem(_) => 0,
        }
    }

    fn scroll(&mut self, by: i32) -> bool {
        let most = (self.length() - self.list_area().height).max(0);
        let new = (self.scrolled + by * self.scale).clamp(0, most);
        core::mem::replace(&mut self.scrolled, new) != new
    }

    fn row_place(&self, index: usize) -> Rect {
        let (s, list) = (self.scale, self.list_area());
        let y = list.y + 8 * s + index as i32 * ROW * s - self.scrolled;
        Rect::new(list.x + 12 * s, y, list.width - 24 * s, ROW * s - 2 * s)
    }

    fn can_change(&self) -> bool {
        matches!(self.page, Page::Folder(_)) && !self.place.starts_with("/system")
    }

    fn buttons(&self) -> Vec<(Button, Rect, String)> {
        let s = self.scale;
        let small = |x: i32| Rect::new(x * s, 11 * s, 34 * s, 34 * s);
        let mut all = Vec::from([
            (Button::Back, small(SIDE + 12), String::new()),
            (Button::Up, small(SIDE + 50), String::new()),
        ]);
        let in_bin = self.place == BIN;
        let mut right = self.size.0 - 14 * s;
        let mut add = |button: Button, text: &str, width: i32| {
            right -= width * s;
            all.push((button, Rect::new(right, 11 * s, width * s, 34 * s), text.into()));
            right -= 8 * s;
        };
        if self.can_change() {
            match (in_bin, self.is_sure, self.chosen) {
                (true, true, _) => add(Button::Delete, "Really delete all?", 144),
                (true, false, _) => add(Button::Delete, "Empty the bin", 118),
                (false, _, Some(_)) => add(Button::Delete, "Move to bin", 106),
                _ => {}
            }
            if !in_bin {
                add(Button::NewFolder, "New folder", 98);
            }
        }
        if self.chosen.is_some() && !in_bin {
            add(Button::AddToDesktop, "Add to desktop", 126);
        }
        for (index, _) in PLACES.iter().enumerate() {
            let place = Rect::new(10 * s, (16 + 42 * index as i32) * s, (SIDE - 20) * s, 38 * s);
            all.push((Button::Side(index), place, String::new()));
        }
        all
    }

    fn at(&self, x: i32, y: i32) -> Option<Button> {
        let button = self.buttons().iter().find(|(_, place, _)| place.contains(x, y)).map(|b| b.0);
        button.or_else(|| {
            let Page::Folder(items) = &self.page else { return None };
            if !self.list_area().contains(x, y) {
                return None;
            }
            let from_top = y - self.row_place(0).y;
            let index = usize::try_from(from_top.div_euclid(ROW * self.scale)).ok()?;
            (index < items.len()).then_some(Button::Row(index))
        })
    }

    /// Returns whether the picture has to change.
    fn pointer(&mut self, x: i32, y: i32, action: Action) -> bool {
        match action {
            Action::Move | Action::Leave => {
                let new = if action == Action::Leave { None } else { self.at(x, y) };
                core::mem::replace(&mut self.hovered, new) != new
            }
            Action::Wheel(steps) => self.scroll(steps * 66),
            Action::Press(0) => {
                match self.at(x, y) {
                    Some(Button::Row(index)) => self.click_row(index),
                    Some(button) => self.press(button),
                    None if self.list_area().contains(x, y) => self.chosen = None,
                    None => {}
                }
                true
            }
            _ => false,
        }
    }

    fn click_row(&mut self, index: usize) {
        let now = time();
        let (before, last) = self.last_click;
        self.last_click = (now, index);
        self.is_sure = false;
        if self.chosen == Some(index) && last == index && now - before < DOUBLE_CLICK {
            self.last_click = (0, 0);
            self.open_chosen();
        } else {
            self.chosen = Some(index);
        }
    }

    fn chosen_path(&self) -> Option<String> {
        let Page::Folder(items) = &self.page else { return None };
        let (name, _) = items.get(self.chosen?)?;
        Some(child(&self.place, name))
    }

    fn open_chosen(&mut self) {
        if let Some(path) = self.chosen_path() {
            self.open(&path);
        }
    }

    fn press(&mut self, button: Button) {
        let was_sure = core::mem::take(&mut self.is_sure);
        match button {
            Button::Back => {
                if let Some(place) = self.before.pop() {
                    self.place = place;
                    self.message.clear();
                    self.load();
                }
            }
            Button::Up => {
                if self.place.len() > 1 && self.place != "computer" {
                    let end = self.place.rfind('/').unwrap_or(0).max(1);
                    let above = self.place[..end].to_string();
                    self.open(&above);
                }
            }
            Button::NewFolder => {
                let result = (1..100).find_map(|number| {
                    let name = match number {
                        1 => "New folder".into(),
                        _ => format!("New folder {number}"),
                    };
                    match files::create_folder(&child(&self.place, &name)) {
                        Err(Error::AlreadyExists) => None,
                        result => Some((name, result)),
                    }
                });
                self.load();
                self.message = match result {
                    Some((name, Ok(()))) => format!("Created {name}"),
                    Some((_, Err(e))) => format!("Cannot create a folder: {e}"),
                    None => "There are too many new folders".into(),
                };
            }
            Button::AddToDesktop => {
                let Some(target) = self.chosen_path() else { return };
                let mut settings = Settings::load();
                if settings.shortcuts.iter().any(|shortcut| shortcut.target == target) {
                    self.message = "This is already there".into();
                    return;
                }
                let taken = |cell| settings.shortcuts.iter().any(|s| s.place == cell);
                let mut cells = (0..8).flat_map(|x| (0..5).map(move |y| (x, y)));
                let place = cells.find(|&cell| !taken(cell)).unwrap_or((0, 0));
                settings.shortcuts.push(Shortcut { target, place });
                self.message = match settings.save() {
                    Ok(()) => "This is now on the desktop".into(),
                    Err(e) => format!("Cannot save the settings: {e}"),
                };
            }
            Button::Delete if self.place == BIN => {
                if !was_sure {
                    self.is_sure = true;
                    return;
                }
                let result = settings::empty_bin();
                self.load();
                self.message = match result {
                    Ok(()) => "The bin is empty".into(),
                    Err(e) => format!("Cannot empty the bin: {e}"),
                };
            }
            Button::Delete => {
                let Some(path) = self.chosen_path() else { return };
                let name = path.rsplit('/').next().unwrap_or(&path).to_string();
                let result = settings::move_to_bin(&path);
                self.load();
                self.message = match result {
                    Ok(()) => format!("{name} is in the bin"),
                    Err(e) => format!("Cannot move {name} to the bin: {e}"),
                };
            }
            Button::Side(index) => self.open(PLACES[index].2),
            Button::Row(_) => {}
        }
    }

    fn key(&mut self, key: Key) -> bool {
        let count = if let Page::Folder(items) = &self.page { items.len() } else { 0 };
        let page = self.list_area().height / self.scale - ROW;
        match key {
            Key::Down | Key::Up if count > 0 => {
                let last = count - 1;
                let new = match (self.chosen, key) {
                    (None, Key::Down) => 0,
                    (None, _) => last,
                    (Some(index), Key::Down) => (index + 1).min(last),
                    (Some(index), _) => index.saturating_sub(1),
                };
                self.chosen = Some(new);
                let (row, list) = (self.row_place(new), self.list_area());
                let below = (row.bottom() + 8 * self.scale - list.bottom()).max(0);
                let above = (list.y + 8 * self.scale - row.y).max(0);
                self.scroll((below - above) / self.scale);
                true
            }
            Key::Down => self.scroll(LINE),
            Key::Up => self.scroll(-LINE),
            Key::PageDown => self.scroll(page),
            Key::PageUp => self.scroll(-page),
            Key::Enter => {
                self.open_chosen();
                true
            }
            Key::Backspace => {
                self.press(Button::Up);
                true
            }
            Key::Escape | Key::Left => {
                self.press(Button::Back);
                true
            }
            Key::Delete if self.can_change() && self.place != BIN => {
                self.press(Button::Delete);
                true
            }
            Key::Function(5) => {
                self.load();
                true
            }
            _ => false,
        }
    }

    fn icon(&mut self, surface: &mut Surface, name: &str, area: Rect, size: i32, opacity: u8) {
        let size = size * self.scale;
        let known = self.icons.iter().position(|(n, there, _)| n == name && *there == size);
        let index = known.unwrap_or_else(|| {
            let file = files::read(&format!("/system/icons/{name}.qoi")).unwrap_or_default();
            let picture = Bitmap::decode(&file).unwrap_or_default();
            let picture = if picture.width > 0 { picture.scaled(size, size) } else { picture };
            self.icons.push((name.into(), size, picture));
            self.icons.len() - 1
        });
        let (x, y) = (area.x + (area.width - size) / 2, area.y + (area.height - size) / 2);
        surface.bitmap(&self.icons[index].2, x, y, opacity);
    }

    fn draw(&mut self, surface: &mut Surface) {
        let (s, theme) = (self.scale, design::THEME);
        let (width, height) = self.size;
        surface.fill(surface.bounds(), theme.background);
        surface.fill(Rect::new(0, 0, SIDE * s, height), theme.card);
        let body = (Weight::Regular, 14 * s as u16);
        let medium = (Weight::Medium, 14 * s as u16);

        for (button, place, text) in self.buttons() {
            let is_hovered = self.hovered == Some(button);
            match button {
                Button::Side(index) => {
                    let (name, icon, path) = PLACES[index];
                    let is_here = self.place == path;
                    if is_here || is_hovered {
                        let strength = if is_here { SELECTED } else { HOVER };
                        design::highlight(surface, place, radius::CONTROL * s, strength);
                    }
                    let square = Rect { width: 40 * s, ..place };
                    self.icon(surface, icon, square, 22, 255);
                    let x = place.x + 44 * s;
                    let label = Rect { x, width: place.right() - x, ..place };
                    design::label(surface, &mut self.fonts, label, body, theme.text, name);
                }
                Button::Back | Button::Up => {
                    let is_useful = match button {
                        Button::Back => !self.before.is_empty(),
                        _ => self.place.len() > 1 && self.place != "computer",
                    };
                    if is_hovered && is_useful {
                        design::highlight(surface, place, radius::CONTROL * s, HOVER);
                    }
                    let name = if button == Button::Back { "line-back" } else { "line-up" };
                    self.icon(surface, name, place, 20, if is_useful { 235 } else { 80 });
                }
                _ => {
                    let color = if is_hovered { theme.raised } else { theme.surface };
                    surface.rounded(place, radius::CONTROL * s, color);
                    design::centered(surface, &mut self.fonts, place, medium, theme.text, &text);
                }
            }
        }
        let texts = self.buttons();
        let first = texts.iter().filter(|b| !b.2.is_empty()).map(|b| b.1.x).min();
        let path = match self.place.as_str() {
            "computer" => "This PC".into(),
            path => path.trim_start_matches('/').replace('/', "  ›  "),
        };
        let path = if path.is_empty() { "Files".into() } else { path };
        let x = (SIDE + 96) * s;
        let place = Rect::new(x, 0, first.unwrap_or(width) - x - 12 * s, BAR * s);
        let bold = (Weight::Semibold, 15 * s as u16);
        design::label(surface, &mut self.fonts, place, bold, theme.text, &path);
        let line = Rect::new(SIDE * s, BAR * s - s, width, s);
        surface.fill(line, theme.line);

        let list = self.list_area();
        surface.set_clip(list);
        self.draw_page(surface, list);
        if let Some(bar) = design::scrollbar(
            Rect::new(width - 9 * s, list.y + 4 * s, 4 * s, list.height - 8 * s),
            list.height,
            self.length(),
            self.scrolled,
        ) {
            surface.rounded(bar, 2 * s, theme.raised);
        }
        surface.set_clip(surface.bounds());

        // The line at the bottom.
        let foot = Rect::new(list.x + 20 * s, list.bottom(), list.width - 40 * s, 34 * s);
        surface.fill(Rect::new(list.x, list.bottom(), list.width, s), theme.line);
        let text = match &self.page {
            _ if !self.message.is_empty() => self.message.clone(),
            Page::Folder(items) if items.len() == 1 => "1 item".into(),
            Page::Folder(items) => format!("{} items", items.len()),
            Page::Text(lines) if lines.len() == 1 => "1 line".into(),
            Page::Text(lines) => format!("{} lines", lines.len()),
            _ => String::new(),
        };
        let small = (Weight::Regular, 13 * s as u16);
        design::label(surface, &mut self.fonts, foot, small, theme.quiet, &text);
    }

    fn draw_page(&mut self, surface: &mut Surface, list: Rect) {
        let (s, theme) = (self.scale, design::THEME);
        let body = (Weight::Regular, 14 * s as u16);
        // Take the page out for a moment, so that icons can be loaded.
        let page = core::mem::replace(&mut self.page, Page::Problem(String::new()));
        match &page {
            Page::Folder(items) => {
                if items.is_empty() {
                    let text =
                        if self.place == BIN { "The bin is empty" } else { "This folder is empty" };
                    design::centered(surface, &mut self.fonts, list, body, theme.quiet, text);
                }
                for (index, (name, info)) in items.iter().enumerate() {
                    let place = self.row_place(index);
                    if place.intersect(list).is_empty() {
                        continue;
                    }
                    let is_chosen = self.chosen == Some(index);
                    if is_chosen {
                        surface.glow(place, radius::CONTROL * s, theme.accent, 70);
                        surface.ring(place, radius::CONTROL * s, s, theme.accent_soft, 120);
                    } else if self.hovered == Some(Button::Row(index)) {
                        design::highlight(surface, place, radius::CONTROL * s, HOVER);
                    }
                    let icon = match name.rsplit_once('.') {
                        _ if info.is_folder() => "files",
                        Some((_, "txt" | "md" | "log" | "toml" | "rs")) => "text",
                        _ => "file",
                    };
                    self.icon(surface, icon, Rect { width: 48 * s, ..place }, 28, 255);
                    let right = place.right() - 14 * s;
                    let part = |from: i32, to: i32| Rect { x: from, width: to - from, ..place };
                    let label = part(place.x + 52 * s, right - 200 * s);
                    design::label(surface, &mut self.fonts, label, body, theme.text, name);
                    if !info.is_folder() {
                        let text = size(info.size);
                        let label = part(right - 190 * s, right - 105 * s);
                        design::label(surface, &mut self.fonts, label, body, theme.quiet, &text);
                    }
                    let label = part(right - 95 * s, right);
                    let time = ago(info.modified);
                    design::label(surface, &mut self.fonts, label, body, theme.quiet, &time);
                }
            }
            Page::Text(lines) => {
                let top = list.y + 20 * s - self.scrolled;
                for (index, line) in lines.iter().enumerate() {
                    let y = top + index as i32 * LINE * s;
                    let place = Rect::new(list.x + 24 * s, y, list.width - 48 * s, LINE * s);
                    if !place.intersect(list).is_empty() {
                        design::label(surface, &mut self.fonts, place, body, theme.text, line);
                    }
                }
            }
            Page::Computer(lines) => {
                let top = list.y - self.scrolled;
                let square = Rect::new(list.x + 24 * s, top + 16 * s, 72 * s, 72 * s);
                self.icon(surface, "computer", square, 72, 255);
                let name = Rect::new(square.right() + 18 * s, top + 16 * s, 400 * s, 72 * s);
                let font = (Weight::Semibold, 22 * s as u16);
                design::label(surface, &mut self.fonts, name, font, theme.text, "This PC");
                for (index, (name, value)) in lines.iter().enumerate() {
                    let y = top + (104 + index as i32 * 32) * s;
                    let left = Rect::new(list.x + 28 * s, y, 130 * s, 32 * s);
                    design::label(surface, &mut self.fonts, left, body, theme.quiet, name);
                    let x = left.right();
                    let right = Rect { x, width: list.right() - x - 20 * s, ..left };
                    design::label(surface, &mut self.fonts, right, body, theme.text, value);
                }
            }
            Page::Problem(text) => {
                design::centered(
                    surface,
                    &mut self.fonts,
                    list,
                    body,
                    palette::SECONDARY_TEXT,
                    text,
                );
            }
        }
        self.page = page;
    }
}
