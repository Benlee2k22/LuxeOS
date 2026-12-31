//! Notes: writes and changes texts.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use luxe_graphics::{Damage, Rect, Surface};
use luxe_programs::settings::{self, DOCUMENTS};
use luxe_programs::toolkit::{Button, Dialog, Kit, Popup, Reply, State, draw_field};
use luxe_programs::{child, size};
use luxe_sdk::abi::{Key, Modifiers};
use luxe_sdk::{Error, arguments, files, time};
use luxe_ui::Weight;
use luxe_ui::design;
use luxe_ui::document::{Document, Measure};
use luxe_ui::editing::{Cursor, Edited};
use luxe_window::{Action, Content, Event, PointerShape, Window};

luxe_sdk::program!(main);

const BAR: i32 = 50;
const FOOT: i32 = 30;
const LINE: i32 = 24;
const SIZE: u16 = 15;
const MARGIN: i32 = 28;
/// Longer texts would make every key slow.
const LARGEST: u64 = 2 << 20;
const DOUBLE_CLICK: u64 = 400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    New,
    Open,
    Save,
    SaveAs,
    Find,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Answers to questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    SaveFirst,
    Discard,
    Cancel,
    /// The typed name is right.
    Name,
}

/// What follows once the text is safe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Close,
    New,
}

struct Notes {
    kit: Kit,
    document: Document,
    /// Empty for a text without a file.
    path: String,
    /// Version of the document that is on the disk.
    saved: u64,
    /// Files from other systems can end their lines with two characters.
    has_returns: bool,
    size: (i32, i32),
    /// Width that the lines were made for, and the scale.
    arranged: (i32, i32),
    scrolled: i32,
    hovered: Option<Command>,
    dialog: Option<Dialog<Answer>>,
    next: Option<Next>,
    popup: Option<Popup<Command>>,
    /// What is searched for, while the bar for it is open.
    search: Option<(String, Cursor)>,
    message: String,
    is_selecting: bool,
    held_bar: Option<i32>,
    last_click: (u64, usize),
    is_active: bool,
    is_over: bool,
}

fn main() {
    if let Err(e) = run() {
        luxe_programs::explain_window_error(e);
    }
}

fn run() -> Result<(), Error> {
    let mut app = Notes {
        kit: Kit::new()?,
        document: Document::default(),
        path: String::new(),
        saved: 0,
        has_returns: false,
        size: (0, 0),
        arranged: (0, 0),
        scrolled: 0,
        hovered: None,
        dialog: None,
        next: None,
        popup: None,
        search: None,
        message: String::new(),
        is_selecting: false,
        held_bar: None,
        last_click: (0, 0),
        is_active: true,
        is_over: false,
    };
    if let Some(path) = arguments().next() {
        app.open(&path);
    }
    let mut title = app.title();
    let mut window = Window::open("notes", &title, (780, 560), (460, 300))?;
    while !app.is_over {
        (app.size, app.kit.scale) = (window.size(), window.scale);
        app.arrange();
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
            let Some(event) = window.next_event(until)? else { break };
            (app.size, app.kit.scale) = (window.size(), window.scale);
            app.arrange();
            has_changed |= app.handle(event, &mut window)?;
            if has_changed {
                until = Some(0);
            }
            if app.is_over {
                break;
            }
        }
    }
    Ok(())
}

impl Notes {
    fn name(&self) -> &str {
        match self.path.as_str() {
            "" => "New note",
            path => path.rsplit('/').next().unwrap_or(path),
        }
    }

    fn title(&self) -> String {
        format!("{}{}", self.name(), if self.is_changed() { " •" } else { "" })
    }

    fn is_changed(&self) -> bool {
        self.document.version() != self.saved
    }

    fn open(&mut self, path: &str) {
        let result = match files::info(path) {
            Ok(info) if info.size > LARGEST => {
                Err(format!("This file is too large for Notes: {}", size(info.size)))
            }
            _ => files::read(path).map_err(|e| format!("Cannot open {path}: {e}")),
        };
        let text = result.and_then(|bytes| {
            let text = String::from_utf8(bytes).ok().filter(|text| !text.contains('\0'));
            text.ok_or_else(|| "This file is not a text".into())
        });
        match text {
            Ok(text) => {
                self.has_returns = text.contains("\r\n");
                self.document = Document::new(text.replace("\r\n", "\n"));
                self.saved = self.document.version();
                self.path = path.into();
                self.arranged = (0, 0);
                if !path.starts_with("/system") {
                    settings::remember_recent(path);
                }
            }
            Err(problem) => self.message = problem,
        }
    }

