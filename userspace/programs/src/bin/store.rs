//! The Luxe Store: finds, installs, updates and removes programs.
//!
//! It only shows. The command `luxe` does the work and tells how it goes, so
//! both always do the same.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use luxe_graphics::{Bitmap, Damage, Rect, Surface, palette};
use luxe_package::{Entry, Info, Installed, Kind, Rights, SYSTEM, Version};
use luxe_programs::packages::{self, State as Programs, available, describe};
use luxe_programs::size;
use luxe_programs::toolkit::{Button as Drawn, Dialog, Kit, Reply, State};
use luxe_sdk::abi::Key;
use luxe_sdk::files::Handle;
use luxe_sdk::programs::{Program, stop};
use luxe_sdk::streams::{ERRORS, pipe};
use luxe_sdk::system::{Copies, Other, copies};
use luxe_sdk::{Error, arguments};
use luxe_ui::Weight;
use luxe_ui::design::{self, HOVER, SELECTED, radius};
use luxe_window::{Action, Event, Window};

luxe_sdk::program!(main);

const SIDE: i32 = 178;
const BAR: i32 = 56;
const FOOT: i32 = 34;
const ROW: i32 = 84;
const PAGES: [(&str, &str); 3] =
    [("Discover", "line-discover"), ("Installed", "line-installed"), ("Updates", "line-updates")];
const INSTALLED: usize = 1;
const UPDATES: usize = 2;
const BODY: (Weight, u16) = (Weight::Regular, 14);
const SMALL: (Weight, u16) = (Weight::Regular, 13);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Page(usize),
    Back,
    /// Opens the details of a package.
    Row(usize),
    /// Does the most likely thing with the package of a row.
    Quick(usize),
    Do(Command),
    /// Gives a right or takes it away.
    Right(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Install,
    Remove,
    Open,
    Update,
    UpdateAll,
    UpdateSystem,
    /// The other version of the system starts next, or not after all.
    OtherSystem,
    Look,
    Undo,
}

#[derive(Clone, Copy)]
enum Answer {
    Install,
    Remove,
    Cancel,
}

/// A package, as far as it is known.
struct Item {
    /// The newest version that there is.
    entry: Option<Entry>,
    /// The version on this computer.
    installed: Option<Info>,
}

impl Item {
    fn info(&self) -> &Info {
        // One of them is always there.
        static NOTHING: Info = Info {
            name: String::new(),
            version: Version(0, 0, 0),
            kind: Kind::Program,
            title: String::new(),
            summary: String::new(),
            about: Vec::new(),
            app: None,
            commands: Vec::new(),
            needs: Vec::new(),
            rights: Rights { network: false, files: false },
            news: Vec::new(),
            is_security: false,
            files: Vec::new(),
        };
        let newest = self.entry.as_ref().map(|entry| &entry.info);
        newest.or(self.installed.as_ref()).unwrap_or(&NOTHING)
    }

    fn has_update(&self) -> bool {
        match (&self.entry, &self.installed) {
            (Some(new), Some(old)) => new.info.version > old.version,
            _ => false,
        }
    }

    fn quick(&self) -> Option<(Command, &'static str)> {
        match &self.installed {
            None => Some((Command::Install, "Install")),
            Some(_) if self.has_update() => Some((Command::Update, "Update")),
            Some(info) if info.app.is_some() => Some((Command::Open, "Open")),
            Some(_) => None,
        }
    }
}

/// The command that is running.
struct Job {
    program: Program,
    output: Handle,
    /// The start of a line.
    waiting: Vec<u8>,
    /// From 0 to 1000.
    progress: i32,
    /// It only looks for updates, so anything else may take its place.
    is_look: bool,
}

struct App {
    kit: Kit,
    size: (i32, i32),
    page: usize,
    /// The package whose details are shown.
    details: Option<String>,
    query: String,
    items: Vec<Item>,
    list: Installed,
    can_undo: bool,
    taken: Rights,
    system: Version,
    new_system: Option<Entry>,
    other: Option<(Version, Other)>,
    hovered: Option<Button>,
    /// The row that the keys have chosen.
    chosen: Option<usize>,
    scrolled: i32,
    /// Height of the details, from the last time they were drawn.
    length: i32,
    job: Option<Job>,
    message: String,
    dialog: Option<Dialog<Answer>>,
    /// Programs have come or gone, which the Start menu wants to know.
    has_changed: bool,
    to_open: Option<String>,
}

fn main() {
    if let Err(e) = run() {
        luxe_programs::explain_window_error(e);
    }
}

