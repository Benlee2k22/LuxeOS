//! Files: folders, the computer and the bin.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use luxe_graphics::{Damage, Rect, Surface};
use luxe_programs::settings::{
    self, BIN, DOCUMENTS, MUSIC, PICTURES, Settings, Shortcut, ago, file_icon,
};
use luxe_programs::toolkit::{Button as Drawn, Dialog, Kit, Popup, Reply, State};
use luxe_programs::transfer::{Transfer, move_all};
use luxe_programs::{child, size};
use luxe_sdk::abi::{Info, Key, Modifiers};
use luxe_sdk::system::{Report, report};
use luxe_sdk::{Error, arguments, files, time};
use luxe_ui::Weight;
use luxe_ui::design::{self, HOVER, SELECTED, radius};
use luxe_window::{Action, Content, Event, Window};

luxe_sdk::program!(main);

const SIDE: i32 = 178;
const BAR: i32 = 56;
const ROW: i32 = 44;
const LINE: i32 = 22;
const DOUBLE_CLICK: u64 = 400_000;

enum Page {
    Computer(Vec<(String, String)>),
    Folder(Vec<(String, Info)>),
    /// Something that cannot be shown, with the reason.
    Problem(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Back,
    Up,
    Side(usize),
    Row(usize),
    Do(Command),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Open,
    NewFolder,
    Rename,
    Cut,
    Copy,
    Paste,
    AddToDesktop,
    MoveToBin,
    Restore,
    DeleteForGood,
    EmptyBin,
}

/// Answers to questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Create,
    Rename,
    DeleteForGood,
    EmptyBin,
    Cancel,
}

const STICK: &str = "/usb";

/// The last one only shows while a USB stick is plugged in.
const PLACES: [(&str, &str, &str); 8] = [
    ("This PC", "computer", "computer"),
    ("Files", "files", "/"),
    ("Documents", "files", DOCUMENTS),
    ("Pictures", "files", PICTURES),
    ("Music", "files", MUSIC),
    ("System", "files", "/system"),
    ("Bin", "bin", BIN),
    ("USB stick", "usb", STICK),
];

/// Folders that have to stay where they are.
const NEEDED: [&str; 6] = ["/system", STICK, "/programs", "/settings", "/temporary", BIN];

/// How often to look for a USB stick, in microseconds.
const LOOK_FOR_STICK: u64 = 1_000_000;

