//! Photos: shows pictures, alone or side by side.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use luxe_graphics::{Bitmap, Damage, Rect, Surface, palette};
use luxe_programs::settings::{self, OWN_WALLPAPER, PICTURES, Settings};
use luxe_programs::toolkit::{Button, Kit, State};
use luxe_programs::{child, size};
use luxe_sdk::abi::Key;
use luxe_sdk::{Error, arguments, files};
use luxe_ui::Weight;
use luxe_ui::design::{self, radius};
use luxe_window::{Action, Event, PointerShape, Window};

luxe_sdk::program!(main);

const BAR: i32 = 50;
const FOOT: i32 = 30;
/// Small pictures of the gallery, and the distance between them.
const SMALL: (i32, i32) = (168, 118);
const NAME: i32 = 28;
const GAP: i32 = 14;
const HEADING: i32 = 44;
/// Of the system. They are there on every computer.
const WALLPAPERS: &str = "/system/wallpapers";
/// Longest side of a wallpaper that is kept.
const LARGEST_WALLPAPER: i32 = 2560;
/// Pixels on the screen for 1000 pixels of the picture.
const ZOOMS: (i64, i64) = (20, 16_000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Gallery,
    Before,
    Next,
    Smaller,
    Larger,
    Fit,
    Wallpaper,
    Delete,
}

struct Picture {
    path: String,
    /// Tells whether a file with the same name is still the same.
    version: (u64, u64),
    /// For the gallery, once it was needed. Nothing for damaged files.
    small: Option<Option<Bitmap>>,
}

/// One picture in the whole window.
struct Open {
    path: String,
    picture: Result<Bitmap, String>,
    bytes: u64,
    /// `None` makes it fit.
    zoom: Option<i64>,
    /// What is in the middle of the window, in thousandths of its pixels.
    middle: (i64, i64),
    /// The visible part in its size on the screen, and what it was made for.
    ready: (Rect, Rect, Bitmap),
}

struct Photos {
    kit: Kit,
    size: (i32, i32),
    /// Pictures of the person come first.
    pictures: Vec<Picture>,
    own: usize,
    scrolled: i32,
    chosen: Option<usize>,
    open: Option<Open>,
    hovered: Option<Command>,
    /// Where the mouse grabbed the picture.
    held: Option<(i32, i32)>,
    message: String,
}

fn main() {
    if let Err(e) = run() {
        luxe_programs::explain_window_error(e);
    }
}