fn run() -> Result<(), Error> {
    let mut app = App {
        kit: Kit::new()?,
        size: (0, 0),
        page: 0,
        details: None,
        query: String::new(),
        items: Vec::new(),
        list: Installed::default(),
        can_undo: false,
        taken: Rights::default(),
        system: Version::default(),
        new_system: None,
        other: None,
        hovered: None,
        chosen: None,
        scrolled: 0,
        length: 0,
        job: None,
        message: String::new(),
        dialog: None,
        has_changed: false,
        to_open: None,
    };
    if arguments().next().is_some_and(|word| word == "updates") {
        app.page = UPDATES;
    }
    app.load();
    let mut window = Window::open("store", "Luxe Store", (940, 620), (660, 420))?;
    // The list on this computer may be old.
    app.start("update");
    let mut was_active = true;
    loop {
        (app.size, app.kit.scale) = (window.size(), window.scale);
        app.draw(&mut window.surface());
        let mut damage = Damage::new();
        damage.add(Rect::new(0, 0, app.size.0, app.size.1));
        window.present(&damage)?;
        let mut changed = false;
        while !changed {
            // Everything that has happened, and then one picture for all of it.
            while let Some(event) = window.next_event(Some(0))? {
                (app.size, app.kit.scale) = (window.size(), window.scale);
                changed |= match event {
                    Event::Close => return Ok(()),
                    Event::Configure { active, .. } => {
                        // Somebody may have used the terminal in the meantime.
                        if active && !core::mem::replace(&mut was_active, active) {
                            app.load();
                        }
                        was_active = active;
                        true
                    }
                    Event::Pointer { x, y, action } => app.pointer(x, y, action),
                    Event::Key { key, .. } => app.key(key),
                    Event::Clipboard(..) | Event::Frame => false,
                };
            }
            changed |= app.follow_job();
            if let Some(path) = app.to_open.take() {
                window.open_path(&path)?;
            }
            if core::mem::take(&mut app.has_changed) {
                window.reload_desktop()?;
            }
            if changed {
                break;
            }
            match &app.job {
                Some(job) => window.wait_with(&job.output)?,
                None => window.wait()?,
            }
        }
    }
}

/// Breaks a text into lines that fit.
fn wrap(kit: &mut Kit, text: &str, font: (Weight, u16), width: i32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let last = lines.len() - 1;
        let longer =
            if lines[last].is_empty() { word.into() } else { format!("{} {word}", lines[last]) };
        if lines[last].is_empty() || kit.width(&longer, font) <= width {
            lines[last] = longer;
        } else {
            lines.push(word.into());
        }
    }
    lines
}

impl App {
    /// Reads everything that is on the disk.
    fn load(&mut self) {
        let programs = Programs::load();
        let repositories = packages::repositories();
        self.items.clear();
        self.new_system = None;
        self.system = packages::system_version();
        for entry in available(&repositories) {
            if entry.info.kind == Kind::System {
                self.new_system = Some(entry).filter(|e| e.info.version > self.system);
                continue;
            }
            let installed = programs.installed.get(&entry.info.name).and_then(packages::info);
            self.items.push(Item { entry: Some(entry), installed });
        }
        for package in &programs.installed.packages {
            if !self.items.iter().any(|item| item.info().name == package.name)
                && let Some(info) = packages::info(package)
            {
                self.items.push(Item { entry: None, installed: Some(info) });
            }
        }
        for item in &self.items {
            let info = item.info();
            let picture = packages::icon(info, &repositories);
            if let Some(picture) = picture.and_then(|file| Bitmap::decode(&file)) {
                self.kit.add_picture(&format!("package {}", info.name), picture);
            }
        }
        self.can_undo = programs.before.is_some();
        self.list = programs.installed;
        self.other = copies(Copies::Look)
            .ok()
            .and_then(|(state, _)| Some((packages::info_in("/update")?.version, state)));
        self.load_details();
    }

    fn load_details(&mut self) {
        self.taken = self.details.as_deref().map(packages::taken).unwrap_or_default();
    }

    /// The packages on this page, as places in `items`.
    fn rows(&self) -> Vec<usize> {
        let wanted = self.query.to_lowercase();
        let is_here = |item: &Item| {
            let info = item.info();
            let texts = [&info.name, &info.title, &info.summary];
            let fits = texts.iter().any(|text| text.to_lowercase().contains(&wanted));
            match self.page {
                INSTALLED => item.installed.is_some() && fits,
                UPDATES => item.has_update(),
                // Data only comes along with others.
                _ => info.kind == Kind::Program && fits,
            }
        };
        (0..self.items.len()).filter(|&index| is_here(&self.items[index])).collect()
    }

    fn shown(&self) -> Option<&Item> {
        let name = self.details.as_deref()?;
        self.items.iter().find(|item| item.info().name == name)
    }

    // The command `luxe`.

    fn start(&mut self, command: &str) {
        if !self.is_free() {
            return;
        }
        if let Some(look) = self.job.take() {
            let _ = look.program.number().and_then(stop);
            // Two at once would not work.
            let _ = look.program.wait();
        }
        let (Ok((input, _)), Ok((reader, writer))) = (pipe(), pipe()) else { return };
        let streams = [input.stream(), writer.stream(), ERRORS];
        let (arguments, is_look) = (format!("--store {command}"), command == "update");
        match Program::start("/system/programs/luxe", &arguments, streams, true) {
            Ok(program) => {
                self.job =
                    Some(Job { program, output: reader, waiting: vec![], progress: 0, is_look });
                self.message = "One moment".into();
            }
            Err(e) => self.message = format!("The package manager does not start: {e}"),
        }
    }