    fn save(&mut self, path: &str) -> bool {
        let mut text = self.document.text().to_string();
        if self.has_returns {
            text = text.replace('\n', "\r\n");
        }
        // The new text first gets a name of its own. If something goes wrong,
        // the old one is still there.
        let temporary = format!("{path}.new");
        let result =
            settings::write_file(&temporary, text).and_then(|()| match files::remove(path) {
                Ok(()) | Err(Error::NotFound) => files::rename(&temporary, path),
                Err(e) => Err(e),
            });
        match result {
            Ok(()) => {
                self.path = path.into();
                self.saved = self.document.version();
                self.message = "Saved".into();
                settings::remember_recent(path);
                self.go_on();
                true
            }
            Err(e) => {
                let _ = files::remove(&temporary);
                self.message = format!("Cannot save: {e}");
                self.next = None;
                false
            }
        }
    }

    /// Does what had to wait until the text was safe.
    fn go_on(&mut self) {
        match self.next.take() {
            Some(Next::Close) => self.is_over = true,
            Some(Next::New) => {
                self.document = Document::default();
                self.saved = self.document.version();
                self.path.clear();
                self.message.clear();
                self.has_returns = false;
                self.arranged = (0, 0);
                self.scrolled = 0;
            }
            None => {}
        }
    }

    /// Goes on, or asks first if something would be lost.
    fn leave(&mut self, next: Next) {
        self.next = Some(next);
        if !self.is_changed() {
            return self.go_on();
        }
        let title = format!("Save changes to {}?", self.name());
        self.dialog = Some(Dialog::new(
            &title,
            "Otherwise they are lost.",
            vec![
                ("Save", Answer::SaveFirst),
                ("Don't save", Answer::Discard),
                ("Cancel", Answer::Cancel),
            ],
        ));
    }

    fn ask_name(&mut self) {
        let name = if self.path.is_empty() {
            // The first words are a good start.
            let first: String = self
                .document
                .text()
                .trim_start()
                .chars()
                .take_while(|c| *c != '\n')
                .filter(|c| c.is_alphanumeric() || *c == ' ')
                .take(30)
                .collect();
            let first = first.trim();
            settings::free_name(
                DOCUMENTS,
                &format!("{}.txt", if first.is_empty() { "Note" } else { first }),
            )
        } else {
            self.name().into()
        };
        let folder = self.folder();
        let place = if folder == "/" { "Files".into() } else { folder[1..].replace('/', " › ") };
        let text = format!("In {place}. Type a path to choose another folder.");
        let buttons = vec![("Save", Answer::Name), ("Cancel", Answer::Cancel)];
        self.dialog = Some(Dialog::new("Save as", &text, buttons).with_field(&name));
    }

    fn folder(&self) -> String {
        match self.path.rsplit_once('/') {
            Some(("", _)) => "/".into(),
            Some((folder, _)) if !folder.starts_with("/system") => folder.into(),
            _ => DOCUMENTS.into(),
        }
    }

    fn typed_path(&self) -> Option<String> {
        let name = self.dialog.as_ref()?.typed();
        if name.is_empty() || name.ends_with('/') {
            return None;
        }
        let path = if name.starts_with('/') { name.into() } else { child(&self.folder(), name) };
        let file = path.rsplit('/').next().unwrap_or("");
        Some(if file.contains('.') { path } else { path + ".txt" })
    }