fn run() -> Result<(), Error> {
    let mut app = Photos {
        kit: Kit::new()?,
        size: (0, 0),
        pictures: Vec::new(),
        own: 0,
        scrolled: 0,
        chosen: None,
        open: None,
        hovered: None,
        held: None,
        message: String::new(),
    };
    app.read_folder();
    if let Some(path) = arguments().next() {
        app.open(&path);
    }
    let mut title = app.title();
    let mut window = Window::open("photos", &title, (860, 600), (520, 340))?;
    loop {
        (app.size, app.kit.scale) = (window.size(), window.scale);
        app.draw(&mut window.surface());
        let mut damage = Damage::new();
        damage.add(Rect::new(0, 0, app.size.0, app.size.1));
        window.present(&damage)?;
        if app.title() != title {
            title = app.title();
            window.set_title(&title)?;
        }
        let mut until = None;
        let mut has_changed = false;
        while !has_changed || until.is_some() {
            // While small pictures are missing, make one between two events.
            let missing = app.missing();
            let wait = if missing.is_some() { Some(0) } else { until };
            let Some(event) = window.next_event(wait)? else {
                match missing {
                    Some(index) if !has_changed => {
                        app.make_small(index);
                    }
                    _ => {}
                }
                break;
            };
            (app.size, app.kit.scale) = (window.size(), window.scale);
            has_changed |= match event {
                Event::Close => return Ok(()),
                Event::Configure { active, .. } => {
                    if active {
                        app.read_folder();
                    }
                    true
                }
                Event::Key { key, .. } => app.key(key, &window)?,
                Event::Pointer { x, y, action } => app.pointer(x, y, action, &mut window)?,
                Event::Frame | Event::Clipboard(..) => false,
            };
            if has_changed {
                until = Some(0);
            }
        }
    }
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Photos {
    fn title(&self) -> String {
        self.open.as_ref().map_or("Photos", |open| name_of(&open.path)).into()
    }

    /// Finds all pictures again and keeps what is known about them.
    fn read_folder(&mut self) {
        let mut old = core::mem::take(&mut self.pictures);
        let chosen = self.chosen.and_then(|index| old.get(index)).map(|p| p.path.clone());
        for folder in [PICTURES, WALLPAPERS] {
            let mut items = files::list(folder).unwrap_or_default();
            items.retain(|(name, info)| !info.is_folder() && luxe_pictures::is_picture(name));
            items
                .sort_by_cached_key(|(name, info)| (u64::MAX - info.modified, name.to_lowercase()));
            for (name, info) in items {
                let (path, version) = (child(folder, &name), (info.modified, info.size));
                let same = |p: &Picture| p.path == path && p.version == version;
                let picture = match old.iter().position(same) {
                    Some(index) => old.swap_remove(index),
                    None => Picture { path, version, small: None },
                };
                self.pictures.push(picture);
            }
            if folder == PICTURES {
                self.own = self.pictures.len();
            }
        }
        self.chosen = chosen.and_then(|path| self.pictures.iter().position(|p| p.path == path));
    }

    /// A visible place in the gallery whose picture was not made yet.
    fn missing(&self) -> Option<usize> {
        if self.open.is_some() {
            return None;
        }
        let area = self.area();
        (0..self.pictures.len()).find(|&index| {
            self.pictures[index].small.is_none() && !self.place(index).intersect(area).is_empty()
        })
    }

    fn make_small(&mut self, index: usize) {
        let s = self.kit.scale;
        let picture = &mut self.pictures[index];
        let file = files::read(&picture.path).unwrap_or_default();
        let whole = luxe_pictures::decode(&file).ok();
        picture.small = Some(whole.map(|whole| whole.covering(SMALL.0 * s, SMALL.1 * s)));
    }

    fn open(&mut self, path: &str) {
        self.message.clear();
        let bytes = files::read(path);
        let size = bytes.as_ref().map_or(0, |bytes| bytes.len() as u64);
        let picture = match bytes {
            Ok(bytes) => luxe_pictures::decode(&bytes).map_err(|problem| problem.to_string()),
            Err(e) => Err(format!("Cannot open this picture: {e}")),
        };
        if picture.is_ok() && !path.starts_with("/system") {
            settings::remember_recent(path);
        }
        self.open = Some(Open {
            path: path.into(),
            picture,
            bytes: size,
            zoom: None,
            middle: (0, 0),
            ready: Default::default(),
        });
        self.chosen = self.pictures.iter().position(|picture| picture.path == path);
        self.held = None;
    }

    /// Opens another picture of the same folder.
    fn turn(&mut self, forward: bool) {
        let Some(open) = &self.open else { return };
        let folder = open.path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let mut all: Vec<String> = match folder {
            PICTURES | WALLPAPERS => {
                let same = |p: &&Picture| p.path.strip_prefix(folder).is_some();
                self.pictures.iter().filter(same).map(|picture| picture.path.clone()).collect()
            }
            _ => {
                let items = files::list(folder).unwrap_or_default();
                let pictures = items.iter().filter(|(name, _)| luxe_pictures::is_picture(name));
                let mut all: Vec<String> = pictures
                    .map(|(name, _)| child(if folder.is_empty() { "/" } else { folder }, name))
                    .collect();
                all.sort_by_cached_key(|path| path.to_lowercase());
                all
            }
        };
        let count = all.len();
        let Some(index) = all.iter().position(|path| *path == open.path) else { return };
        if count > 1 {
            let step = if forward { 1 } else { count - 1 };
            let path = all.swap_remove((index + step) % count);
            self.open(&path);
        }
    }

    // Places.

    fn area(&self) -> Rect {
        let s = self.kit.scale;
        let (top, bottom) = if self.open.is_some() { (BAR, FOOT) } else { (0, 0) };
        Rect::new(0, top * s, self.size.0, self.size.1 - (top + bottom) * s)
    }

    fn columns(&self) -> i32 {
        ((self.size.0 / self.kit.scale - 2 * 20 + GAP) / (SMALL.0 + GAP)).max(1)
    }

    /// Height of the part with the person's own pictures, before scaling.
    fn own_height(&self) -> i32 {
        let rows = (self.own as i32 + self.columns() - 1) / self.columns();
        HEADING + if rows == 0 { 70 } else { rows * (SMALL.1 + NAME + GAP) }
    }

    /// Place of a picture in the gallery.
    fn place(&self, index: usize) -> Rect {
        let (s, columns) = (self.kit.scale, self.columns());
        let (top, index) = match index.checked_sub(self.own) {
            None => (HEADING, index as i32),
            Some(index) => (self.own_height() + HEADING, index as i32),
        };
        let used = columns * (SMALL.0 + GAP) - GAP;
        let left = (self.size.0 / s - used) / 2;
        let x = left + index % columns * (SMALL.0 + GAP);
        let y = top + index / columns * (SMALL.1 + NAME + GAP);
        Rect::new(x * s, y * s - self.scrolled, SMALL.0 * s, SMALL.1 * s)
    }

    fn length(&self) -> i32 {
        let last = self.pictures.len().saturating_sub(1);
        let bottom = self.place(last).bottom() + self.scrolled + (NAME + GAP) * self.kit.scale;
        bottom.max(self.own_height() * self.kit.scale)
    }

    fn scroll(&mut self, by: i32) -> bool {
        let most = (self.length() - self.area().height).max(0);
        let new = (self.scrolled + by).clamp(0, most);
        core::mem::replace(&mut self.scrolled, new) != new
    }

    fn is_wallpaper(path: &str) -> bool {
        path.starts_with(WALLPAPERS)
    }

    fn buttons(&mut self) -> Vec<(Command, Button)> {
        let s = self.kit.scale;
        let Some(open) = &self.open else { return Vec::new() };
        let is_good = open.picture.is_ok();
        let can_delete = !open.path.starts_with("/system");
        let mut all = Vec::new();
        let icon = |x: i32, label: &str, enabled: bool| {
            let area = Rect::new(x * s, 8 * s, 34 * s, 34 * s);
            Button { area, label: label.into(), primary: false, enabled }
        };
        all.push((Command::Gallery, icon(10, "line-back", true)));
        let mut x = self.size.0 / s - 12;
        let mut text = |command: Command, label: &str, enabled: bool| {
            let width = self.kit.width(label, (Weight::Medium, 14)) + 26;
            x -= width;
            let area = Rect::new(x * s, 8 * s, width * s, 34 * s);
            all.push((command, Button { area, label: label.into(), primary: false, enabled }));
            x -= 8;
        };
        if can_delete {
            text(Command::Delete, "Move to bin", true);
        }
        text(Command::Wallpaper, "Use as wallpaper", is_good);
        for (command, label) in [
            (Command::Next, "line-next"),
            (Command::Before, "line-back"),
            (Command::Fit, "line-fit"),
            (Command::Larger, "line-plus"),
            (Command::Smaller, "line-minus"),
        ] {
            // The arrows to the left and right are below, next to the name.
            if matches!(command, Command::Next | Command::Before) {
                continue;
            }
            x -= 34;
            all.push((command, icon(x, label, is_good)));
            x -= 2;
        }
        let middle = self.size.1 / s / 2 - 22;
        for (command, x, label) in
            [(Command::Before, 10, "line-back"), (Command::Next, self.size.0 / s - 44, "line-next")]
        {
            let area = Rect::new(x * s, middle * s, 34 * s, 44 * s);
            all.push((
                command,
                Button { area, label: label.into(), primary: false, enabled: true },
            ));
        }
        all
    }

    /// Pixels on the screen for 1000 of the picture.
    fn zoom(&self) -> i64 {
        let Some(Open { picture: Ok(picture), zoom, .. }) = &self.open else { return 1000 };
        if let Some(zoom) = zoom {
            return *zoom;
        }
        let area = self.area();
        let of = |room: i32, side: i32| i64::from(room) * 1000 / i64::from(side.max(1));
        // Small pictures are not made larger than they are.
        let most = 1000 * i64::from(self.kit.scale);
        of(area.width, picture.width).min(of(area.height, picture.height)).clamp(1, most)
    }

    /// Changes the size, so that the point under the mouse stays where it is.
    fn zoom_by(&mut self, larger: bool, at: Option<(i32, i32)>) {
        let (old, area) = (self.zoom(), self.area());
        let new = if larger { old * 5 / 4 + 1 } else { old * 4 / 5 };
        let new = new.clamp(ZOOMS.0.min(old), ZOOMS.1.max(old));
        self.fix_middle();
        let Some(open) = &mut self.open else { return };
        let (x, y) = at.unwrap_or((area.x + area.width / 2, area.y + area.height / 2));
        let from_middle =
            (i64::from(x - area.x - area.width / 2), i64::from(y - area.y - area.height / 2));
        let moved = |distance: i64| distance * 1_000_000 / old - distance * 1_000_000 / new;
        open.middle.0 += moved(from_middle.0);
        open.middle.1 += moved(from_middle.1);
        open.zoom = Some(new);
        self.fix_middle();
    }

    /// Keeps the picture in the window.
    fn fix_middle(&mut self) {
        let (zoom, area) = (self.zoom(), self.area());
        let Some(open) = &mut self.open else { return };
        let Ok(picture) = &open.picture else { return };
        let is_fitting = open.zoom.is_none();
        let limit = |middle: i64, side: i32, room: i32| {
            let whole = i64::from(side) * 1000;
            let half = i64::from(room) * 500_000 / zoom;
            if is_fitting || 2 * half >= whole {
                whole / 2
            } else {
                middle.clamp(half, whole - half)
            }
        };
        open.middle = (
            limit(open.middle.0, picture.width, area.width),
            limit(open.middle.1, picture.height, area.height),
        );
    }

    // Input.

    fn command(&mut self, command: Command, window: &Window) -> Result<(), Error> {
        self.message.clear();
        match command {
            Command::Gallery => {
                self.open = None;
                self.read_folder();
                self.reveal();
            }
            Command::Before => self.turn(false),
            Command::Next => self.turn(true),
            Command::Smaller => self.zoom_by(false, None),
            Command::Larger => self.zoom_by(true, None),
            Command::Fit => {
                if let Some(open) = &mut self.open {
                    open.zoom = None;
                }
            }
            Command::Wallpaper => {
                self.message = match self.use_as_wallpaper() {
                    Ok(()) => {
                        window.reload_desktop()?;
                        "This is the wallpaper now".into()
                    }
                    Err(e) => format!("Cannot change the wallpaper: {e}"),
                };
            }
            Command::Delete => {
                let Some(open) = &self.open else { return Ok(()) };
                let path = open.path.clone();
                if let Err(e) = settings::move_to_bin(&path) {
                    self.message = format!("Cannot move this to the bin: {e}");
                    return Ok(());
                }
                // Show the next one, or all of them after the last.
                self.turn(true);
                if self.open.as_ref().is_some_and(|open| open.path == path) {
                    self.open = None;
                }
                self.read_folder();
                self.message = format!("{} is in the bin", name_of(&path));
            }
        }
        Ok(())
    }

    fn use_as_wallpaper(&mut self) -> Result<(), Error> {
        let Some(Open { path, picture: Ok(picture), .. }) = &self.open else { return Ok(()) };
        let mut settings = Settings::load();
        settings.own_wallpaper = !Self::is_wallpaper(path);
        if settings.own_wallpaper {
            let longest = picture.width.max(picture.height);
            let side = |side: i32| {
                (i64::from(side) * i64::from(LARGEST_WALLPAPER.min(longest)) / i64::from(longest))
                    as i32
            };
            let small = picture.scaled(side(picture.width), side(picture.height));
            let file = luxe_pictures::encode_png(
                small.width as u32,
                small.height as u32,
                &small.opaque_pixels(),
            );
            settings::write_file(OWN_WALLPAPER, file)?;
        }
        settings.save()
    }

    /// Scrolls until the chosen picture is visible.
    fn reveal(&mut self) {
        let Some(index) = self.chosen else { return };
        let (place, area, s) = (self.place(index), self.area(), self.kit.scale);
        let below = (place.bottom() + (NAME + GAP) * s - area.bottom()).max(0);
        let above = (area.y + HEADING * s - place.y).max(0);
        self.scroll(below - above);
    }

    fn key(&mut self, key: Key, window: &Window) -> Result<bool, Error> {
        if self.open.is_some() {
            let command = match key {
                Key::Escape | Key::Backspace => Command::Gallery,
                Key::Left | Key::PageUp => Command::Before,
                Key::Right | Key::PageDown | Key::Character(' ') => Command::Next,
                Key::Character('+' | '=') => Command::Larger,
                Key::Character('-') => Command::Smaller,
                Key::Character('0') => Command::Fit,
                Key::Delete
                    if self.open.as_ref().is_some_and(|o| !o.path.starts_with("/system")) =>
                {
                    Command::Delete
                }
                _ => return Ok(false),
            };
            self.command(command, window)?;
            return Ok(true);
        }
        let page = self.area().height * 9 / 10;
        let step = match key {
            Key::PageDown => return Ok(self.scroll(page)),
            Key::PageUp => return Ok(self.scroll(-page)),
            Key::Enter => {
                let path = self.chosen.and_then(|index| self.pictures.get(index));
                if let Some(path) = path.map(|picture| picture.path.clone()) {
                    self.open(&path);
                }
                return Ok(true);
            }
            Key::Left => -1,
            Key::Right => 1,
            Key::Up => -(self.columns() as isize),
            Key::Down => self.columns() as isize,
            _ => return Ok(false),
        };
        let Some(last) = self.pictures.len().checked_sub(1) else { return Ok(false) };
        let new = self.chosen.map_or(0, |index| index.saturating_add_signed(step).min(last));
        self.chosen = Some(new);
        self.reveal();
        Ok(true)
    }

    fn pointer(
        &mut self,
        x: i32,
        y: i32,
        action: Action,
        window: &mut Window,
    ) -> Result<bool, Error> {
        let area = self.area();
        window.set_cursor(PointerShape::Arrow)?;
        if self.open.is_none() {
            let over = (0..self.pictures.len()).find(|&index| self.place(index).contains(x, y));
            return Ok(match action {
                Action::Wheel(steps) => self.scroll(steps * 70 * self.kit.scale),
                Action::Move => core::mem::replace(&mut self.chosen, over) != over,
                Action::Press(0) => {
                    if let Some(index) = over {
                        let path = self.pictures[index].path.clone();
                        self.open(&path);
                    }
                    true
                }
                _ => false,
            });
        }
        let buttons = self.buttons();
        let hovered = buttons.iter().find(|(_, b)| b.enabled && b.area.contains(x, y)).map(|b| b.0);
        let hovered = hovered.filter(|_| action != Action::Leave);
        let mut has_changed = core::mem::replace(&mut self.hovered, hovered) != hovered;
        match action {
            Action::Wheel(steps) if area.contains(x, y) => {
                self.zoom_by(steps < 0, Some((x, y)));
                has_changed = true;
            }
            Action::Press(0) => match hovered {
                Some(command) => {
                    self.command(command, window)?;
                    has_changed = true;
                }
                None if area.contains(x, y) => self.held = Some((x, y)),
                None => {}
            },
            Action::Release(0) => self.held = None,
            Action::Move => {
                if let Some((from_x, from_y)) = self.held {
                    self.held = Some((x, y));
                    let zoom = self.zoom();
                    if let Some(open) = &mut self.open {
                        open.middle.0 -= i64::from(x - from_x) * 1_000_000 / zoom;
                        open.middle.1 -= i64::from(y - from_y) * 1_000_000 / zoom;
                    }
                    self.fix_middle();
                    has_changed = true;
                }
            }
            _ => {}
        }
        Ok(has_changed)
    }

    // Drawing.

    fn draw(&mut self, surface: &mut Surface) {
        surface.fill(surface.bounds(), design::THEME.background);
        if self.open.is_some() {
            self.draw_open(surface);
        } else {
            self.scroll(0);
            self.draw_gallery(surface);
        }
    }

    fn draw_gallery(&mut self, surface: &mut Surface) {
        let (s, theme) = (self.kit.scale, design::THEME);
        let pictures = core::mem::take(&mut self.pictures);
        let left = |app: &Self| {
            let used = app.columns() * (SMALL.0 + GAP) - GAP;
            (app.size.0 / s - used) / 2
        };
        for (top, title) in [(0, "Pictures"), (self.own_height(), "From Luxe OS")] {
            if top > 0 && pictures.len() == self.own {
                continue;
            }
            let y = top * s - self.scrolled;
            let place = Rect::new(left(self) * s, y, self.size.0 - 40 * s, HEADING * s);
            self.kit.label(surface, place, (Weight::Semibold, 16), theme.text, title);
        }
        if self.own == 0 {
            let place = Rect::new(
                left(self) * s,
                HEADING * s - self.scrolled,
                self.size.0 - 40 * s,
                24 * s,
            );
            let text = "Pictures in the folder Pictures show up here.";
            self.kit.label(surface, place, (Weight::Regular, 14), theme.quiet, text);
            let text = "The Print key takes a picture of the screen.";
            let place = place.moved(0, 24 * s);
            self.kit.label(surface, place, (Weight::Regular, 14), theme.quiet, text);
        }
        for (index, picture) in pictures.iter().enumerate() {
            let place = self.place(index);
            if place.inset(-(NAME + GAP) * s).intersect(self.area()).is_empty() {
                continue;
            }
            let corner = radius::CONTROL * s;
            surface.rounded(place, corner, theme.card);
            match &picture.small {
                Some(Some(small)) => {
                    surface.bitmap(small, place.x, place.y, 255);
                    round_off(surface, place, corner, theme.background);
                }
                Some(None) => {
                    let (font, text) = ((Weight::Regular, 13), "Cannot be shown");
                    self.kit.centered(surface, place, font, theme.quiet, text);
                }
                None => {}
            }
            if self.chosen == Some(index) {
                surface.outline(place.inset(-2 * s), corner + 2 * s, 2 * s, theme.accent_soft);
            }
            let name = Rect { y: place.bottom(), height: NAME * s, ..place };
            let color = if self.chosen == Some(index) { theme.text } else { theme.quiet };
            let text = name_of(&picture.path);
            self.kit.label(surface, name, (Weight::Regular, 13), color, text);
        }
        self.pictures = pictures;
        let bar = Rect::new(self.size.0 - 9 * s, 4 * s, 4 * s, self.size.1 - 8 * s);
        if let Some(bar) = design::scrollbar(bar, self.size.1, self.length(), self.scrolled) {
            surface.rounded(bar, 2 * s, theme.raised);
        }
        if !self.message.is_empty() {
            let place = Rect::new(0, self.size.1 - FOOT * s, self.size.0, FOOT * s);
            surface.fill(place, theme.card);
            let (font, text) = ((Weight::Regular, 13), self.message.clone());
            self.kit.centered(surface, place, font, theme.text, &text);
        }
    }

    fn draw_open(&mut self, surface: &mut Surface) {
        let (s, theme) = (self.kit.scale, design::THEME);
        self.fix_middle();
        let (area, zoom) = (self.area(), self.zoom());
        let Some(mut open) = self.open.take() else { return };
        surface.fill(area, palette::BACKGROUND_BLACK);
        let mut about = size(open.bytes);
        match &open.picture {
            Err(problem) => {
                self.kit.centered(surface, area, (Weight::Regular, 14), theme.quiet, problem);
            }
            Ok(picture) => {
                about = format!("{} × {}, {about}, {}%", picture.width, picture.height, zoom / 10);
                let on_screen = |at: i64, middle: i64, start: i32, room: i32| {
                    i64::from(start + room / 2) + (at * 1000 - middle) * zoom / 1_000_000
                };
                // Whole pixels of the picture that are visible.
                let part = |middle: i64, room: i32, side: i32| {
                    let half = i64::from(room) * 500_000 / zoom;
                    let first = ((middle - half) / 1000).clamp(0, i64::from(side) - 1);
                    let end = ((middle + half) / 1000 + 2).clamp(first + 1, i64::from(side));
                    (first, end)
                };
                let (left, right) = part(open.middle.0, area.width, picture.width);
                let (top, bottom) = part(open.middle.1, area.height, picture.height);
                let x = |at: i64| on_screen(at, open.middle.0, area.x, area.width) as i32;
                let y = |at: i64| on_screen(at, open.middle.1, area.y, area.height) as i32;
                let part = Rect::new(
                    left as i32,
                    top as i32,
                    (right - left) as i32,
                    (bottom - top) as i32,
                );
                let place = Rect::new(
                    x(left),
                    y(top),
                    (x(right) - x(left)).max(1),
                    (y(bottom) - y(top)).max(1),
                );
                if (open.ready.0, open.ready.1) != (part, place) {
                    open.ready = (part, place, picture.part(part, place.width, place.height));
                }
                surface.set_clip(area);
                surface.bitmap(&open.ready.2, place.x, place.y, 255);
                surface.set_clip(surface.bounds());
            }
        }
        let name = name_of(&open.path).to_string();
        self.open = Some(open);

        surface.fill(Rect::new(0, 0, self.size.0, BAR * s), theme.card);
        let mut first = self.size.0;
        for (command, button) in self.buttons() {
            let is_side = matches!(command, Command::Before | Command::Next);
            let hovered = self.hovered == Some(command);
            if is_side {
                // Pictures can have any colour.
                let strength = if hovered { 170 } else { 90 };
                surface.glow(button.area, radius::CONTROL * s, theme.card, strength);
            } else if command != Command::Gallery {
                first = first.min(button.area.x);
            }
            self.kit.button(surface, &button, State { hovered, focused: false });
        }
        let place = Rect::new(54 * s, 0, first - 64 * s, BAR * s);
        self.kit.label(surface, place, (Weight::Semibold, 15), theme.text, &name);
        let foot = Rect::new(0, self.size.1 - FOOT * s, self.size.0, FOOT * s);
        surface.fill(foot, theme.card);
        let text = if self.message.is_empty() { about } else { self.message.clone() };
        let place = Rect::new(18 * s, foot.y, foot.width - 36 * s, foot.height);
        self.kit.label(surface, place, (Weight::Regular, 13), theme.quiet, &text);
    }
}

/// Covers the corners of a picture with the colour around it.
fn round_off(surface: &mut Surface, area: Rect, radius: i32, color: luxe_graphics::Color) {
    surface.outline(area.inset(-radius), 2 * radius, radius, color);
}