    /// Whether something else may start now.
    fn is_free(&self) -> bool {
        self.job.as_ref().is_none_or(|job| job.is_look)
    }

    /// Reads what the command says. Returns whether there was something.
    fn follow_job(&mut self) -> bool {
        let Some(job) = &mut self.job else { return false };
        let mut buffer = [0; 1024];
        let mut is_over = false;
        while job.output.stream().is_ready() {
            match job.output.stream().read(&mut buffer) {
                Ok(length) if length > 0 => job.waiting.extend_from_slice(&buffer[..length]),
                _ => {
                    is_over = true;
                    break;
                }
            }
        }
        let mut changed = is_over;
        while let Some(end) = job.waiting.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = job.waiting.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let Some((kind, text)) = line.trim_end().split_once('\t') else { continue };
            changed = true;
            match kind {
                "progress" => job.progress = text.parse().unwrap_or(job.progress),
                _ => {
                    // The window shows the rest of a longer answer anyway.
                    let first = text.lines().next().unwrap_or("");
                    self.message = first.trim_end_matches(':').into();
                }
            }
        }
        if is_over {
            self.job = None;
            self.load();
            self.has_changed = true;
        }
        changed
    }

    fn perform(&mut self, command: Command, name: &str) {
        let item = self.items.iter().find(|item| item.info().name == name);
        match command {
            Command::Install => {
                let Some(item) = item else { return };
                let rights = describe(item.info().rights);
                if rights.is_empty() {
                    return self.start(&format!("install {name}"));
                }
                self.details = Some(name.into());
                let title = format!("Install {}?", item.info().title);
                let text = format!("It may {}", rights.join(" and ").to_lowercase());
                let buttons = vec![("Install", Answer::Install), ("Cancel", Answer::Cancel)];
                self.dialog = Some(Dialog::new(&title, &text, buttons));
                self.load_details();
            }
            Command::Remove => {
                let Some(item) = item else { return };
                self.details = Some(name.into());
                let title = format!("Remove {}?", item.info().title);
                let text = "Its settings go as well. Your files stay";
                let buttons = vec![("Remove", Answer::Remove), ("Cancel", Answer::Cancel)];
                self.dialog = Some(Dialog::new(&title, text, buttons));
            }
            Command::Open => {
                let app = item.and_then(|item| item.installed.as_ref()?.app.clone());
                self.to_open = app;
            }
            Command::Update => self.start(&format!("install {name}")),
            Command::UpdateAll => self.start("upgrade"),
            Command::UpdateSystem => self.start(&format!("upgrade {SYSTEM}")),
            Command::OtherSystem => self.start(&format!("undo {SYSTEM}")),
            Command::Look => self.start("update"),
            Command::Undo => self.start("undo"),
        }
    }

    fn press(&mut self, button: Button) {
        let name = |app: &Self, row: usize| {
            app.rows().get(row).map(|&index| app.items[index].info().name.clone())
        };
        match button {
            Button::Page(page) => {
                (self.page, self.details, self.scrolled) = (page, None, 0);
                (self.chosen, self.hovered) = (None, None);
                self.query.clear();
            }
            Button::Back => (self.details, self.scrolled) = (None, 0),
            Button::Row(row) => {
                self.details = name(self, row);
                self.scrolled = 0;
                self.load_details();
            }
            Button::Quick(row) => {
                let quick = self.rows().get(row).and_then(|&index| self.items[index].quick());
                if let (Some(name), Some((command, _))) = (name(self, row), quick) {
                    self.perform(command, &name);
                }
            }
            Button::Do(command) => {
                let name = self.details.clone().unwrap_or_default();
                self.perform(command, &name);
            }
            Button::Right(index) => {
                let Some(name) = self.details.clone() else { return };
                let right = Rights::NAMES[index];
                let is_taken = self.taken.get_mut(right).is_some_and(|taken| *taken);
                let word = if is_taken { "allow" } else { "forbid" };
                self.start(&format!("{word} {name} {right}"));
            }
        }
    }

    // Places.

    fn list_area(&self) -> Rect {
        let s = self.kit.scale;
        let height = self.size.1 - (BAR + FOOT) * s;
        Rect::new(SIDE * s, BAR * s, self.size.0 - SIDE * s, height)
    }

    /// Height of what is above the rows.
    fn above(&self) -> i32 {
        if self.page == UPDATES { 128 } else { 12 }
    }

    fn row_place(&self, row: usize) -> Rect {
        let (s, list) = (self.kit.scale, self.list_area());
        let y = list.y + (self.above() + row as i32 * ROW) * s - self.scrolled;
        Rect::new(list.x + 16 * s, y, list.width - 32 * s, (ROW - 10) * s)
    }

    /// All buttons with their text, and whether they are the main one.
    fn buttons(&mut self) -> Vec<Placed> {
        let s = self.kit.scale;
        let list = self.list_area();
        let mut all = Vec::new();
        for index in 0..PAGES.len() {
            let place = Rect::new(10 * s, (16 + 42 * index as i32) * s, (SIDE - 20) * s, 38 * s);
            all.push((Button::Page(index), place, String::new(), false));
        }
        let mut right = self.size.0 - 16 * s;
        if let Some(item) = self.shown() {
            let mut texts = Vec::new();
            if let Some((command, text)) = item.quick() {
                texts.push((Button::Do(command), text, true));
            }
            if item.has_update() && item.info().app.is_some() {
                texts.push((Button::Do(Command::Open), "Open", false));
            }
            if item.installed.is_some() {
                texts.push((Button::Do(Command::Remove), "Remove", false));
            }
            let rights = item.installed.as_ref().map(|info| info.rights);
            line(&mut all, &mut self.kit, &mut right, 11 * s, &texts);
            all.push((
                Button::Back,
                Rect::new(list.x + 12 * s, 11 * s, 34 * s, 34 * s),
                String::new(),
                false,
            ));
            let places = self.right_places();
            for index in rights.map(right_indexes).unwrap_or_default() {
                if let Some((_, place)) = places.iter().find(|(i, _)| *i == index) {
                    all.push((Button::Right(index), *place, String::new(), false));
                }
            }
            return all;
        }
        let rows = self.rows();
        match self.page {
            UPDATES => {
                let mut texts = vec![(Button::Do(Command::Look), "Look again", false)];
                if !rows.is_empty() {
                    texts.insert(0, (Button::Do(Command::UpdateAll), "Update all", true));
                }
                line(&mut all, &mut self.kit, &mut right, 11 * s, &texts);
                let mut right = list.right() - 32 * s;
                let y = list.y + 38 * s - self.scrolled;
                let is_next = matches!(self.other, Some((_, Other::Next)));
                let text = match &self.other {
                    Some((version, Other::Ready)) => format!("Go back to {version}"),
                    Some((_, Other::Next)) => format!("Stay with {}", self.system),
                    _ => String::new(),
                };
                let mut texts = Vec::new();
                if self.new_system.is_some() && !is_next {
                    texts.push((Button::Do(Command::UpdateSystem), "Get it", rows.is_empty()));
                }
                if !text.is_empty() {
                    texts.push((Button::Do(Command::OtherSystem), &text, false));
                }
                line(&mut all, &mut self.kit, &mut right, y, &texts);
            }
            INSTALLED if self.can_undo => {
                line(
                    &mut all,
                    &mut self.kit,
                    &mut right,
                    11 * s,
                    &[(Button::Do(Command::Undo), "Undo", false)],
                );
            }
            _ => {}
        }
        for (row, &index) in rows.iter().enumerate() {
            let place = self.row_place(row);
            if let Some((_, text)) = self.items[index].quick() {
                let mut right = place.right() - 16 * s;
                let y = place.y + (place.height - 34 * s) / 2;
                line(&mut all, &mut self.kit, &mut right, y, &[(Button::Quick(row), text, false)]);
            }
            all.push((Button::Row(row), place, String::new(), false));
        }
        all
    }

    /// Where the switches for the rights are, on the page with details.
    fn right_places(&self) -> Vec<(usize, Rect)> {
        let (s, list) = (self.kit.scale, self.list_area());
        let Some(item) = self.shown() else { return Vec::new() };
        let place = |(row, index): (usize, usize)| {
            let y = list.y + (158 + 44 * row as i32) * s - self.scrolled;
            (index, Rect::new(list.right() - 78 * s, y, 38 * s, 22 * s))
        };
        right_indexes(item.info().rights).into_iter().enumerate().map(place).collect()
    }

    fn whole_length(&self) -> i32 {
        let s = self.kit.scale;
        if self.details.is_some() {
            return self.length;
        }
        (self.above() + self.rows().len() as i32 * ROW + 8) * s
    }

    fn scroll(&mut self, by: i32) -> bool {
        let most = (self.whole_length() - self.list_area().height).max(0);
        let new = (self.scrolled + by * self.kit.scale).clamp(0, most);
        core::mem::replace(&mut self.scrolled, new) != new
    }

    fn at(&mut self, x: i32, y: i32) -> Option<Button> {
        let list = self.list_area();
        let is_in_list = |button: Button| {
            matches!(button, Button::Row(_) | Button::Quick(_) | Button::Right(_))
                || matches!(button, Button::Do(Command::UpdateSystem | Command::OtherSystem))
        };
        let buttons = self.buttons();
        let found = buttons.iter().find(|(button, place, ..)| {
            place.contains(x, y) && (!is_in_list(*button) || list.contains(x, y))
        });
        found.map(|(button, ..)| *button)
    }

    // Mouse and keyboard.

    fn answer(&mut self, answer: Answer) {
        self.dialog = None;
        let name = self.details.clone().unwrap_or_default();
        match answer {
            Answer::Install => self.start(&format!("install {name}")),
            Answer::Remove => self.start(&format!("remove {name}")),
            Answer::Cancel => {}
        }
    }

    fn pointer(&mut self, x: i32, y: i32, action: Action) -> bool {
        if let Some(dialog) = &mut self.dialog {
            match dialog.pointer(&mut self.kit, self.size, (x, y, action)) {
                Reply::Chosen(answer) => self.answer(answer),
                Reply::Nothing => return false,
                _ => {}
            }
            return true;
        }
        match action {
            Action::Move | Action::Leave => {
                let new = if action == Action::Leave { None } else { self.at(x, y) };
                core::mem::replace(&mut self.hovered, new) != new
            }
            Action::Wheel(steps) => self.scroll(steps * 66),
            Action::Press(0) => {
                if let Some(button) = self.at(x, y) {
                    self.press(button);
                }
                true
            }
            _ => false,
        }
    }

    fn key(&mut self, key: Key) -> bool {
        if let Some(dialog) = &mut self.dialog {
            match dialog.key(key, Default::default()) {
                Reply::Chosen(answer) => self.answer(answer),
                Reply::Dismissed => self.dialog = None,
                Reply::Nothing => return false,
                Reply::Changed => {}
            }
            return true;
        }
        let can_search = self.details.is_none() && self.page != UPDATES;
        match key {
            Key::Escape if self.job.is_some() => {
                // Nothing is half done, because the list changes last.
                if let Some(job) = &self.job {
                    let _ = job.program.number().and_then(stop);
                }
                self.message = "Stopped".into();
            }
            Key::Escape if self.details.is_some() => self.press(Button::Back),
            Key::Escape => self.query.clear(),
            Key::Backspace if can_search && !self.query.is_empty() => {
                self.query.pop();
                (self.scrolled, self.chosen) = (0, None);
            }
            Key::Backspace | Key::Left if self.details.is_some() => self.press(Button::Back),
            Key::Character(c) if can_search && self.query.chars().count() < 40 => {
                self.query.push(c);
                (self.scrolled, self.chosen) = (0, None);
            }
            Key::Down | Key::Up if self.details.is_none() => {
                let count = self.rows().len();
                if count == 0 {
                    return false;
                }
                let new = match (self.chosen, key) {
                    (None, _) => 0,
                    (Some(row), Key::Down) => (row + 1).min(count - 1),
                    (Some(row), _) => row.saturating_sub(1),
                };
                self.chosen = Some(new);
                let (row, list) = (self.row_place(new), self.list_area());
                let s = self.kit.scale;
                let below = (row.bottom() + 8 * s - list.bottom()).max(0);
                let above = (list.y + 8 * s - row.y).max(0);
                self.scroll((below - above) / s);
            }
            Key::Enter if self.details.is_some() => {
                if let Some((command, _)) = self.shown().and_then(Item::quick) {
                    self.press(Button::Do(command));
                }
            }
            Key::Enter => match self.chosen {
                Some(row) => self.press(Button::Row(row)),
                None => return false,
            },
            Key::Tab => self.press(Button::Page((self.page + 1) % PAGES.len())),
            Key::Down | Key::PageDown => return self.scroll(120),
            Key::Up | Key::PageUp => return self.scroll(-120),
            _ => return false,
        }
        true
    }

    // Drawing.

    fn draw(&mut self, surface: &mut Surface) {
        let (s, theme) = (self.kit.scale, design::THEME);
        let (width, height) = self.size;
        let list = self.list_area();
        surface.fill(surface.bounds(), theme.background);

        surface.set_clip(list);
        if self.details.is_some() {
            self.draw_details(surface, list);
        } else {
            self.draw_rows(surface, list);
        }
        let area = Rect::new(width - 9 * s, list.y + 4 * s, 4 * s, list.height - 8 * s);
        let length = self.whole_length();
        if let Some(bar) = design::scrollbar(area, list.height, length, self.scrolled) {
            surface.rounded(bar, 2 * s, theme.raised);
        }
        surface.set_clip(surface.bounds());

        // The side and the bar at the top.
        surface.fill(Rect::new(0, 0, SIDE * s, height), theme.card);
        surface.fill(Rect::new(SIDE * s, BAR * s - s, width, s), theme.line);
        let is_free = self.is_free();
        let buttons = self.buttons();
        let first = buttons.iter().filter(|b| b.1.y < BAR * s && !b.2.is_empty());
        let first = first.map(|b| b.1.x).min().unwrap_or(width - 16 * s);
        for (button, place, text, is_main) in buttons {
            let hovered = self.hovered == Some(button);
            match button {
                Button::Page(index) => {
                    let is_here = self.page == index;
                    if is_here || hovered {
                        let strength = if is_here { SELECTED } else { HOVER };
                        design::highlight(surface, place, radius::CONTROL * s, strength);
                    }
                    let (name, icon) = PAGES[index];
                    let square = Rect { width: 40 * s, ..place };
                    self.kit.icon(surface, icon, square, 22, 255);
                    let x = place.x + 44 * s;
                    let label = Rect { x, width: place.right() - x, ..place };
                    self.kit.label(surface, label, BODY, theme.text, name);
                    let count = self.items.iter().filter(|item| item.has_update()).count()
                        + usize::from(self.new_system.is_some());
                    if index == UPDATES && count > 0 {
                        let mark =
                            Rect::new(place.right() - 32 * s, place.y + 9 * s, 22 * s, 20 * s);
                        surface.rounded(mark, 10 * s, theme.accent);
                        let font = (Weight::Semibold, 12);
                        self.kit.centered(surface, mark, font, theme.text, &format!("{count}"));
                    }
                }
                Button::Back => {
                    if hovered {
                        design::highlight(surface, place, radius::CONTROL * s, HOVER);
                    }
                    self.kit.icon(surface, "line-back", place, 20, 235);
                }
                // These belong to the list, below.
                Button::Row(_) | Button::Quick(_) | Button::Right(_) => {}
                Button::Do(Command::UpdateSystem | Command::OtherSystem) => {}
                Button::Do(command) => {
                    let enabled = is_free || command == Command::Open;
                    let button = Drawn { area: place, label: text, primary: is_main, enabled };
                    self.kit.button(surface, &button, State { hovered, focused: false });
                }
            }
        }
        let title = Rect::new(list.x + 24 * s, 0, first - list.x - 36 * s, BAR * s);
        let bold = (Weight::Semibold, 16);
        match (self.shown().map(|item| item.info().title.clone()), self.page) {
            (Some(name), _) => {
                let title = Rect { x: title.x + 32 * s, width: title.width - 32 * s, ..title };
                self.kit.label(surface, title, bold, theme.text, &name);
            }
            (None, UPDATES) => self.kit.label(surface, title, bold, theme.text, "Updates"),
            _ => {
                let field = Rect::new(
                    list.x + 16 * s,
                    11 * s,
                    (first - list.x - 28 * s).min(380 * s),
                    34 * s,
                );
                surface.rounded(field, field.height / 2, theme.surface);
                let is_searching = !self.query.is_empty();
                if is_searching {
                    surface.outline(field, field.height / 2, s, theme.accent);
                }
                let square = Rect { width: 40 * s, ..field };
                self.kit.icon(surface, "line-search", square, 17, 220);
                let x = field.x + 40 * s;
                let text = Rect { x, width: field.right() - x - 14 * s, ..field };
                if is_searching {
                    let query = self.query.clone();
                    self.kit.label(surface, text, BODY, theme.text, &query);
                    let end = x + self.kit.width(&query, BODY) * s;
                    let caret = Rect::new(end, field.y + 8 * s, 2 * s, field.height - 16 * s);
                    surface.fill(caret, theme.accent_soft);
                } else {
                    let hint = ["Search the store", "Search what is installed"][self.page];
                    self.kit.label(surface, text, BODY, theme.quiet, hint);
                }
            }
        }
        self.draw_foot(surface, list);
        if let Some(dialog) = self.dialog.take() {
            dialog.draw(surface, &mut self.kit, self.size);
            self.dialog = Some(dialog);
        }
    }

    /// What is happening, or has just happened.
    fn draw_foot(&mut self, surface: &mut Surface, list: Rect) {
        let (s, theme) = (self.kit.scale, design::THEME);
        surface.fill(Rect::new(list.x, list.bottom(), list.width, FOOT * s), theme.background);
        surface.fill(Rect::new(list.x, list.bottom(), list.width, s), theme.line);
        let foot = Rect::new(list.x + 20 * s, list.bottom(), list.width - 40 * s, FOOT * s);
        let mut text = self.message.clone();
        let mut room = foot;
        if let Some(job) = &self.job {
            let bar = Rect::new(foot.right() - 180 * s, foot.y + 15 * s, 180 * s, 5 * s);
            surface.rounded(bar, 2 * s, theme.raised);
            let done = Rect { width: bar.width * job.progress / 1000, ..bar };
            if done.width > 4 * s {
                surface.rounded(done, 2 * s, theme.accent);
            }
            room.width -= 200 * s;
            text += ". Escape stops it";
        }
        self.kit.label(surface, room, SMALL, theme.quiet, &text);
    }

    fn draw_card(&mut self, surface: &mut Surface, place: Rect) {
        let (s, theme) = (self.kit.scale, design::THEME);
        surface.rounded(place, radius::CARD * s, theme.card);
    }

    fn draw_rows(&mut self, surface: &mut Surface, list: Rect) {
        let (s, theme) = (self.kit.scale, design::THEME);
        let is_free = self.is_free();
        if self.page == UPDATES {
            self.draw_system(surface, list);
        }
        let rows = self.rows();
        if rows.is_empty() {
            let text = match self.page {
                _ if !self.query.is_empty() => "Nothing fits",
                INSTALLED => "Nothing is installed yet. Discover shows what there is",
                UPDATES => "All programs are up to date",
                _ => "There are no packages here yet",
            };
            let top = self.above() * s;
            let place = Rect { y: list.y + top, height: list.height - top, ..list };
            self.kit.centered(surface, place, BODY, theme.quiet, text);
        }
        for (row, &index) in rows.iter().enumerate() {
            let place = self.row_place(row);
            if place.intersect(list).is_empty() {
                continue;
            }
            self.draw_card(surface, place);
            if self.chosen == Some(row) {
                surface.ring(place, radius::CARD * s, s, theme.accent_soft, 160);
            }
            if self.hovered == Some(Button::Row(row)) {
                design::highlight(surface, place, radius::CARD * s, HOVER / 2);
            }
            let item = &self.items[index];
            let info = item.info();
            let (name, title, summary) =
                (info.name.clone(), info.title.clone(), info.summary.clone());
            let version = match &item.installed {
                Some(old) if item.has_update() => format!("{} → {}", old.version, info.version),
                Some(old) => format!("{}, installed", old.version),
                None => info.version.to_string(),
            };
            let square = Rect { width: 76 * s, ..place };
            self.draw_icon(surface, &name, square, 50);
            let x = place.x + 80 * s;
            let line = |y: i32, height: i32| {
                Rect::new(x, place.y + y * s, place.right() - x - 130 * s, height * s)
            };
            let bold = (Weight::Semibold, 15);
            self.kit.label(surface, line(14, 24), bold, theme.text, &title);
            let after = x + (self.kit.width(&title, bold) + 10) * s;
            let label =
                Rect { x: after, width: (line(0, 0).right() - after).max(0), ..line(14, 24) };
            self.kit.label(surface, label, SMALL, theme.quiet, &version);
            self.kit.label(surface, line(38, 22), BODY, theme.quiet, &summary);
        }
        for (button, place, text, is_main) in self.buttons() {
            let is_system =
                matches!(button, Button::Do(Command::UpdateSystem | Command::OtherSystem));
            if (matches!(button, Button::Quick(_)) || is_system)
                && !place.intersect(list).is_empty()
            {
                let enabled = is_free || text == "Open";
                let hovered = self.hovered == Some(button);
                let button = Drawn { area: place, label: text, primary: is_main, enabled };
                self.kit.button(surface, &button, State { hovered, focused: false });
            }
        }
    }

    /// The card about Luxe OS itself.
    fn draw_system(&mut self, surface: &mut Surface, list: Rect) {
        let (s, theme) = (self.kit.scale, design::THEME);
        let y = list.y + 12 * s - self.scrolled;
        let place = Rect::new(list.x + 16 * s, y, list.width - 32 * s, 92 * s);
        self.draw_card(surface, place);
        self.kit.icon(surface, "logo", Rect { width: 84 * s, ..place }, 48, 255);
        let title = format!("Luxe OS {}", self.system);
        let (first, second) = match (&self.other, &self.new_system) {
            (Some((version, Other::Next)), _) => (
                format!("Luxe OS {version} is ready"),
                String::from("It starts when you restart the computer"),
            ),
            (Some((version, Other::Failed)), None) => (
                format!("Luxe OS {version} did not start"),
                String::from("This version runs as before"),
            ),
            (_, Some(entry)) => {
                let news = entry.info.news.first().cloned().unwrap_or_default();
                let kind = if entry.info.is_security { ", closes a security hole" } else { "" };
                (format!("Luxe OS {} is here{kind}", entry.info.version), news)
            }
            _ => (String::from("This is the newest version that is known"), String::new()),
        };
        let x = place.x + 88 * s;
        let line = |y: i32| Rect::new(x, place.y + y * s, place.right() - x - 250 * s, 22 * s);
        let start = if second.is_empty() { 23 } else { 13 };
        self.kit.label(surface, line(start), (Weight::Semibold, 15), theme.text, &title);
        self.kit.label(surface, line(start + 24), BODY, theme.quiet, &first);
        self.kit.label(surface, line(start + 44), SMALL, theme.quiet, &second);
    }

    fn draw_icon(&mut self, surface: &mut Surface, name: &str, place: Rect, size: i32) {
        let picture = format!("package {name}");
        let known = self.kit.has_picture(&picture);
        self.kit.icon(surface, if known { &picture } else { "package" }, place, size, 255);
    }

    fn draw_details(&mut self, surface: &mut Surface, list: Rect) {
        let (s, theme) = (self.kit.scale, design::THEME);
        let Some(item) = self.shown() else {
            // It was removed and is in no repository.
            self.details = None;
            return;
        };
        let info = item.info().clone();
        let version = match &item.installed {
            Some(old) if item.has_update() => {
                format!("Version {} is installed, {} is new", old.version, info.version)
            }
            Some(old) => format!("Version {}, installed", old.version),
            None => format!("Version {}", info.version),
        };
        let size_text = item.entry.as_ref().map(|entry| {
            format!("{} to get, {} on the disk", size(entry.length), size(entry.size))
        });
        let is_installed = item.installed.is_some();
        let needed: Vec<String> = self
            .list
            .packages
            .iter()
            .filter(|p| p.name != info.name)
            .filter_map(packages::info)
            .filter(|other| other.needs.iter().any(|need| need.name == info.name))
            .map(|other| other.title)
            .collect();
        let title_of = |name: &str| {
            let item = self.items.iter().find(|item| item.info().name == name);
            item.map_or(String::from(name), |item| item.info().title.clone())
        };
        let needs: Vec<String> =
            info.needs.iter().filter(|n| n.name != SYSTEM).map(|n| title_of(&n.name)).collect();

        let top = list.y - self.scrolled;
        let (left, width) = (list.x + 28 * s, list.width - 56 * s);
        let square = Rect::new(left, top + 20 * s, 84 * s, 84 * s);
        self.draw_icon(surface, &info.name, square, 84);
        let x = square.right() + 20 * s;
        let line =
            |y: i32, height: i32| Rect::new(x, top + y * s, list.right() - x - 28 * s, height * s);
        self.kit.label(surface, line(24, 32), (Weight::Semibold, 22), theme.text, &info.title);
        self.kit.label(surface, line(56, 22), BODY, theme.quiet, &info.summary);
        self.kit.label(surface, line(78, 22), SMALL, theme.quiet, &version);

        let mut y = 124;
        let rights = right_indexes(info.rights);
        let row = |y: i32, height: i32| Rect::new(left, top + y * s, width, height * s);
        let heading = (Weight::Semibold, 15);
        if info.kind == Kind::Program {
            self.kit.label(surface, row(y, 24), heading, theme.text, "What it may do");
            y += 26;
            if rights.is_empty() {
                let text = "Nothing but show a window and keep its own settings";
                self.kit.label(surface, row(y, 28), BODY, theme.quiet, text);
                y += 36;
            }
        }
        let places = self.right_places();
        for (place, &index) in places.iter().zip(&rights) {
            let mut one = Rights::default();
            if let Some(right) = one.get_mut(Rights::NAMES[index]) {
                *right = true;
            }
            let words = describe(one).first().copied().unwrap_or("");
            self.draw_card(surface, row(y, 38));
            let label = Rect { x: left + 14 * s, ..row(y, 38) };
            self.kit.label(surface, label, BODY, theme.text, words);
            if is_installed {
                let is_taken = self.taken.get_mut(Rights::NAMES[index]).is_some_and(|t| *t);
                let place = place.1;
                let color = if is_taken { theme.raised } else { theme.accent };
                surface.rounded(place, place.height / 2, color);
                let knob = 16 * s;
                let at = if is_taken { place.x + 3 * s } else { place.right() - 3 * s - knob };
                let knob = Rect::new(at, place.y + 3 * s, knob, knob);
                surface.rounded(knob, knob.height / 2, palette::PLATINUM_WHITE);
            }
            y += 44;
        }
        y += 8;
        let mut paragraphs: Vec<(&str, Vec<String>)> = vec![("About", info.about.clone())];
        let mut facts = Vec::new();
        facts.extend(size_text);
        if let Some(command) = info.commands.first() {
            facts.push(format!("Type {command} in the Terminal"));
        }
        if !needs.is_empty() {
            facts.push(format!("Needs {}, which comes along", needs.join(", ")));
        }
        if !needed.is_empty() {
            facts.push(format!("Needed by {}", needed.join(", ")));
        }
        paragraphs.push(("Details", facts));
        let news = if info.news.is_empty() { Vec::new() } else { info.news.clone() };
        paragraphs.push(("New in this version", news));
        for (title, texts) in paragraphs.into_iter().filter(|(_, texts)| !texts.is_empty()) {
            self.kit.label(surface, row(y, 24), heading, theme.text, title);
            y += 27;
            for text in texts {
                for text in wrap(&mut self.kit, &text, BODY, width / s) {
                    self.kit.label(surface, row(y, 21), BODY, theme.quiet, &text);
                    y += 21;
                }
                y += 3;
            }
            y += 14;
        }
        self.length = (y + 12) * s;
    }
}

type Placed = (Button, Rect, String, bool);

/// Places buttons next to each other, from right to left.
fn line(
    all: &mut Vec<Placed>,
    kit: &mut Kit,
    right: &mut i32,
    y: i32,
    texts: &[(Button, &str, bool)],
) {
    let s = kit.scale;
    for &(button, text, is_main) in texts {
        let width = (kit.width(text, (Weight::Medium, 14)) + 32) * s;
        *right -= width;
        all.push((button, Rect::new(*right, y, width, 34 * s), text.into(), is_main));
        *right -= 8 * s;
    }
}

/// Places in `Rights::NAMES`.
fn right_indexes(mut rights: Rights) -> Vec<usize> {
    let names = Rights::NAMES.iter().enumerate();
    names.filter(|(_, name)| rights.get_mut(name).is_some_and(|r| *r)).map(|(i, _)| i).collect()
}