    fn answer(&mut self, answer: Answer, window: &Window) -> Result<(), Error> {
        match answer {
            Answer::Cancel => {
                self.dialog = None;
                if self.next.take() == Some(Next::Close) {
                    window.stay()?;
                }
            }
            Answer::Discard => {
                self.dialog = None;
                self.go_on();
            }
            Answer::SaveFirst => {
                self.dialog = None;
                self.command(Command::Save, window)?;
            }
            Answer::Name => {
                let Some(path) = self.typed_path() else {
                    if let Some(dialog) = &mut self.dialog {
                        dialog.problem = "Type a name first".into();
                    }
                    return Ok(());
                };
                let is_taken = path != self.path && files::info(&path).is_ok();
                if is_taken && let Some(dialog) = &mut self.dialog {
                    dialog.problem = "This name is taken. Choose another one.".into();
                    return Ok(());
                }
                if self.folder() == DOCUMENTS {
                    // If this fails, saving tells why.
                    let _ = settings::make_folder(DOCUMENTS);
                }
                self.dialog = None;
                self.save(&path);
            }
        }
        Ok(())
    }

    fn command(&mut self, command: Command, window: &Window) -> Result<(), Error> {
        let copy = |edited: Edited| match edited {
            Edited::Copy { text, .. } => window.copy(Content::Text, &text),
            _ => Ok(()),
        };
        match command {
            Command::New => self.leave(Next::New),
            Command::Open => {
                let _ = settings::make_folder(DOCUMENTS);
                window.open_path(DOCUMENTS)?;
            }
            Command::Save if self.path.is_empty() || self.path.starts_with("/system") => {
                self.ask_name();
            }
            Command::Save => {
                let path = self.path.clone();
                self.save(&path);
            }
            Command::SaveAs => self.ask_name(),
            Command::Find => {
                let range = self.document.cursor.range();
                let selected = &self.document.text()[range];
                let start = if selected.contains('\n') { "" } else { selected };
                self.search = Some((start.into(), Cursor::all(start)));
            }
            Command::Undo => _ = self.edit(Key::Control('z'), Modifiers::default()),
            Command::Redo => _ = self.edit(Key::Control('y'), Modifiers::default()),
            Command::Cut => copy(self.edit(Key::Control('x'), Modifiers::default()))?,
            Command::Copy => copy(self.edit(Key::Control('c'), Modifiers::default()))?,
            Command::Paste => window.request_clipboard()?,
            Command::SelectAll => _ = self.edit(Key::Control('a'), Modifiers::default()),
        }
        Ok(())
    }

    // Places.

    fn text_area(&self) -> Rect {
        let s = self.kit.scale;
        let top = if self.search.is_some() { BAR + 46 } else { BAR };
        Rect::new(0, top * s, self.size.0, self.size.1 - (top + FOOT) * s)
    }