/// Whether a path is a folder or something inside of it.
fn is_in(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

struct App {
    kit: Kit,
    /// A path, or `computer`.
    place: String,
    before: Vec<String>,
    page: Page,
    chosen: Option<usize>,
    hovered: Option<Button>,
    /// First visible row or line, in pixels.
    scrolled: i32,
    message: String,
    last_click: (u64, usize),
    size: (i32, i32),
    dialog: Option<Dialog<Answer>>,
    popup: Option<Popup<Command>>,
    transfer: Option<Transfer>,
    /// The last thing that was cut shows weaker.
    cut: Option<String>,
    has_stick: bool,
}

fn main() {
    if let Err(e) = run() {
        luxe_programs::explain_window_error(e);
    }
}

fn run() -> Result<(), Error> {
    let place = arguments().next().unwrap_or("/".into());
    let mut app = App {
        kit: Kit::new()?,
        place: String::new(),
        before: Vec::new(),
        page: Page::Problem(String::new()),
        chosen: None,
        hovered: None,
        scrolled: 0,
        message: String::new(),
        last_click: (0, 0),
        size: (0, 0),
        dialog: None,
        popup: None,
        transfer: None,
        cut: None,
        has_stick: files::info(STICK).is_ok(),
    };
    let file = app.open(&place);
    let mut window = Window::open("files", &app.title(), (860, 540), (560, 320))?;
    if let Some(file) = file {
        window.open_path(&file)?;
    }
    let mut title = app.title();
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
        // Wait for something that makes a difference.
        let mut until = None;
        let mut changed = false;
        while !changed || until.is_some() {
            let wait = if app.transfer.is_some() { Some(0) } else { until };
            let Some(event) = window.next_event(wait.or(Some(time() + LOOK_FOR_STICK)))? else {
                if wait.is_some() {
                    app.go_on();
                } else if !app.look_for_stick() {
                    continue;
                }
                break;
            };
            (app.size, app.kit.scale) = (window.size(), window.scale);
            changed |= match event {
                Event::Close => {
                    if let Some(transfer) = app.transfer.take() {
                        transfer.cancel();
                    }
                    return Ok(());
                }
                Event::Configure { .. } => true,
                Event::Pointer { x, y, action } => app.pointer(x, y, action, &window)?,
                Event::Key { key, modifiers } => app.key(key, modifiers, &window)?,
                Event::Clipboard(..) => {
                    app.paste(window.take_clipboard());
                    true
                }
                Event::Frame => false,
            };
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
            STICK => "USB stick".into(),
            path => path.rsplit('/').next().unwrap_or(path).into(),
        }
    }

    /// Whether a USB stick was plugged in or pulled out.
    fn look_for_stick(&mut self) -> bool {
        let has_stick = files::info(STICK).is_ok();
        let has_changed = core::mem::replace(&mut self.has_stick, has_stick) != has_stick;
        if has_changed && !has_stick && is_in(&self.place, STICK) {
            self.open("/");
            self.message = "The USB stick was pulled out".into();
        } else if has_changed && self.place == "/" {
            self.load();
        }
        has_changed
    }

    /// Goes to a folder. Returns the path if it is a file, for another program.
    fn open(&mut self, place: &str) -> Option<String> {
        let place = match place {
            "computer" => place.into(),
            path => match path.trim_end_matches('/') {
                "" => "/".into(),
                path => String::from(path),
            },
        };
        if [DOCUMENTS, PICTURES, MUSIC].contains(&place.as_str()) {
            // Without a working disk, listing it says what is wrong.
            let _ = settings::make_folder(&place);
        }
        let file = files::info(&place).is_ok_and(|info| !info.is_folder()).then(|| place.clone());
        let place = match &file {
            // Show the folder around it, for a window that has just started.
            Some(file) if self.place.is_empty() => folder_of(file).into(),
            Some(_) => return file,
            None => place,
        };
        if !self.place.is_empty() && place != self.place {
            self.before.push(core::mem::take(&mut self.place));
        }
        self.place = place;
        self.message.clear();
        self.load();
        file
    }

    /// Reads the current place again.
    fn load(&mut self) {
        (self.chosen, self.scrolled) = (None, 0);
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
            Err(e) => Page::Problem(format!("Cannot open this place: {e}")),
        };
    }

    /// Reads the place again and chooses something in it.
    fn load_and_choose(&mut self, name: &str) {
        self.load();
        if let Page::Folder(items) = &self.page {
            self.chosen = items.iter().position(|(other, _)| other == name);
        }
        self.reveal();
    }

    fn list_area(&self) -> Rect {
        let s = self.kit.scale;
        Rect::new(SIDE * s, BAR * s, self.size.0 - SIDE * s, self.size.1 - (BAR + 34) * s)
    }

    /// Height of everything in the list.
    fn length(&self) -> i32 {
        let s = self.kit.scale;
        match &self.page {
            Page::Computer(lines) => (110 + lines.len() as i32 * 32) * s,
            Page::Folder(items) => (items.len() as i32 * ROW + 16) * s,
            Page::Problem(_) => 0,
        }
    }

    fn scroll(&mut self, by: i32) -> bool {
        let most = (self.length() - self.list_area().height).max(0);
        let new = (self.scrolled + by * self.kit.scale).clamp(0, most);
        core::mem::replace(&mut self.scrolled, new) != new
    }

    fn row_place(&self, index: usize) -> Rect {
        let (s, list) = (self.kit.scale, self.list_area());
        let y = list.y + 8 * s + index as i32 * ROW * s - self.scrolled;
        Rect::new(list.x + 12 * s, y, list.width - 24 * s, ROW * s - 2 * s)
    }

    fn can_change(&self) -> bool {
        let is_fixed = ["/system", STICK].iter().any(|place| is_in(&self.place, place));
        matches!(self.page, Page::Folder(_)) && !is_fixed
    }

    fn buttons(&mut self) -> Vec<(Button, Rect, String)> {
        let (s, can_change) = (self.kit.scale, self.can_change());
        let small = |x: i32| Rect::new(x * s, 11 * s, 34 * s, 34 * s);
        let mut all = Vec::from([
            (Button::Back, small(SIDE + 12), String::new()),
            (Button::Up, small(SIDE + 50), String::new()),
        ]);
        let mut right = self.size.0 - 14 * s;
        let mut add = |command: Command, text: &str| {
            let width = self.kit.width(text, (Weight::Medium, 14)) + 28;
            right -= width * s;
            all.push((
                Button::Do(command),
                Rect::new(right, 11 * s, width * s, 34 * s),
                text.into(),
            ));
            right -= 8 * s;
        };
        match (self.place == BIN, self.chosen) {
            (true, Some(_)) => {
                add(Command::EmptyBin, "Empty the bin");
                add(Command::Restore, "Restore");
            }
            (true, None) if !matches!(&self.page, Page::Folder(items) if items.is_empty()) => {
                add(Command::EmptyBin, "Empty the bin");
            }
            (false, Some(_)) if can_change => {
                add(Command::MoveToBin, "Move to bin");
                add(Command::Rename, "Rename");
                add(Command::NewFolder, "New folder");
            }
            (false, None) if can_change => add(Command::NewFolder, "New folder"),
            _ => {}
        }
        for (index, place) in PLACES.iter().enumerate() {
            if place.2 == STICK && !self.has_stick {
                continue;
            }
            let place = Rect::new(10 * s, (16 + 42 * index as i32) * s, (SIDE - 20) * s, 38 * s);
            all.push((Button::Side(index), place, String::new()));
        }
        all
    }

    fn at(&mut self, x: i32, y: i32) -> Option<Button> {
        let button = self.buttons().iter().find(|(_, place, _)| place.contains(x, y)).map(|b| b.0);
        button.or_else(|| {
            let Page::Folder(items) = &self.page else { return None };
            if !self.list_area().contains(x, y) {
                return None;
            }
            let from_top = y - self.row_place(0).y;
            let index = usize::try_from(from_top.div_euclid(ROW * self.kit.scale)).ok()?;
            (index < items.len()).then_some(Button::Row(index))
        })
    }

    /// Returns whether the picture has to change.
    fn pointer(&mut self, x: i32, y: i32, action: Action, window: &Window) -> Result<bool, Error> {
        if let Some(dialog) = &mut self.dialog {
            return Ok(match dialog.pointer(&mut self.kit, self.size, (x, y, action)) {
                Reply::Chosen(answer) => {
                    self.answer(answer);
                    true
                }
                Reply::Nothing => false,
                _ => true,
            });
        }
        if let Some(popup) = &mut self.popup {
            match popup.pointer(x, y, action) {
                Reply::Nothing => return Ok(false),
                Reply::Changed => {}
                Reply::Chosen(command) => {
                    self.popup = None;
                    self.command(command, window)?;
                }
                Reply::Dismissed => self.popup = None,
            }
            return Ok(true);
        }
        Ok(match action {
            Action::Move | Action::Leave => {
                let new = if action == Action::Leave { None } else { self.at(x, y) };
                core::mem::replace(&mut self.hovered, new) != new
            }
            Action::Wheel(steps) => self.scroll(steps * 66),
            Action::Press(0) => {
                match self.at(x, y) {
                    Some(Button::Row(index)) => self.click_row(index, window)?,
                    Some(button) => self.press(button, window)?,
                    None if self.list_area().contains(x, y) => self.chosen = None,
                    None => {}
                }
                true
            }
            Action::Press(1) if self.list_area().contains(x, y) => {
                self.chosen = match self.at(x, y) {
                    Some(Button::Row(index)) => Some(index),
                    _ => None,
                };
                let items = self.menu();
                if !items.is_empty() {
                    self.popup = Some(Popup::new(&mut self.kit, items, (x, y), self.size));
                }
                true
            }
            _ => false,
        })
    }

    fn menu(&self) -> Vec<Option<(String, Command)>> {
        let item = |name: &str, command| Some((name.into(), command));
        let in_folder = matches!(self.page, Page::Folder(_));
        match (self.place == BIN, self.chosen.is_some(), self.can_change()) {
            (true, true, _) => vec![
                item("Restore", Command::Restore),
                item("Delete for good", Command::DeleteForGood),
            ],
            (true, false, _) => vec![item("Empty the bin", Command::EmptyBin)],
            (_, true, true) => vec![
                item("Open", Command::Open),
                None,
                item("Cut", Command::Cut),
                item("Copy", Command::Copy),
                item("Paste", Command::Paste),
                None,
                item("Rename", Command::Rename),
                item("Add to desktop", Command::AddToDesktop),
                None,
                item("Move to bin", Command::MoveToBin),
            ],
            (_, true, false) => vec![
                item("Open", Command::Open),
                item("Copy", Command::Copy),
                item("Add to desktop", Command::AddToDesktop),
            ],
            (_, false, true) if in_folder => {
                vec![item("New folder", Command::NewFolder), item("Paste", Command::Paste)]
            }
            _ => vec![],
        }
    }

    fn click_row(&mut self, index: usize, window: &Window) -> Result<(), Error> {
        let now = time();
        let (before, last) = self.last_click;
        self.last_click = (now, index);
        if self.chosen == Some(index) && last == index && now - before < DOUBLE_CLICK {
            self.last_click = (0, 0);
            self.open_chosen(window)?;
        } else {
            self.chosen = Some(index);
        }
        Ok(())
    }

    fn chosen_path(&self) -> Option<String> {
        let Page::Folder(items) = &self.page else { return None };
        let (name, _) = items.get(self.chosen?)?;
        Some(child(&self.place, name))
    }

    fn open_chosen(&mut self, window: &Window) -> Result<(), Error> {
        if self.place == BIN {
            self.message = "Restore this first to open it".into();
            return Ok(());
        }
        let file = self.chosen_path().and_then(|path| self.open(&path));
        file.map_or(Ok(()), |file| window.open_path(&file))
    }

    fn press(&mut self, button: Button, window: &Window) -> Result<(), Error> {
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
                    let below = name_of(&self.place).to_string();
                    let above = folder_of(&self.place).to_string();
                    self.open(&above);
                    self.load_and_choose(&below);
                }
            }
            Button::Do(command) => self.command(command, window)?,
            Button::Side(index) => _ = self.open(PLACES[index].2),
            Button::Row(_) => {}
        }
        Ok(())
    }

    fn command(&mut self, command: Command, window: &Window) -> Result<(), Error> {
        self.message.clear();
        let path = self.chosen_path();
        let name = path.as_deref().map_or("", name_of).to_string();
        match command {
            Command::Open => self.open_chosen(window)?,
            Command::Paste => {
                if self.can_change() && self.place != BIN {
                    window.request_clipboard()?;
                }
            }
            Command::NewFolder => {
                let name = settings::free_name(&self.place, "New folder");
                let buttons = vec![("Create", Answer::Create), ("Cancel", Answer::Cancel)];
                self.dialog =
                    Some(Dialog::new("New folder", "What is its name?", buttons).with_field(&name));
            }
            Command::EmptyBin => {
                let buttons = vec![("Delete all", Answer::EmptyBin), ("Cancel", Answer::Cancel)];
                let text = "Everything in it is deleted for good.";
                self.dialog = Some(Dialog::new("Empty the bin?", text, buttons));
            }
            _ if path.is_none() => {}
            Command::Rename | Command::Cut | Command::MoveToBin
                if path.as_deref().is_some_and(|path| NEEDED.contains(&path)) =>
            {
                self.message = format!("Luxe OS needs the folder {name}");
            }
            Command::Rename => {
                let buttons = vec![("Rename", Answer::Rename), ("Cancel", Answer::Cancel)];
                let dialog = Dialog::new("Rename", "What is the new name?", buttons);
                self.dialog = Some(dialog.with_field(&name));
            }
            Command::DeleteForGood => {
                let buttons = vec![("Delete", Answer::DeleteForGood), ("Cancel", Answer::Cancel)];
                let title = format!("Delete {name}?");
                self.dialog =
                    Some(Dialog::new(&title, "It cannot be restored after this.", buttons));
            }
            Command::Cut | Command::Copy => {
                let path = path.unwrap_or_default();
                let is_cut = command == Command::Cut;
                let kind = if is_cut { Content::MoveFiles } else { Content::CopyFiles };
                window.copy(kind, &path)?;
                self.cut = is_cut.then_some(path);
                self.message = match is_cut {
                    true => format!("{name} moves to where you paste it"),
                    false => format!("{name} is on the clipboard"),
                };
            }
            Command::AddToDesktop => {
                self.add_to_desktop(path.unwrap_or_default());
                window.reload_desktop()?;
            }
            Command::Restore => {
                let result = settings::restore(&name);
                self.load();
                self.message = match result {
                    Ok(path) => format!("{name} is back in {}", readable(folder_of(&path))),
                    Err(e) => format!("Cannot restore {name}: {e}"),
                };
            }
            Command::MoveToBin => {
                let result = settings::move_to_bin(&path.unwrap_or_default());
                self.load();
                self.message = match result {
                    Ok(()) => format!("{name} is in the bin"),
                    Err(e) => format!("Cannot move {name} to the bin: {e}"),
                };
            }
        }
        Ok(())
    }

    fn add_to_desktop(&mut self, target: String) {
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

    fn answer(&mut self, answer: Answer) {
        let Some(dialog) = &mut self.dialog else { return };
        let typed = dialog.typed().to_string();
        let path = self.chosen_path();
        let old = path.as_deref().map_or("", name_of).to_string();
        let Some(dialog) = &mut self.dialog else { return };
        match answer {
            Answer::Cancel => {}
            Answer::Create | Answer::Rename => {
                let target = child(&self.place, &typed);
                if answer == Answer::Rename && typed == old {
                    self.dialog = None;
                    return;
                }
                let result = match () {
                    () if typed.is_empty() => Err("Type a name first".to_string()),
                    () if typed.contains('/') => Err("A name cannot contain /".into()),
                    // Upper and lower case may differ from the old name.
                    () if files::info(&target).is_ok()
                        && !(answer == Answer::Rename && typed.eq_ignore_ascii_case(&old)) =>
                    {
                        Err("This name is taken".into())
                    }
                    () if answer == Answer::Create => {
                        files::create_folder(&target).map_err(|e| e.to_string())
                    }
                    () => {
                        files::rename(&path.unwrap_or_default(), &target).map_err(|e| e.to_string())
                    }
                };
                if let Err(problem) = result {
                    dialog.problem = problem;
                    return;
                }
                self.load_and_choose(&typed);
            }
            Answer::DeleteForGood => {
                let result = settings::delete_from_bin(&old);
                self.load();
                self.message = match result {
                    Ok(()) => format!("{old} is deleted"),
                    Err(e) => format!("Cannot delete {old}: {e}"),
                };
            }
            Answer::EmptyBin => {
                let result = settings::empty_bin();
                self.load();
                self.message = match result {
                    Ok(()) => "The bin is empty".into(),
                    Err(e) => format!("Cannot empty the bin: {e}"),
                };
            }
        }
        self.dialog = None;
    }

    /// Takes over what the clipboard had.
    fn paste(&mut self, content: Option<(Content, String)>) {
        let Some((kind, text)) = content else { return };
        if let Some(dialog) = &mut self.dialog {
            if let (Some((typed, cursor)), Content::Text) = (&mut dialog.field, kind) {
                cursor.insert(typed, text.lines().next().unwrap_or(""));
            }
            return;
        }
        if !self.can_change() || self.place == BIN || self.transfer.is_some() {
            return;
        }
        let paths: Vec<String> = text.lines().map(String::from).collect();
        match kind {
            Content::Text => self.message = "The clipboard has a text and no files".into(),
            Content::CopyFiles => match Transfer::new(&paths, &self.place) {
                Ok(transfer) => self.transfer = Some(transfer),
                Err(e) => self.message = format!("Cannot copy: {e}"),
            },
            Content::MoveFiles => {
                self.cut = None;
                match move_all(&paths, &self.place) {
                    Ok(names) => {
                        self.load_and_choose(names.first().map_or("", String::as_str));
                        self.message = "Moved".into();
                    }
                    Err(Error::NotFound) => self.message = "This has already been moved".into(),
                    Err(e) => self.message = format!("Cannot move: {e}"),
                }
            }
        }
    }

    /// Copies the next piece of a file.
    fn go_on(&mut self) {
        let Some(transfer) = &mut self.transfer else { return };
        let result = transfer.step();
        let percent = transfer.done * 100 / transfer.total.max(1);
        self.message = format!("Copying, {percent}% of {}. Escape stops it.", size(transfer.total));
        if let Ok(false) = result {
            return;
        }
        let Some(transfer) = self.transfer.take() else { return };
        let name = transfer.names.first().cloned().unwrap_or_default();
        if result.is_err() {
            transfer.cancel();
        }
        self.load_and_choose(&name);
        self.message = match result {
            Ok(_) => "Copied".into(),
            Err(e) => format!("Cannot copy: {e}"),
        };
    }

    /// Scrolls until the chosen row is visible.
    fn reveal(&mut self) {
        let Some(index) = self.chosen else { return };
        let (row, list) = (self.row_place(index), self.list_area());
        let below = (row.bottom() + 8 * self.kit.scale - list.bottom()).max(0);
        let above = (list.y + 8 * self.kit.scale - row.y).max(0);
        self.scroll((below - above) / self.kit.scale);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers, window: &Window) -> Result<bool, Error> {
        if let Some(dialog) = &mut self.dialog {
            if key == Key::Control('v') {
                window.request_clipboard()?;
                return Ok(false);
            }
            return Ok(match dialog.key(key, modifiers) {
                Reply::Nothing => false,
                Reply::Changed => true,
                Reply::Chosen(answer) => {
                    self.answer(answer);
                    true
                }
                Reply::Dismissed => {
                    self.dialog = None;
                    true
                }
            });
        }
        if let Some(popup) = &mut self.popup {
            match popup.key(key) {
                Reply::Nothing => return Ok(false),
                Reply::Changed => {}
                Reply::Chosen(command) => {
                    self.popup = None;
                    self.command(command, window)?;
                }
                Reply::Dismissed => self.popup = None,
            }
            return Ok(true);
        }
        if key == Key::Escape
            && let Some(transfer) = self.transfer.take()
        {
            transfer.cancel();
            self.load();
            self.message = "Stopped copying".into();
            return Ok(true);
        }
        let can_change = self.can_change();
        let in_bin = self.place == BIN;
        let command = match key {
            Key::Control('c') if !in_bin => Command::Copy,
            Key::Control('x') if can_change && !in_bin => Command::Cut,
            Key::Control('v') => Command::Paste,
            Key::Control('n') if can_change && !in_bin => Command::NewFolder,
            Key::Function(2) if can_change && !in_bin => Command::Rename,
            Key::Delete if in_bin => Command::DeleteForGood,
            Key::Delete if can_change => Command::MoveToBin,
            Key::Enter => Command::Open,
            _ => return self.move_with(key, window),
        };
        self.command(command, window)?;
        Ok(true)
    }

    /// Keys that lead to another row or place.
    fn move_with(&mut self, key: Key, window: &Window) -> Result<bool, Error> {
        let count = if let Page::Folder(items) = &self.page { items.len() } else { 0 };
        let page = self.list_area().height / self.kit.scale - ROW;
        Ok(match key {
            Key::Down | Key::Up if count > 0 => {
                let last = count - 1;
                let new = match (self.chosen, key) {
                    (None, Key::Down) => 0,
                    (None, _) => last,
                    (Some(index), Key::Down) => (index + 1).min(last),
                    (Some(index), _) => index.saturating_sub(1),
                };
                self.chosen = Some(new);
                self.reveal();
                true
            }
            Key::Down => self.scroll(LINE),
            Key::Up => self.scroll(-LINE),
            Key::PageDown => self.scroll(page),
            Key::PageUp => self.scroll(-page),
            Key::Backspace => {
                self.press(Button::Up, window)?;
                true
            }
            Key::Left => {
                self.press(Button::Back, window)?;
                true
            }
            Key::Character(letter) if count > 0 => {
                // Typing goes to the next name with this letter.
                let Page::Folder(items) = &self.page else { return Ok(false) };
                let start = self.chosen.map_or(0, |index| index + 1);
                let found = (0..count).map(|step| (start + step) % count).find(|&index| {
                    let first = items[index].0.chars().next();
                    first.is_some_and(|c| c.to_lowercase().eq(letter.to_lowercase()))
                });
                self.chosen = found.or(self.chosen);
                self.reveal();
                true
            }
            Key::Function(5) => {
                self.load();
                true
            }
            _ => false,
        })
    }

    fn draw(&mut self, surface: &mut Surface) {
        let (s, theme) = (self.kit.scale, design::THEME);
        let (width, height) = self.size;
        surface.fill(surface.bounds(), theme.background);
        surface.fill(Rect::new(0, 0, SIDE * s, height), theme.card);
        let body = (Weight::Regular, 14 * s as u16);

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
                    self.kit.icon(surface, icon, square, 22, 255);
                    let x = place.x + 44 * s;
                    let label = Rect { x, width: place.right() - x, ..place };
                    design::label(surface, &mut self.kit.fonts, label, body, theme.text, name);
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
                    self.kit.icon(surface, name, place, 20, if is_useful { 235 } else { 80 });
                }
                _ => {
                    let label = text.clone();
                    let button = Drawn { area: place, label, primary: false, enabled: true };
                    let state = State { hovered: is_hovered, focused: false };
                    self.kit.button(surface, &button, state);
                }
            }
        }
        let texts = self.buttons();
        let first = texts.iter().filter(|b| !b.2.is_empty()).map(|b| b.1.x).min();
        let path = match self.place.as_str() {
            "computer" => "This PC".into(),
            path => readable(path),
        };
        let x = (SIDE + 96) * s;
        let place = Rect::new(x, 0, first.unwrap_or(width) - x - 12 * s, BAR * s);
        let bold = (Weight::Semibold, 15 * s as u16);
        design::label(surface, &mut self.kit.fonts, place, bold, theme.text, &path);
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
            _ => String::new(),
        };
        let small = (Weight::Regular, 13 * s as u16);
        design::label(surface, &mut self.kit.fonts, foot, small, theme.quiet, &text);

        if let Some(popup) = self.popup.take() {
            popup.draw(surface, &mut self.kit);
            self.popup = Some(popup);
        }
        if let Some(dialog) = self.dialog.take() {
            dialog.draw(surface, &mut self.kit, self.size);
            self.dialog = Some(dialog);
        }
    }

    fn draw_page(&mut self, surface: &mut Surface, list: Rect) {
        let (s, theme) = (self.kit.scale, design::THEME);
        let body = (Weight::Regular, 14 * s as u16);
        // Take the page out for a moment, so that icons can be loaded.
        let page = core::mem::replace(&mut self.page, Page::Problem(String::new()));
        match &page {
            Page::Folder(items) => {
                if items.is_empty() {
                    let text =
                        if self.place == BIN { "The bin is empty" } else { "This folder is empty" };
                    design::centered(surface, &mut self.kit.fonts, list, body, theme.quiet, text);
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
                    let icon = if info.is_folder() { "files" } else { file_icon(name) };
                    let is_cut = self.cut.as_deref() == Some(child(&self.place, name).as_str());
                    let opacity = if is_cut { 110 } else { 255 };
                    let square = Rect { width: 48 * s, ..place };
                    self.kit.icon(surface, icon, square, 28, opacity);
                    let right = place.right() - 14 * s;
                    let part = |from: i32, to: i32| Rect { x: from, width: to - from, ..place };
                    let label = part(place.x + 52 * s, right - 200 * s);
                    design::label(surface, &mut self.kit.fonts, label, body, theme.text, name);
                    if !info.is_folder() {
                        let text = size(info.size);
                        let label = part(right - 190 * s, right - 105 * s);
                        design::label(
                            surface,
                            &mut self.kit.fonts,
                            label,
                            body,
                            theme.quiet,
                            &text,
                        );
                    }
                    let label = part(right - 95 * s, right);
                    let time = ago(info.modified);
                    design::label(surface, &mut self.kit.fonts, label, body, theme.quiet, &time);
                }
            }
            Page::Computer(lines) => {
                let top = list.y - self.scrolled;
                let square = Rect::new(list.x + 24 * s, top + 16 * s, 72 * s, 72 * s);
                self.kit.icon(surface, "computer", square, 72, 255);
                let name = Rect::new(square.right() + 18 * s, top + 16 * s, 400 * s, 72 * s);
                let font = (Weight::Semibold, 22 * s as u16);
                design::label(surface, &mut self.kit.fonts, name, font, theme.text, "This PC");
                for (index, (name, value)) in lines.iter().enumerate() {
                    let y = top + (104 + index as i32 * 32) * s;
                    let left = Rect::new(list.x + 28 * s, y, 130 * s, 32 * s);
                    design::label(surface, &mut self.kit.fonts, left, body, theme.quiet, name);
                    let x = left.right();
                    let right = Rect { x, width: list.right() - x - 20 * s, ..left };
                    design::label(surface, &mut self.kit.fonts, right, body, theme.text, value);
                }
            }
            Page::Problem(text) => {
                design::centered(surface, &mut self.kit.fonts, list, body, theme.quiet, text);
            }
        }
        self.page = page;
    }
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn folder_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) | None => "/",
        Some((folder, _)) => folder,
    }
}

/// A path the way people read it.
fn readable(path: &str) -> String {
    let path = match path.strip_prefix(STICK) {
        Some(rest) if is_in(path, STICK) => format!("USB stick{rest}"),
        _ => path.into(),
    };
    match path.trim_matches('/') {
        "" => "Files".into(),
        path => path.replace('/', "  ›  "),
    }
}