    fn measure(&mut self) -> Measure<'_> {
        let s = self.kit.scale;
        let width = self.size.0 - 2 * MARGIN * s;
        Measure { face: &mut self.kit.fonts.regular, size: SIZE * s as u16, width }
    }

    /// Splits the text into lines again if the window has another width.
    fn arrange(&mut self) {
        let wanted = (self.size.0, self.kit.scale);
        if self.arranged != wanted {
            self.arranged = wanted;
            let mut document = core::mem::take(&mut self.document);
            document.arrange(&mut self.measure());
            self.document = document;
            self.scroll(0);
        }
    }

    fn edit(&mut self, key: Key, modifiers: Modifiers) -> Edited {
        let page = (self.text_area().height / (LINE * self.kit.scale) - 1).max(1) as usize;
        let mut document = core::mem::take(&mut self.document);
        let edited = document.key(key, modifiers, page, &mut self.measure());
        self.document = document;
        if edited != Edited::Nothing {
            self.message.clear();
            self.reveal();
        }
        edited
    }

    fn length(&self) -> i32 {
        (self.document.lines().len() as i32 * LINE + 32) * self.kit.scale
    }

    fn scroll(&mut self, by: i32) -> bool {
        let most = (self.length() - self.text_area().height).max(0);
        let new = (self.scrolled + by).clamp(0, most);
        core::mem::replace(&mut self.scrolled, new) != new
    }

    /// Scrolls until the cursor is visible.
    fn reveal(&mut self) {
        let s = self.kit.scale;
        let line = self.document.line_of(self.document.cursor.at) as i32;
        let (top, height) = (line * LINE * s, self.text_area().height);
        let lowest = top + (LINE + 32) * s - height;
        let new = self.scrolled.clamp(lowest.min(top), top.max(0));
        self.scrolled = new;
        self.scroll(0);
    }

    fn place_at(&mut self, x: i32, y: i32) -> usize {
        let s = self.kit.scale;
        let y = y - self.text_area().y - 16 * s + self.scrolled;
        let line = (y.max(0) / (LINE * s)) as usize;
        if y < 0 {
            return 0;
        }
        if line >= self.document.lines().len() {
            return self.document.text().len();
        }
        let document = core::mem::take(&mut self.document);
        let at = document.place_at(line, x - MARGIN * s, &mut self.measure());
        self.document = document;
        at
    }

    fn scrollbar(&self) -> Option<Rect> {
        let (s, area) = (self.kit.scale, self.text_area());
        let place = Rect::new(area.right() - 9 * s, area.y + 4 * s, 4 * s, area.height - 8 * s);
        design::scrollbar(place, area.height, self.length(), self.scrolled)
    }

    fn buttons(&mut self) -> Vec<(Command, Button)> {
        let s = self.kit.scale;
        let mut x = 14;
        let mut all = Vec::new();
        let is_changed = self.is_changed();
        for (command, label) in [
            (Command::New, "New"),
            (Command::Open, "Open"),
            (Command::Save, "Save"),
            (Command::SaveAs, "Save as"),
        ] {
            let width = self.kit.width(label, (Weight::Medium, 14)) + 28;
            let area = Rect::new(x * s, 8 * s, width * s, 34 * s);
            let primary = command == Command::Save && is_changed;
            all.push((command, Button { area, label: label.into(), primary, enabled: true }));
            x += width + 8;
        }
        let right = self.size.0 / s - 14;
        for (index, (command, label)) in [
            (Command::Find, "line-search"),
            (Command::Redo, "line-redo"),
            (Command::Undo, "line-undo"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = right - 34 - index as i32 * 38;
            let area = Rect::new(x * s, 8 * s, 34 * s, 34 * s);
            all.push((
                command,
                Button { area, label: label.into(), primary: false, enabled: true },
            ));
        }
        all
    }

    // Input.

    /// Returns whether the picture has to change.
    fn handle(&mut self, event: Event, window: &mut Window) -> Result<bool, Error> {
        match event {
            Event::Close => {
                // A second wish to close does not ask twice.
                if self.dialog.is_none() {
                    self.leave(Next::Close);
                }
                Ok(true)
            }
            Event::Configure { active, .. } => {
                self.is_active = active;
                Ok(true)
            }
            Event::Frame => Ok(false),
            Event::Clipboard(..) => {
                if let Some((Content::Text, text)) = window.take_clipboard() {
                    self.paste(&text);
                }
                Ok(true)
            }
            Event::Key { key, modifiers } => self.key(key, modifiers, window),
            Event::Pointer { x, y, action } => self.pointer(x, y, action, window),
        }
    }

    fn paste(&mut self, text: &str) {
        let line = || text.lines().next().unwrap_or("").to_string();
        if let Some(dialog) = &mut self.dialog {
            if let Some((typed, cursor)) = &mut dialog.field {
                cursor.insert(typed, &line());
            }
        } else if let Some((typed, cursor)) = &mut self.search {
            cursor.insert(typed, &line());
        } else {
            let mut document = core::mem::take(&mut self.document);
            document.insert(&text.replace("\r\n", "\n"), &mut self.measure());
            self.document = document;
            self.reveal();
        }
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
                    self.answer(answer, window)?;
                    true
                }
                Reply::Dismissed => {
                    self.answer(Answer::Cancel, window)?;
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
        let command = match key {
            Key::Control('s') if modifiers.shift => Some(Command::SaveAs),
            Key::Control('s') => Some(Command::Save),
            Key::Control('n') => Some(Command::New),
            Key::Control('o') => Some(Command::Open),
            Key::Control('f') => Some(Command::Find),
            _ => None,
        };
        if let Some(command) = command {
            self.command(command, window)?;
            return Ok(true);
        }
        if let Some((text, cursor)) = &mut self.search {
            match key {
                Key::Escape => self.search = None,
                Key::Enter | Key::Function(3) => {
                    let wanted = text.clone();
                    self.find(&wanted, modifiers.shift);
                }
                Key::Control('v') => window.request_clipboard()?,
                Key::Home => cursor.move_to(0, modifiers.shift),
                Key::End => cursor.move_to(text.len(), modifiers.shift),
                _ => {
                    if let Edited::Copy { text, .. } = cursor.key(text, key, modifiers) {
                        window.copy(Content::Text, &text)?;
                    }
                }
            }
            return Ok(true);
        }
        match self.edit(key, modifiers) {
            Edited::Nothing => Ok(false),
            Edited::Moved | Edited::Changed => Ok(true),
            Edited::Copy { text, .. } => {
                window.copy(Content::Text, &text)?;
                Ok(true)
            }
            Edited::Paste => {
                window.request_clipboard()?;
                Ok(false)
            }
        }
    }

    fn find(&mut self, wanted: &str, back: bool) {
        self.message.clear();
        if !wanted.is_empty() && !self.document.find(wanted, back) {
            self.message = format!("\"{wanted}\" is not in this text");
        }
        self.reveal();
    }

    fn pointer(
        &mut self,
        x: i32,
        y: i32,
        action: Action,
        window: &mut Window,
    ) -> Result<bool, Error> {
        if let Some(dialog) = &mut self.dialog {
            window.set_cursor(PointerShape::Arrow)?;
            return Ok(match dialog.pointer(&mut self.kit, self.size, (x, y, action)) {
                Reply::Chosen(answer) => {
                    self.answer(answer, window)?;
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
        let area = self.text_area();
        match action {
            Action::Wheel(steps) => return Ok(self.scroll(steps * 3 * LINE * self.kit.scale)),
            Action::Leave => return Ok(self.hovered.take().is_some()),
            _ => {}
        }
        let shape = if area.contains(x, y) { PointerShape::Text } else { PointerShape::Arrow };
        window.set_cursor(shape)?;
        let hovered = self.buttons().iter().find(|(_, b)| b.area.contains(x, y)).map(|b| b.0);
        let mut has_changed = core::mem::replace(&mut self.hovered, hovered) != hovered;
        match action {
            Action::Move => {
                if let (Some(held), Some(bar)) = (self.held_bar, self.scrollbar()) {
                    let room = i64::from((area.height - 8 * self.kit.scale - bar.height).max(1));
                    let at = i64::from(y - held - area.y - 4 * self.kit.scale).clamp(0, room);
                    let most = i64::from((self.length() - area.height).max(0));
                    self.scrolled = (at * most / room) as i32;
                    has_changed = true;
                } else if self.is_selecting {
                    let at = self.place_at(x, y);
                    if self.document.cursor.at != at {
                        self.document.cursor.move_to(at, true);
                        self.reveal();
                        has_changed = true;
                    }
                }
            }
            Action::Press(0) => {
                let bar =
                    self.scrollbar().filter(|bar| bar.inset(-5 * self.kit.scale).contains(x, y));
                if let Some(command) = hovered {
                    self.command(command, window)?;
                } else if let Some(bar) = bar {
                    self.held_bar = Some(y - bar.y);
                } else if area.contains(x, y) {
                    let at = self.place_at(x, y);
                    let now = time();
                    let is_double =
                        self.last_click.1 == at && now - self.last_click.0 < DOUBLE_CLICK;
                    self.last_click = (now, at);
                    self.document.cursor = match is_double {
                        true => Cursor::word(self.document.text(), at),
                        false => Cursor::new(at),
                    };
                    self.is_selecting = !is_double;
                    self.message.clear();
                }
                has_changed = true;
            }
            Action::Release(0) => (self.is_selecting, self.held_bar) = (false, None),
            Action::Press(1) if area.contains(x, y) => {
                if !self.document.cursor.has_selection() {
                    let at = self.place_at(x, y);
                    self.document.cursor = Cursor::new(at);
                }
                let item = |name: &str, command| Some((name.into(), command));
                let mut items = vec![];
                if self.document.cursor.has_selection() {
                    items.push(item("Cut", Command::Cut));
                    items.push(item("Copy", Command::Copy));
                }
                items.push(item("Paste", Command::Paste));
                items.push(None);
                items.push(item("Select all", Command::SelectAll));
                items.push(item("Find", Command::Find));
                self.popup = Some(Popup::new(&mut self.kit, items, (x, y), self.size));
                has_changed = true;
            }
            _ => {}
        }
        Ok(has_changed)
    }

    // Drawing.

    fn draw(&mut self, surface: &mut Surface) {
        let (s, theme) = (self.kit.scale, design::THEME);
        let (width, height) = self.size;
        surface.fill(surface.bounds(), theme.background);
        self.draw_text(surface);

        surface.fill(Rect::new(0, 0, width, BAR * s), theme.card);
        surface.fill(Rect::new(0, BAR * s - s, width, s), theme.line);
        for (command, button) in self.buttons() {
            let state = State { hovered: self.hovered == Some(command), focused: false };
            self.kit.button(surface, &button, state);
        }
        if let Some((text, cursor)) = self.search.take() {
            surface.fill(Rect::new(0, BAR * s, width, 46 * s), theme.card);
            surface.fill(Rect::new(0, (BAR + 46) * s - s, width, s), theme.line);
            let place = Rect::new(14 * s, (BAR + 5) * s, 300 * s, 34 * s);
            draw_field(surface, &mut self.kit, place, (&text, Some(cursor)), "");
            let count = self.document.all_places(&text).len();
            let hint = match count {
                _ if text.is_empty() => "Type what to find".into(),
                0 => "Not found".into(),
                1 => "Found once. Enter goes there.".into(),
                _ => format!("Found {count} times. Enter goes to the next one."),
            };
            let x = place.right() + 14 * s;
            let label = Rect { x, width: width - x - 14 * s, ..place };
            self.kit.label(surface, label, (Weight::Regular, 13), theme.quiet, &hint);
            self.search = Some((text, cursor));
        }

        let foot = Rect::new(0, height - FOOT * s, width, FOOT * s);
        surface.fill(foot, theme.background);
        surface.fill(Rect { height: s, ..foot }, theme.line);
        let words = self.document.words();
        let text = match self.message.as_str() {
            "" => format!("{words} {}", if words == 1 { "word" } else { "words" }),
            message => message.into(),
        };
        let place = Rect::new(18 * s, foot.y, width - 36 * s, foot.height);
        self.kit.label(surface, place, (Weight::Regular, 13), theme.quiet, &text);

        if let Some(popup) = self.popup.take() {
            popup.draw(surface, &mut self.kit);
            self.popup = Some(popup);
        }
        if let Some(dialog) = self.dialog.take() {
            dialog.draw(surface, &mut self.kit, self.size);
            self.dialog = Some(dialog);
        }
    }

    fn draw_text(&mut self, surface: &mut Surface) {
        let (s, theme) = (self.kit.scale, design::THEME);
        let area = self.text_area();
        surface.set_clip(area);
        let top = area.y + 16 * s - self.scrolled;
        let first = ((self.scrolled - 16 * s).max(0) / (LINE * s)) as usize;
        let count = (area.height / (LINE * s) + 2) as usize;
        let selection = self.document.cursor.range();
        let cursor_line = self.document.line_of(self.document.cursor.at);
        let document = core::mem::take(&mut self.document);
        for (index, range) in document.lines().iter().enumerate().skip(first).take(count) {
            let y = top + index as i32 * LINE * s;
            let x = MARGIN * s;
            if selection.start < selection.end
                && selection.start <= range.end
                && selection.end > range.start
            {
                let start = document.x_of(index, selection.start, &mut self.measure());
                let mut end = document.x_of(index, selection.end, &mut self.measure());
                // A selected line end shows as a small mark.
                if selection.end > range.end {
                    end += 6 * s;
                }
                surface.fill(Rect::new(x + start, y, end - start, LINE * s), design::SELECTION);
            }
            let text = document.text()[range.clone()].trim_end_matches(' ');
            let face = &mut self.kit.fonts.regular;
            surface.write((face, SIZE * s as u16), (x, y + 17 * s), theme.text, text);
            if index == cursor_line && self.is_active && self.search.is_none() {
                let at = document.x_of(index, document.cursor.at, &mut self.measure());
                let caret = Rect::new(x + at - s / 2, y + 3 * s, 2 * s, (LINE - 6) * s);
                surface.fill(caret, theme.accent_soft);
            }
        }
        self.document = document;
        if let Some(bar) = self.scrollbar() {
            surface.rounded(bar, 2 * s, theme.raised);
        }
        surface.set_clip(surface.bounds());
    }
}
