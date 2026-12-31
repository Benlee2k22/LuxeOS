//! The desktop itself: handles input, follows changes and draws.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use luxe_desktop_protocol::{Content, Event, PointerAction, Request};
use luxe_graphics::{Backdrop, Damage, Rect, Surface, palette};
use luxe_programs::packages::{self, Updates};
use luxe_programs::settings::{self, App, Quality, Settings, Shortcut};
use luxe_sdk::abi::{InputEvent, Key, Modifiers};
use luxe_sdk::files::Handle;
use luxe_sdk::messages::{Listener, OwnScreen, Source, wait_any};
use luxe_sdk::power::{self, Battery, Power, State};
use luxe_sdk::programs::{Ending, Program};
use luxe_sdk::sound::{self, Sound, Volume};
use luxe_sdk::streams::{ERRORS, pipe};
use luxe_sdk::system::{Copies, Other};
use luxe_sdk::{Error, files, system, time};
use luxe_ui::design::{self, BLUR, time as length};
use luxe_ui::{Fonts, Weight};
use luxe_web::Watcher;
use luxe_window_manager::{Manager, Outcome, Part, Place, WindowId};

use crate::client::Client;
use crate::frame::{Look, Style};
use crate::ghost::{Ghost, Kind, Target};
use crate::look::{Glazing, Icons, Units, Wallpaper};
use crate::menu::{Choice, Menu};
use crate::pointer::{Pointer, Shape};
use crate::shortcuts::{self, Grid};
use crate::start::{Hit, Start};
use crate::status::{self, LOW, MOST_NOTES, Note, Status};
use crate::taskbar::{Contents, Item, Taskbar};

/// Shortest time between two pictures, in microseconds. Enough for screens
/// with 144 pictures per second.
const FRAME: u64 = 6_900;
/// Requests to handle for one program before the others get their turn.
const MOST_REQUESTS: usize = 64;
const DOUBLE_CLICK: u64 = 400_000;
/// How long programs may take to close, with somebody answering their questions.
const CLOSING: u64 = 60_000_000;

/// A new version of Luxe OS works if the desktop has been open for this long.
const PROOF: u64 = 10_000_000;
/// From the start of the desktop to the first look for updates, and from one to
/// the next.
const FIRST_LOOK: u64 = 90_000_000;
const NEXT_LOOK: u64 = 24 * 3600 * 1_000_000;

/// What was on the screen for one window. A difference means that it has to be
/// drawn again.
#[derive(Clone, PartialEq)]
struct Drawn {
    id: WindowId,
    frame: Rect,
    is_placed: bool,
    is_active: bool,
    hovered: Option<Part>,
    title: String,
}

/// An icon that the mouse was pressed on.
struct IconDrag {
    index: usize,
    start: (i32, i32),
    moving: bool,
}

pub struct Desktop {
    screen: OwnScreen,
    listener: Listener,
    fonts: Fonts,
    icons: Icons,
    wallpaper: Wallpaper,
    units: Units,
    settings: Settings,
    apps: Vec<App>,
    grid: Grid,
    taskbar: Taskbar,
    glazing: Glazing,
    style: Style,
    manager: Manager,
    clients: Vec<Client>,
    /// Programs that were started here, to notice how they end.
    programs: Vec<(String, Program)>,
    /// The picture in memory, without waiting for the slow screen memory.
    picture: Vec<u32>,
    damage: Damage,
    drawn: Vec<Drawn>,
    /// What the taskbar showed about each program.
    states: Vec<(bool, bool)>,
    ghosts: Vec<Ghost>,
    pointer: Pointer,
    position: (i32, i32),
    drawn_position: Rect,
    preview: Option<Rect>,
    menu: Option<Menu>,
    start: Option<Start>,
    status: Option<Status>,
    notes: Vec<Note>,
    has_news: bool,
    /// Tells about changes of the network. Missing without a card.
    watcher: Option<Watcher>,
    network: Option<luxe_web::Status>,
    /// Missing without a sound card.
    volume: Option<Volume>,
    /// Missing without a battery.
    power: Option<Battery>,
    /// When to look at the battery again.
    power_at: u64,
    /// Somebody was told that the battery is almost empty.
    is_warned: bool,
    /// The mouse moves the slider for the volume.
    is_sliding: bool,
    /// The sound of a new message, once it was needed.
    chime: Vec<[i16; 2]>,
    /// When to look for the network service again.
    next_try: u64,
    /// When it is certain that this version of Luxe OS works.
    keep_at: Option<u64>,
    /// When to look for updates, and the look that is going on.
    update_at: u64,
    updating: Option<(Program, Handle)>,
    is_locked: bool,
    /// Icons on the desktop.
    selected: Option<usize>,
    hovered_icon: Option<usize>,
    icon_drag: Option<IconDrag>,
    last_icon_click: (u64, usize),
    /// Place and text, and when the mouse came to rest there.
    tooltip: Option<(Rect, String)>,
    tooltip_at: Option<u64>,
    clock: String,
    date: String,
    next_minute: u64,
    /// The key with the logo is down, and nothing else was pressed since.
    logo_key: bool,
    /// The window that a mouse button was pressed in gets all movements.
    held: Option<WindowId>,
    /// The window under the mouse.
    over: Option<WindowId>,
    /// Somebody chose to go back to the terminal.
    is_over: bool,
    clipboard: Option<(Content, String)>,
    /// What to do when all windows are closed, and when to give up on that.
    leaving: Option<(Choice, u64)>,
    /// Programs in the taskbar.
    shown_apps: Vec<usize>,
    pictures: u64,
    total_time: u64,
    longest: u64,
}

/// Sets the volume that the person chose last.
fn restore_volume(settings: &Settings) -> Option<Volume> {
    sound::volume()?;
    let volume = Volume { level: settings.volume, is_muted: settings.is_muted };
    sound::set_volume(volume).ok().map(|()| volume)
}

impl Desktop {
    pub fn new(mut screen: OwnScreen, listener: Listener, fonts: Fonts) -> Self {
        let settings = Settings::load();
        if let Some((width, height)) = settings.screen {
            let _ = screen.set_size(width, height);
        }
        let scale = screen.info.scale as i32;
        let area = Rect::new(0, 0, screen.info.width as i32, screen.info.height as i32);
        let units = Units::new(area, scale);
        let volume = restore_volume(&settings);
        let power = Power::read().battery();
        let apps = settings::installed_apps();
        let shown_apps: Vec<usize> = (0..apps.len()).filter(|&index| apps[index].pinned).collect();
        let taskbar = Taskbar::new(area, units, &shown_apps, power.is_some());
        // Windows stay above the taskbar.
        let free = Rect { height: taskbar.area.y - units.px(8), ..area };
        let position = (area.width / 2, area.height / 2);
        let mut damage = Damage::new();
        damage.add(area);
        Self {
            icons: Icons::default(),
            wallpaper: Wallpaper::load(area, settings.own_wallpaper),
            units,
            grid: Grid::new(free, units),
            glazing: Glazing { quality: settings.quality, live: Vec::new() },
            style: Style::new(scale, settings.quality),
            manager: Manager::new(free, scale),
            settings,
            apps,
            taskbar,
            clients: Vec::new(),
            programs: Vec::new(),
            picture: vec![0; (area.width * area.height) as usize],
            damage,
            drawn: Vec::new(),
            states: Vec::new(),
            ghosts: Vec::new(),
            pointer: Pointer::new(Shape::Arrow, scale),
            position,
            drawn_position: Rect::default(),
            preview: None,
            menu: None,
            start: None,
            status: None,
            notes: Vec::new(),
            has_news: false,
            watcher: None,
            network: None,
            volume,
            power,
            power_at: 0,
            is_warned: false,
            is_sliding: false,
            chime: Vec::new(),
            next_try: 0,
            keep_at: Some(time() + PROOF),
            update_at: time() + FIRST_LOOK,
            updating: None,
            is_locked: false,
            selected: None,
            hovered_icon: None,
            icon_drag: None,
            last_icon_click: (0, 0),
            tooltip: None,
            tooltip_at: None,
            clock: String::new(),
            date: String::new(),
            next_minute: 0,
            logo_key: false,
            held: None,
            over: None,
            is_over: false,
            clipboard: None,
            leaving: None,
            shown_apps,
            pictures: 0,
            total_time: 0,
            longest: 0,
            screen,
            listener,
            fonts,
        }
    }

    fn area(&self) -> Rect {
        Rect::new(0, 0, self.screen.info.width as i32, self.screen.info.height as i32)
    }

    /// Real measurements for the person who leaves the desktop.
    pub fn figures(&self) -> String {
        let average = self.total_time / self.pictures.max(1);
        let (pictures, longest) = (self.pictures, self.longest);
        format!(
            "{pictures} pictures, {}.{:02} ms on average, {}.{:02} ms at most",
            average / 1000,
            average % 1000 / 10,
            longest / 1000,
            longest % 1000 / 10
        )
    }

    pub fn run(&mut self) -> Result<(), Error> {
        let mut last_picture = 0;
        while !self.is_over {
            while let Ok(event) = self.screen.next_event() {
                self.handle_input(event);
            }
            while let Ok(channel) = self.listener.accept() {
                self.clients.push(Client::new(channel));
            }
            let more = self.handle_requests();
            self.remove_gone();
            self.check_programs();
            self.check_leaving();
            self.check_network();
            self.check_volume();
            self.check_power();
            self.check_version();
            self.check_updates();
            self.check_time();
            self.follow_changes();

            let now = time();
            // Movements change the picture every time.
            self.ghosts.iter().for_each(|ghost| self.damage.add(ghost.area));
            self.ghosts.retain(|ghost| !ghost.is_over(now));
            let next_picture = last_picture + FRAME;
            if !self.damage.is_empty() && now >= next_picture {
                self.draw();
                last_picture = now;
                continue;
            }
            if more {
                continue;
            }
            let mut until = self.next_minute.min(self.update_at);
            until = until.min(self.power_at);
            until = until.min(self.keep_at.unwrap_or(u64::MAX));
            if self.watcher.is_none() {
                until = until.min(self.next_try);
            }
            if !self.damage.is_empty() {
                until = until.min(next_picture);
            }
            until = until.min(self.tooltip_at.unwrap_or(u64::MAX));
            until = until.min(self.leaving.as_ref().map_or(u64::MAX, |(_, limit)| *limit));
            let mut sources: Vec<&dyn Source> = vec![&self.screen, &self.listener];
            sources.extend(self.clients.iter().map(|client| &client.channel as &dyn Source));
            sources.extend(self.programs.iter().map(|(_, program)| program as &dyn Source));
            sources.extend(self.updating.as_ref().map(|(program, _)| program as &dyn Source));
            sources.extend(self.watcher.as_ref().map(|watcher| watcher as &dyn Source));
            wait_any(&sources, Some(until))?;
        }
        Ok(())
    }

    fn launch(&mut self, name: &str, arguments: &str) {
        // Programs with windows have no input. Their errors go to the terminal.
        let Ok((input, _)) = pipe() else { return };
        let app = self.apps.iter().find(|app| app.program == name);
        let path = app.map_or_else(|| format!("/system/programs/{name}"), |app| app.path.clone());
        match Program::start(&path, arguments, [input.stream(), ERRORS, ERRORS], true) {
            Ok(program) => self.programs.push((self.app_name(name), program)),
            Err(e) => self.notify(format!("Cannot start {}", self.app_name(name)), e.to_string()),
        }
    }

    /// Opens a file or folder with the program for it.
    fn open_path(&mut self, path: &str) {
        if !path.starts_with('/') {
            // The name of a program, from another one such as Settings.
            if self.apps.iter().any(|app| app.program == path) {
                self.launch(path, "");
            }
            return;
        }
        // Quotes would end the argument, and no file can have one in its name.
        let arguments = format!("\"{}\"", path.replace('"', ""));
        let is_folder = files::info(path).is_ok_and(|info| info.is_folder());
        let program = match path {
            _ if is_folder => "files",
            path if luxe_pictures::is_picture(path) => "photos",
            path if luxe_music::is_song(path) => "music",
            _ => "notes",
        };
        self.launch(program, &arguments);
    }

    /// Asks all programs to close before the desktop, or the computer, goes.
    fn leave(&mut self, choice: Choice) {
        self.close_panels();
        self.clients.iter_mut().for_each(|client| _ = client.send(&Event::Close));
        self.leaving = Some((choice, time() + CLOSING));
    }

    fn check_leaving(&mut self) {
        let Some((_, limit)) = &self.leaving else { return };
        if let Some(client) = self.clients.iter().find(|client| client.window.is_some()) {
            if time() >= *limit {
                self.leaving = None;
                let name = self.app_name(&client.app.clone());
                let text = "Close it first, or end it in the Task Manager".into();
                self.notify(format!("{name} is still open"), text);
            }
            return;
        }
        match self.leaving.take() {
            Some((Choice::Leave, _)) => self.is_over = true,
            // Both only return with a problem.
            Some((Choice::Restart, _)) => {
                let problem = system::restart();
                self.notify("Cannot restart".into(), problem.to_string());
            }
            Some(_) => {
                let problem = system::shut_down();
                self.notify("Cannot shut down".into(), problem.to_string());
            }
            None => {}
        }
    }

    /// Saves a picture of the screen, without the pointer.
    fn take_screenshot(&mut self) {
        self.close_menu();
        self.hide_tooltip();
        let (width, height) = (self.screen.info.width, self.screen.info.height);
        let area = self.area();
        let mut pixels = core::mem::take(&mut self.picture);
        if let Some(mut surface) = Surface::new(&mut pixels, width, height) {
            self.draw_scene(&mut surface, area, false);
        }
        let file = luxe_pictures::encode_png(width, height, &pixels);
        self.picture = pixels;
        self.damage.add(area);
        let date = system::date().to_string().replace(':', ".");
        let path = format!("{}/Screenshot {date}.png", settings::PICTURES);
        let result = settings::make_folder(settings::PICTURES).and_then(|()| {
            let new = files::File::change(&path)?;
            new.write(0, &file)?;
            new.set_size(file.len() as u64)?;
            new.close()
        });
        match result {
            Ok(()) => self.notify("Screenshot saved".into(), "Photos shows it".into()),
            Err(e) => self.notify("Cannot save the screenshot".into(), e.to_string()),
        }
    }

    fn app_name(&self, program: &str) -> String {
        let app = self.apps.iter().find(|app| app.program == program);
        app.map_or(program.into(), |app| app.name.clone())
    }

    fn notify(&mut self, title: String, text: String) {
        if self.notes.len() >= MOST_NOTES {
            self.notes.remove(0);
        }
        let time = self.settings.clock(system::date());
        self.notes.push(Note { title, text, time });
        if self.settings.sounds {
            self.play_chime();
        }
        self.has_news = self.status.is_none();
        self.damage.add(self.taskbar.place(Item::Clock));
        if self.status.is_some() {
            self.toggle_status();
            self.toggle_status();
        }
    }

    /// Keeps a new version of Luxe OS once it is certain that it works, and tells
    /// if one did not.
    fn check_version(&mut self) {
        if self.keep_at.is_none_or(|at| time() < at) {
            return;
        }
        self.keep_at = None;
        let version = packages::system_version();
        match system::copies(Copies::Keep) {
            Ok((_, true)) => {
                self.notify(
                    format!("This is Luxe OS {version}"),
                    "The Luxe Store can go back".into(),
                );
            }
            Ok((Other::Failed, _)) => {
                let text = format!("Luxe OS {version} runs as before");
                self.notify("The new version did not start".into(), text);
            }
            _ => {}
        }
    }

    /// Lets the package manager look for updates, if somebody wants that, and
    /// tells what it has found.
    fn check_updates(&mut self) {
        if self.updating.as_ref().is_some_and(|(program, _)| program.is_over())
            && let Some((_, output)) = self.updating.take()
        {
            let text = output.stream().read_to_end().unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            if let Some(news) = text.lines().find_map(|line| line.strip_prefix("done\t"))
                && !news.is_empty()
            {
                self.notify("Updates".into(), news.into());
                self.reload_apps();
            }
        }
        if time() < self.update_at {
            return;
        }
        self.update_at = time() + NEXT_LOOK;
        if Updates::load() == Updates::Nothing || self.updating.is_some() {
            return;
        }
        let (Ok((input, _)), Ok((reader, writer))) = (pipe(), pipe()) else { return };
        let streams = [input.stream(), writer.stream(), ERRORS];
        let path = "/system/programs/luxe";
        self.updating = Program::start(path, "--store automatic", streams, true)
            .ok()
            .map(|program| (program, reader));
    }

    /// Finds out which programs there are now.
    fn reload_apps(&mut self) {
        let apps = settings::installed_apps();
        if apps == self.apps {
            return;
        }
        self.apps = apps;
        self.states.clear();
        self.shown_apps.clear();
        self.follow_states();
        self.damage.add(self.area());
    }

    /// Notices programs that have ended, and why.
    fn check_programs(&mut self) {
        while let Some(index) = self.programs.iter().position(|(_, program)| program.is_over()) {
            let (name, program) = self.programs.swap_remove(index);
            match program.wait() {
                Ok(Ending::Crashed(reason)) => {
                    self.notify(format!("{name} has stopped working"), reason);
                }
                Ok(Ending::Finished(code)) if code != 0 => {
                    self.notify(
                        format!("{name} could not go on"),
                        "It ended with a problem".into(),
                    );
                }
                _ => {}
            }
        }
    }

    /// Changes the clock when a minute is over, and shows a tooltip.
    /// Follows the network service, which can start later or again.
    fn check_network(&mut self) {
        let now = time();
        if self.watcher.is_none() && now >= self.next_try {
            self.watcher = Watcher::open().ok();
            // It starts at the same time as the desktop. After that, a computer
            // without a card does not need many looks.
            self.next_try = now + if now < 30_000_000 { 1_000_000 } else { 60_000_000 };
        }
        let Some(watcher) = &self.watcher else { return };
        let new = match watcher.next() {
            Ok(None) => return,
            Ok(status) => status,
            Err(_) => {
                self.watcher = None;
                self.next_try = now + 2_000_000;
                None
            }
        };
        let is_clock_set = |status: &Option<luxe_web::Status>| {
            status.as_ref().is_some_and(|status| status.is_clock_set)
        };
        if is_clock_set(&new) && !is_clock_set(&self.network) {
            // The time may have jumped.
            self.next_minute = 0;
        }
        self.network = new;
        self.damage.add(self.taskbar.place(Item::Network));
        if let Some(status) = &self.status {
            self.damage.add(status.area);
        }
    }

    fn check_time(&mut self) {
        let now = time();
        if now >= self.next_minute {
            let date = system::date();
            let left = 60 - u64::from(date.second.min(59));
            // The kernel only tells whole seconds, so come back a little later.
            self.next_minute = now + left * 1_000_000 + 20_000;
            self.show_time();
        }
        if self.tooltip_at.is_some_and(|at| now >= at) {
            self.tooltip_at = None;
            let text = match self.taskbar.hovered {
                Some(Item::App(index)) => self.apps.get(index).map(|app| app.name.clone()),
                Some(Item::Start) => Some("Start".into()),
                Some(Item::Search) => Some("Search".into()),
                Some(Item::Network) => Some(status::network(self.network.as_ref()).1.into()),
                Some(Item::Battery) => self.power.map(|battery| status::battery(battery).0),
                Some(Item::Sound) => Some(match self.volume {
                    None => "No sound".into(),
                    Some(Volume { is_muted: true, .. }) => "Sound is off".into(),
                    Some(Volume { level, .. }) => format!("Volume {level}%"),
                }),
                _ => None,
            };
            if let (Some(text), Some(item)) = (text, self.taskbar.hovered) {
                let size = self.units.text(14);
                let width = self.fonts.regular.measure(&text, size) + self.units.px(28);
                let height = self.units.px(36);
                let place = self.taskbar.place(item);
                let x = (place.x + (place.width - width) / 2).max(self.units.px(8));
                let y = self.taskbar.area.y - height - self.units.px(8);
                let area = Rect::new(x, y, width, height);
                self.damage.add(area);
                self.tooltip = Some((area, text));
            }
        }
    }

    fn show_time(&mut self) {
        let date = system::date();
        let (clock, day) = (self.settings.clock(date), settings::long_date(date));
        if (&clock, &day) != (&self.clock, &self.date) {
            (self.clock, self.date) = (clock, day);
            self.damage.add(self.taskbar.place(Item::Clock));
            self.damage.add(self.clock_area());
            if self.is_locked {
                self.damage.add(self.area());
            }
        }
    }

    /// The place of the large clock on the desktop.
    fn clock_area(&self) -> Rect {
        let (u, area) = (self.units, self.area());
        Rect::new(area.right() - u.px(46) - u.px(560), u.px(24), u.px(566), u.px(146))
    }

    /// Changes the size of the screen, and everything that depends on it.
    fn change_screen(&mut self, (width, height): (u32, u32)) {
        if let Err(e) = self.screen.set_size(width, height) {
            // There is nothing to draw on any more.
            luxe_sdk::fail!("The screen has a problem: {e}");
        }
        let (area, scale) = (self.area(), self.screen.info.scale as i32);
        self.menu = None;
        self.start = None;
        self.status = None;
        self.ghosts.clear();
        self.preview = None;
        self.tooltip = None;
        self.icon_drag = None;
        self.units = Units::new(area, scale);
        self.taskbar = Taskbar::new(area, self.units, &self.shown_apps, self.power.is_some());
        // Windows stay above the taskbar.
        let free = Rect { height: self.taskbar.area.y - self.units.px(8), ..area };
        self.grid = Grid::new(free, self.units);
        self.manager.set_screen(free, scale);
        self.picture = vec![0; (area.width * area.height) as usize];
        self.wallpaper = Wallpaper::load(area, self.settings.own_wallpaper);
        self.pointer = Pointer::new(Shape::Arrow, scale);
        self.icons = Icons::default();
        self.position = (self.position.0.min(area.width - 1), self.position.1.min(area.height - 1));
        self.drawn_position = Rect::default();
        self.damage = Damage::new();
        self.damage.add(area);
    }

    fn reload(&mut self) {
        self.reload_apps();
        self.settings = Settings::load();
        let now = (self.screen.info.width, self.screen.info.height);
        if let Some(size) = self.settings.screen.filter(|size| *size != now) {
            self.change_screen(size);
        }
        if self.wallpaper.is_outdated(self.settings.own_wallpaper) {
            self.wallpaper = Wallpaper::load(self.area(), self.settings.own_wallpaper);
        }
        self.glazing = Glazing { quality: self.settings.quality, live: Vec::new() };
        self.style = Style::new(self.units.scale, self.settings.quality);
        self.selected = None;
        self.hovered_icon = None;
        self.show_time();
        self.damage.add(self.area());
    }

    /// Keeps the settings. A full or broken disk is worth a message.
    fn save(&mut self) {
        if let Err(e) = self.settings.save() {
            self.notify("Cannot save the settings".into(), e.to_string());
        }
    }

    fn client(&mut self, id: WindowId) -> Option<&mut Client> {
        self.clients.iter_mut().find(|client| client.window == Some(id))
    }

    // Programs.

    /// Returns whether some program has more to say.
    fn handle_requests(&mut self) -> bool {
        let mut more = false;
        for index in 0..self.clients.len() {
            let mut left = MOST_REQUESTS;
            while left > 0
                && let Some(request) = self.clients[index].next_request()
            {
                self.handle_request(index, request);
                left -= 1;
            }
            more |= left == 0;
        }
        more
    }

    fn handle_request(&mut self, index: usize, request: Request) {
        let scale = self.style.scale;
        let client = &mut self.clients[index];
        match (request, client.window) {
            (Request::Create { width, height, min_width, min_height, app, title }, None) => {
                let size = (width * scale, height * scale);
                (client.app, client.title) = (app, title);
                client.window =
                    Some(self.manager.open(size, (min_width * scale, min_height * scale)));
            }
            (Request::Commit(part), Some(id)) => {
                client.wants_frame = true;
                client.is_drawn = true;
                if let Some(window) = self.manager.find(id).filter(|w| !w.minimized) {
                    let content = self.manager.content(window.frame);
                    self.damage.add(part.moved(content.x, content.y).intersect(content));
                }
            }
            (Request::Reload, Some(_)) => self.reload(),
            (Request::Copy(content, _), Some(_)) => {
                if let Some(text) = client.text.take() {
                    self.clipboard = Some((content, text));
                }
            }
            (Request::Paste, Some(id)) => {
                // Only the window that somebody works with may read it.
                if self.manager.active() == Some(id)
                    && let Some((content, text)) = &self.clipboard
                {
                    client.send_text(*content, text);
                }
            }
            (Request::Open(path), Some(_)) => self.open_path(&path),
            (Request::Stay, Some(_)) => self.leaving = None,
            // The whole window changes its look with new memory.
            (Request::Attach { .. }, Some(id)) => self.damage_window(id),
            (Request::Title(title), Some(_)) => client.title = title,
            (Request::Cursor(cursor), Some(_)) => client.cursor = cursor,
            // Everything else needs a window, and there is one per connection.
            _ => client.is_gone = true,
        }
    }

    fn damage_window(&mut self, id: WindowId) {
        if let Some(window) = self.manager.find(id) {
            self.damage.add(self.style.area(window.frame, window.place.is_some()));
        }
    }

    fn remove_gone(&mut self) {
        while let Some(index) = self.clients.iter().position(|client| client.is_gone) {
            if let Some(id) = self.clients[index].window {
                self.animate_window(id, Kind::Close);
            }
            let client = self.clients.swap_remove(index);
            if let Some(id) = client.window {
                self.manager.close(id);
                self.held = self.held.filter(|&held| held != id);
                self.over = self.over.filter(|&over| over != id);
            }
        }
    }

    // Movements.

    /// Takes a picture of something as it is now and lets it move.
    fn animate(&mut self, target: Target, kind: Kind, area: Rect, length: u64) {
        // The picture is empty before the first one was drawn.
        if !self.settings.animations
            || self.settings.quality == Quality::Performance
            || self.pictures == 0
        {
            return;
        }
        // A new movement replaces an old one.
        self.ghosts.retain(|ghost| ghost.target != target);
        let area = area.intersect(self.area());
        if area.is_empty() {
            return;
        }
        let mut pixels = core::mem::take(&mut self.picture);
        let mut picture = Vec::with_capacity((area.width * area.height) as usize);
        let (width, height) = (self.screen.info.width, self.screen.info.height);
        if let Some(mut surface) = Surface::new(&mut pixels, width, height) {
            surface.set_clip(area);
            self.draw_scene(&mut surface, area, false);
            for y in area.y..area.bottom() {
                picture.extend_from_slice(surface.row(y, area.x, area.width));
            }
        }
        self.picture = pixels;
        self.damage.add(area);
        let scale = self.units.scale;
        self.ghosts.push(Ghost { target, kind, picture, area, start: time(), length, scale });
    }

    fn animate_window(&mut self, id: WindowId, kind: Kind) {
        let Some(drawn) = self.drawn.iter().find(|drawn| drawn.id == id) else { return };
        let area = self.style.area(drawn.frame, drawn.is_placed);
        let length = match kind {
            Kind::Open => length::WINDOW_OPEN,
            Kind::Close => length::WINDOW_CLOSE,
            Kind::Minimize => length::WINDOW_MINIMIZE,
        };
        self.animate(Target::Window(id), kind, area, length);
    }

    fn panel_area(&self, area: Rect) -> Rect {
        self.style.shadow.area(area.moved(0, self.units.px(8))).union(area)
    }

    // Panels and menus.

    fn toggle_start(&mut self) {
        self.hide_tooltip();
        if let Some(start) = &self.start {
            let area = self.panel_area(start.area);
            self.animate(Target::Start, Kind::Close, area, length::PANEL_CLOSE);
            self.start = None;
            self.damage.add(area);
        } else {
            self.close_menu();
            if self.status.is_some() {
                self.toggle_status();
            }
            self.reload_apps();
            let name = self.settings.name.clone();
            let (bar, screen) = (self.taskbar.area, self.area());
            let start = Start::new(bar, screen, self.units, self.apps.clone(), name);
            let area = self.panel_area(start.area);
            self.start = Some(start);
            self.damage.add(area);
            self.animate(Target::Start, Kind::Open, area, length::PANEL_OPEN);
        }
        self.damage.add(self.taskbar.place(Item::Start));
    }

    fn toggle_status(&mut self) {
        self.hide_tooltip();
        if let Some(status) = &self.status {
            let area = self.panel_area(status.area);
            self.animate(Target::Status, Kind::Close, area, length::PANEL_CLOSE);
            self.status = None;
            self.damage.add(area);
        } else {
            self.close_menu();
            if self.start.is_some() {
                self.toggle_start();
            }
            self.has_news = false;
            let status =
                Status::new(self.taskbar.area, self.units, self.notes.len(), self.power.is_some());
            let area = self.panel_area(status.area);
            self.status = Some(status);
            self.damage.add(area);
            self.animate(Target::Status, Kind::Open, area, length::PANEL_OPEN);
        }
        self.damage.add(self.taskbar.place(Item::Clock));
    }

    /// Closes everything that floats above the windows.
    fn close_panels(&mut self) {
        self.close_menu();
        if self.start.is_some() {
            self.toggle_start();
        }
        if self.status.is_some() {
            self.toggle_status();
        }
    }

    fn open_menu(&mut self, items: Vec<Option<(String, Choice)>>, at: (i32, i32)) {
        self.close_menu();
        self.hide_tooltip();
        let menu = Menu::new(items, at, self.area(), self.units);
        let area = self.panel_area(menu.area);
        self.menu = Some(menu);
        self.damage.add(area);
        self.animate(Target::Menu, Kind::Open, area, length::MENU_OPEN);
    }

    fn close_menu(&mut self) {
        if let Some(menu) = self.menu.take() {
            self.ghosts.retain(|ghost| ghost.target != Target::Menu);
            self.damage.add(self.panel_area(menu.area));
        }
    }

    fn hide_tooltip(&mut self) {
        self.tooltip_at = None;
        if let Some((area, _)) = self.tooltip.take() {
            self.damage.add(area);
        }
    }

    fn open_desktop_menu(&mut self) {
        let start = |name: &str, program: &str| {
            Some((name.into(), Choice::Start(program.into(), String::new())))
        };
        let items = vec![
            start("Open Files", "files"),
            start("Open Terminal", "terminal"),
            None,
            Some(("Arrange icons".into(), Choice::ArrangeShortcuts)),
            Some(("Take a screenshot".into(), Choice::Screenshot)),
            start("Desktop settings", "settings"),
            None,
            Some(("Leave the desktop".into(), Choice::Leave)),
        ];
        self.open_menu(items, self.position);
    }

    fn open_shortcut_menu(&mut self, index: usize) {
        let mut items = vec![Some(("Open".into(), Choice::OpenShortcut(index)))];
        if self.settings.shortcuts[index].target == "bin" {
            items.push(Some(("Empty the bin".into(), Choice::EmptyBin)));
        }
        items.push(None);
        items.push(Some(("Remove from desktop".into(), Choice::RemoveShortcut(index))));
        self.open_menu(items, self.position);
    }

    fn open_app_menu(&mut self, index: usize) {
        let Some(app) = self.apps.get(index) else { return };
        let mut items = Vec::new();
        for window in self.manager.windows().iter().rev() {
            let client = self.clients.iter().find(|client| client.window == Some(window.id));
            if let Some(client) = client.filter(|client| client.app == app.program) {
                items.push(Some((client.title.clone(), Choice::Show(window.id))));
            }
        }
        let newest = items.first().cloned().flatten();
        if !items.is_empty() {
            items.push(None);
        }
        let program = app.program.clone();
        items.push(Some(("New window".into(), Choice::Start(program, String::new()))));
        if let Some((_, Choice::Show(id))) = newest {
            items.push(Some(("Close window".into(), Choice::Close(id))));
        }
        let place = self.taskbar.place(Item::App(index));
        self.open_menu(items, (place.x, self.taskbar.area.y - self.units.px(8)));
    }

    fn open_power_menu(&mut self) {
        let hit = self.start.as_ref().and_then(|start| start.place_of(&Hit::Power));
        let place = hit.unwrap_or(self.taskbar.area);
        let items = vec![
            Some(("Lock".into(), Choice::Lock)),
            Some(("Leave the desktop".into(), Choice::Leave)),
            None,
            Some(("Sleep".into(), Choice::Sleep)),
            Some(("Restart".into(), Choice::Restart)),
            Some(("Shut down".into(), Choice::ShutDown)),
        ];
        self.open_menu(items, (place.x, place.y - self.units.px(6)));
    }

    /// Does what is chosen in the menu, if anything is.
    fn use_menu(&mut self) {
        if let Some(choice) = self.menu.as_ref().and_then(Menu::choice) {
            self.close_menu();
            self.choose(choice);
        }
    }

    fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::Start(program, arguments) => {
                self.close_panels();
                self.launch(&program, &arguments);
            }
            Choice::OpenShortcut(index) => self.open_shortcut(index),
            Choice::RemoveShortcut(index) => {
                if index < self.settings.shortcuts.len() {
                    self.settings.shortcuts.remove(index);
                    self.changed_shortcuts();
                }
            }
            Choice::ArrangeShortcuts => {
                // The usual ones come back, and all others keep their order.
                let usual = settings::default_shortcuts();
                let mut all = usual.clone();
                let is_new = |s: &Shortcut| !usual.iter().any(|u| u.target == s.target);
                for shortcut in self.settings.shortcuts.drain(..).filter(is_new) {
                    let place = self.grid.free((0, 0), |cell| all.iter().any(|s| s.place == cell));
                    all.push(Shortcut { place, ..shortcut });
                }
                self.settings.shortcuts = all;
                self.changed_shortcuts();
            }
            Choice::EmptyBin => match settings::empty_bin() {
                Ok(()) => {}
                Err(e) => self.notify("Cannot empty the bin".into(), e.to_string()),
            },
            Choice::Show(id) => self.manager.raise(id),
            Choice::Close(id) => self.ask_to_close(id),
            Choice::Lock => {
                self.close_panels();
                self.ghosts.clear();
                self.is_locked = true;
                self.damage.add(self.area());
            }
            Choice::Sleep => {
                self.close_panels();
                if let Err(e) = power::sleep() {
                    self.notify("Cannot sleep".into(), e.to_string());
                }
            }
            Choice::Leave | Choice::Restart | Choice::ShutDown => self.leave(choice),
            Choice::Screenshot => self.take_screenshot(),
        }
    }

    fn changed_shortcuts(&mut self) {
        self.selected = None;
        self.hovered_icon = None;
        self.damage.add(self.area());
        self.save();
    }

    fn open_shortcut(&mut self, index: usize) {
        if let Some(shortcut) = self.settings.shortcuts.get(index) {
            match shortcuts::command(&shortcut.target) {
                Some((program, arguments)) => self.launch(&program, &arguments),
                None => {
                    let path = shortcut.target.clone();
                    self.open_path(&path);
                }
            }
        }
    }

    fn use_start(&mut self) {
        let Some(start) = &self.start else { return };
        match start.hit().cloned() {
            Some(Hit::App(index)) => {
                if let Some(program) = start.program(index).map(String::from) {
                    self.toggle_start();
                    self.launch(&program, "");
                }
            }
            Some(Hit::File(path)) => {
                self.toggle_start();
                self.open_path(&path);
            }
            Some(Hit::AllApps) => {
                self.damage.add(start.area);
                if let Some(start) = &mut self.start {
                    start.show_all();
                }
            }
            Some(Hit::Lock) => self.choose(Choice::Lock),
            Some(Hit::Power) => self.open_power_menu(),
            Some(Hit::Search) | None => {}
        }
    }

    fn use_taskbar(&mut self, item: Item) {
        match item {
            Item::Start | Item::Search => self.toggle_start(),
            Item::Network | Item::Sound | Item::Battery | Item::Clock => self.toggle_status(),
            Item::App(index) => {
                self.close_panels();
                let Some(program) = self.apps.get(index).map(|app| app.program.clone()) else {
                    return;
                };
                let is_mine = |id: WindowId| {
                    self.clients.iter().any(|c| c.window == Some(id) && c.app == program)
                };
                let active = self.manager.active();
                let newest =
                    self.manager.windows().iter().rev().map(|w| w.id).find(|&id| is_mine(id));
                match newest {
                    None => self.launch(&program, ""),
                    Some(id) if active == Some(id) => self.manager.minimize(id),
                    Some(id) => self.manager.raise(id),
                }
            }
        }
    }

    // Sound.

    /// Notices when somebody else changes the volume.
    fn check_power(&mut self) {
        let now = time();
        if now < self.power_at {
            return;
        }
        // The first answer needs a moment after the start. After that, a computer
        // without a battery does not need many looks.
        self.power_at = now
            + match self.power {
                Some(_) => 10_000_000,
                None if now < 30_000_000 => 2_000_000,
                None => 60_000_000,
            };
        let new = Power::read().battery();
        if new == self.power {
            return;
        }
        let has_changed = new.is_some() != self.power.is_some();
        self.power = new;
        if has_changed {
            let (area, has_battery) = (self.area(), new.is_some());
            self.taskbar = Taskbar::new(area, self.units, &self.shown_apps, has_battery);
            self.damage.add(self.taskbar.area);
        }
        self.damage.add(self.taskbar.place(Item::Battery));
        if self.status.is_some() {
            self.toggle_status();
            self.toggle_status();
        }
        let low = new.filter(|battery| {
            battery.state == State::Discharging && battery.percent.is_some_and(|p| p <= LOW)
        });
        if let Some(battery) = low.filter(|_| !self.is_warned) {
            self.notify(status::battery(battery).0, "Plug in the computer soon".into());
        }
        self.is_warned = low.is_some();
    }

    /// The computer has slept, and nothing is left on the screen.
    fn wake_up(&mut self) {
        (self.next_minute, self.power_at) = (0, 0);
        self.logo_key = false;
        self.damage.add(self.area());
    }

    fn check_volume(&mut self) {
        let new = sound::volume();
        if new != self.volume {
            self.volume = new;
            if let Some(Volume { level, is_muted }) = new {
                (self.settings.volume, self.settings.is_muted) = (level, is_muted);
            }
            self.show_volume();
        }
    }

    fn show_volume(&mut self) {
        self.damage.add(self.taskbar.place(Item::Sound));
        if let Some(status) = &self.status {
            self.damage.add(status.area);
        }
    }

    fn set_volume(&mut self, volume: Volume) {
        if self.volume.is_some_and(|old| old != volume) && sound::set_volume(volume).is_ok() {
            self.volume = Some(volume);
            (self.settings.volume, self.settings.is_muted) = (volume.level, volume.is_muted);
            self.show_volume();
        }
    }

    fn change_volume(&mut self, by: i32) {
        if let Some(Volume { level, .. }) = self.volume {
            let level = (i32::from(level) + by).clamp(0, 100) as u8;
            self.set_volume(Volume { level, is_muted: false });
        }
    }

    fn toggle_sound(&mut self) {
        if let Some(volume) = self.volume {
            self.set_volume(Volume { is_muted: !volume.is_muted, ..volume });
            self.save();
        }
    }

    fn slide(&mut self, x: i32) {
        if let Some(status) = &self.status {
            let level = status.level_at(x);
            self.set_volume(Volume { level, is_muted: false });
        }
    }

    /// Whether the mouse is where the wheel changes the volume.
    fn is_on_volume(&self) -> bool {
        let (x, y) = self.position;
        self.taskbar.at(x, y) == Some(Item::Sound)
            || self.status.as_ref().is_some_and(|status| status.is_on_slider(x, y))
    }

    fn play_chime(&mut self) {
        // Without a card, there is nothing to hear.
        let Ok(sound) = Sound::open() else { return };
        if self.chime.is_empty() {
            self.chime = luxe_sound::chime();
        }
        // Short enough to never wait.
        let _ = sound.play(&self.chime);
    }

    // Mouse and keyboard.

    fn handle_input(&mut self, event: InputEvent) {
        let area = self.area();
        self.follow_logo_key(&event);
        if self.is_locked
            && matches!(event, InputEvent::Button { .. } | InputEvent::Key { key: Some(_), .. })
        {
            // There are no passwords yet, so anything opens the lock.
            if matches!(
                event,
                InputEvent::Button { pressed: true, .. } | InputEvent::Key { pressed: true, .. }
            ) {
                self.is_locked = false;
                self.damage.add(area);
            }
            return;
        }
        match event {
            InputEvent::Motion { x, y } => {
                self.position.0 = (self.position.0 + x).clamp(0, area.width - 1);
                self.position.1 = (self.position.1 + y).clamp(0, area.height - 1);
                self.handle_motion();
            }
            InputEvent::Position { x, y } => {
                let scale = |value: u16, size: i32| {
                    (i64::from(value) * i64::from(size - 1) / 65_535) as i32
                };
                self.position = (scale(x, area.width), scale(y, area.height));
                self.handle_motion();
            }
            InputEvent::Button { button, pressed: true } => self.handle_press(button),
            InputEvent::Button { button, pressed: false } => self.handle_release(button),
            InputEvent::Woken => self.wake_up(),
            InputEvent::Wheel { steps } => {
                if let Some(start) = &mut self.start
                    && start.area.contains(self.position.0, self.position.1)
                {
                    start.scroll(steps);
                    self.damage.add(start.area);
                } else if self.is_on_volume() {
                    self.change_volume(steps * 4);
                    self.save();
                } else if let Some(id) = self.over {
                    self.send_pointer(id, PointerAction::Wheel(steps));
                }
            }
            InputEvent::Key { pressed: true, key: Some(key), modifiers, .. } => {
                self.handle_key(key, modifiers);
            }
            InputEvent::Key { .. } => {}
        }
    }

    fn send_pointer(&mut self, id: WindowId, action: PointerAction) {
        let Some(window) = self.manager.find(id) else { return };
        let content = self.manager.content(window.frame);
        let (x, y) = (self.position.0 - content.x, self.position.1 - content.y);
        if let Some(client) = self.client(id) {
            client.send(&Event::Pointer { x, y, action });
        }
    }

    /// The logo key opens the Start menu if it is pressed alone.
    fn follow_logo_key(&mut self, event: &InputEvent) {
        match *event {
            InputEvent::Key { pressed: true, key: None, modifiers, .. } if modifiers.system => {
                self.logo_key = true;
            }
            InputEvent::Key { pressed: false, key: None, modifiers, .. }
                if self.logo_key && !modifiers.system =>
            {
                self.logo_key = false;
                if !self.is_locked {
                    self.toggle_start();
                }
            }
            InputEvent::Key { .. } | InputEvent::Button { .. } => self.logo_key = false,
            _ => {}
        }
    }

    /// Whether a point is on a panel, which hides everything below from the mouse.
    fn is_on_panel(&self, x: i32, y: i32) -> bool {
        self.taskbar.area.contains(x, y)
            || self.start.as_ref().is_some_and(|start| start.area.contains(x, y))
            || self.status.as_ref().is_some_and(|status| status.area.contains(x, y))
    }

    fn icon_at(&self, x: i32, y: i32) -> Option<usize> {
        let hit = |shortcut: &Shortcut| self.grid.place(shortcut.place).contains(x, y);
        self.settings.shortcuts.iter().position(hit)
    }

    fn handle_motion(&mut self) {
        let (x, y) = self.position;
        if self.is_locked {
            return;
        }
        if let Some(menu) = &mut self.menu {
            if menu.motion(x, y) {
                self.damage.add(menu.area);
            }
            return;
        }
        if self.is_sliding {
            return self.slide(x);
        }
        if self.move_icon() {
            return;
        }
        let is_busy = self.manager.is_dragging() || self.held.is_some();
        let on_panel = !is_busy && self.is_on_panel(x, y);
        if let Some(start) = &mut self.start
            && start.motion(x, y)
        {
            self.damage.add(start.area);
        }
        let item = if is_busy { None } else { self.taskbar.at(x, y) };
        if item != self.taskbar.hovered {
            self.hide_tooltip();
            for item in [item, self.taskbar.hovered].into_iter().flatten() {
                self.damage.add(self.taskbar.place(item));
            }
            self.taskbar.hovered = item;
            self.tooltip_at = item.map(|_| time() + length::TOOLTIP_DELAY);
        }
        self.manager.motion(x, y);
        let under = if on_panel { None } else { self.manager.at(x, y) };
        let icon = if on_panel || under.is_some() || is_busy { None } else { self.icon_at(x, y) };
        if icon != self.hovered_icon {
            for icon in [icon, self.hovered_icon].into_iter().flatten() {
                if let Some(shortcut) = self.settings.shortcuts.get(icon) {
                    self.damage.add(self.grid.place(shortcut.place));
                }
            }
            self.hovered_icon = icon;
        }
        let over = self.held.or_else(|| match under {
            Some((id, Part::Content)) if !self.manager.is_dragging() => Some(id),
            _ => None,
        });
        if over != self.over {
            if let Some(old) = self.over {
                self.send_pointer(old, PointerAction::Leave);
            }
            self.over = over;
        }
        if let Some(id) = over {
            self.send_pointer(id, PointerAction::Move);
        }
    }

    /// Where a dragged icon is right now.
    fn dragged_place(&self, drag: &IconDrag) -> Option<Rect> {
        let place = self.grid.place(self.settings.shortcuts.get(drag.index)?.place);
        let (dx, dy) = (self.position.0 - drag.start.0, self.position.1 - drag.start.1);
        Some(place.moved(dx, dy))
    }

    /// Returns whether an icon follows the mouse.
    fn move_icon(&mut self) -> bool {
        let Some(mut drag) = self.icon_drag.take() else { return false };
        let (dx, dy) = (self.position.0 - drag.start.0, self.position.1 - drag.start.1);
        drag.moving |= dx.abs().max(dy.abs()) >= 5 * self.units.scale;
        let moving = drag.moving;
        self.icon_drag = Some(drag);
        moving
    }

    fn handle_press(&mut self, button: u8) {
        let (x, y) = self.position;
        self.hide_tooltip();
        if let Some(menu) = &self.menu {
            if !menu.area.contains(x, y) {
                self.close_menu();
                // The same click may go on to close the Start menu.
                if !self.is_on_panel(x, y) {
                    self.close_panels();
                }
            }
            return;
        }
        if button == 0
            && self.volume.is_some()
            && let Some(status) = &self.status
        {
            if status.is_on_slider(x, y) {
                self.is_sliding = true;
                return self.slide(x);
            }
            if status.speaker.contains(x, y) {
                return self.toggle_sound();
            }
        }
        if self.is_on_panel(x, y) {
            match (button, self.taskbar.at(x, y)) {
                (0, Some(item)) => self.use_taskbar(item),
                (1, Some(Item::App(index))) => self.open_app_menu(index),
                (0, None) if !self.taskbar.area.contains(x, y) => self.use_start(),
                _ => {}
            }
            return;
        }
        let had_panels = self.start.is_some() || self.status.is_some();
        self.close_panels();
        let part = self.manager.at(x, y);
        if part.is_none() {
            self.press_desktop(button, had_panels);
        } else {
            self.select(None);
        }
        if button != 0 {
            if let Some((id, Part::Content)) = part {
                self.manager.raise(id);
                self.held = Some(id);
                self.send_pointer(id, PointerAction::Press(button));
            }
            return;
        }
        if let Outcome::Content(id) = self.manager.press(x, y, time()) {
            self.held = Some(id);
            self.send_pointer(id, PointerAction::Press(button));
        }
    }

    fn select(&mut self, icon: Option<usize>) {
        for icon in [icon, self.selected].into_iter().flatten() {
            if let Some(shortcut) = self.settings.shortcuts.get(icon) {
                self.damage.add(self.grid.place(shortcut.place));
            }
        }
        self.selected = icon;
    }

    fn press_desktop(&mut self, button: u8, had_panels: bool) {
        let (x, y) = self.position;
        let icon = self.icon_at(x, y);
        self.select(icon);
        match (button, icon) {
            (0, Some(index)) => {
                let now = time();
                if self.last_icon_click.1 == index
                    && now.saturating_sub(self.last_icon_click.0) < DOUBLE_CLICK
                {
                    self.last_icon_click = (0, 0);
                    self.open_shortcut(index);
                } else {
                    self.last_icon_click = (now, index);
                    self.icon_drag = Some(IconDrag { index, start: (x, y), moving: false });
                }
            }
            (1, Some(index)) => self.open_shortcut_menu(index),
            (1, None) if !had_panels => self.open_desktop_menu(),
            _ => {}
        }
    }

    fn handle_release(&mut self, button: u8) {
        let (x, y) = self.position;
        if self.menu.is_some() {
            return self.use_menu();
        }
        if button == 0 && core::mem::take(&mut self.is_sliding) {
            // So that everybody hears how loud it is now.
            self.play_chime();
            self.save();
            return;
        }
        if let Some(drag) = self.icon_drag.take_if(|_| button == 0)
            && drag.moving
        {
            self.drop_icon(&drag);
        }
        if let Some(id) = self.held.take() {
            self.send_pointer(id, PointerAction::Release(button));
        }
        if button == 0
            && let Outcome::Close(id) = self.manager.release(x, y)
        {
            self.ask_to_close(id);
        }
        self.handle_motion();
    }

    /// Puts a dragged icon into the nearest cell. An icon that is there already
    /// goes to where this one came from.
    fn drop_icon(&mut self, drag: &IconDrag) {
        let Some(place) = self.dragged_place(drag) else { return };
        let middle = (place.x + place.width / 2, place.y + place.height / 2);
        let cell = self.grid.nearest(middle.0, middle.1);
        let old = self.settings.shortcuts[drag.index].place;
        if let Some(other) = self.settings.shortcuts.iter_mut().find(|s| s.place == cell) {
            other.place = old;
        }
        self.settings.shortcuts[drag.index].place = cell;
        self.changed_shortcuts();
    }

    fn handle_key(&mut self, key: Key, modifiers: Modifiers) {
        if let Some(menu) = &mut self.menu {
            match key {
                Key::Up | Key::Down => {
                    menu.step(key == Key::Up);
                    self.damage.add(menu.area);
                }
                Key::Enter => self.use_menu(),
                Key::Escape => self.close_menu(),
                _ => {}
            }
            return;
        }
        // The logo key belongs to the host in most virtual machines, so there are
        // others that do the same.
        let opens_start = key == Key::Function(10) || key == Key::Escape && modifiers.control;
        if opens_start {
            return self.toggle_start();
        }
        if let Some(start) = &mut self.start {
            self.damage.add(start.area);
            match key {
                Key::Escape => self.toggle_start(),
                Key::Enter => self.use_start(),
                Key::Character(c) => start.push(c),
                Key::Backspace => start.backspace(),
                Key::Down | Key::Right | Key::Tab => start.step(1),
                Key::Up | Key::Left => start.step(-1),
                _ => {}
            }
            return;
        }
        if self.status.is_some() && key == Key::Escape {
            return self.toggle_status();
        }
        match key {
            Key::VolumeUp => self.change_volume(5),
            Key::VolumeDown => self.change_volume(-5),
            Key::Mute => return self.toggle_sound(),
            _ => {}
        }
        if matches!(key, Key::VolumeUp | Key::VolumeDown) {
            return self.save();
        }
        if key == Key::PrintScreen {
            return self.take_screenshot();
        }
        let active = self.manager.active();
        let arrange = modifiers.system || modifiers.control && modifiers.alt;
        match (key, active) {
            (Key::Tab, _) if modifiers.alt => self.manager.switch(),
            (Key::Function(4), Some(id)) if modifiers.alt => self.ask_to_close(id),
            (Key::Left, Some(id)) if arrange => self.manager.arrange(id, Some(Place::Left)),
            (Key::Right, Some(id)) if arrange => self.manager.arrange(id, Some(Place::Right)),
            (Key::Up, Some(id)) if arrange => self.manager.arrange(id, Some(Place::Full)),
            (Key::Down, Some(id)) if arrange => {
                if self.manager.find(id).is_some_and(|window| window.place.is_some()) {
                    self.manager.arrange(id, None);
                } else {
                    self.manager.minimize(id);
                }
            }
            (key, Some(id)) => {
                if let Some(client) = self.client(id) {
                    client.send(&Event::Key { key, modifiers });
                }
            }
            (_, None) => {}
        }
    }

    fn ask_to_close(&mut self, id: WindowId) {
        if let Some(client) = self.client(id)
            && !client.send(&Event::Close)
        {
            // It does not listen any more, so take the window away.
            client.is_gone = true;
        }
    }

    // Pictures.

    /// Finds out what looks different now and tells programs about new sizes.
    fn follow_changes(&mut self) {
        let active = self.manager.active();
        let hovered = self.manager.hovered();
        let mut now = Vec::new();
        for window in self.manager.windows() {
            let client = self.clients.iter_mut().find(|c| c.window == Some(window.id));
            let Some(client) = client else { continue };
            let is_active = active == Some(window.id);
            let content = self.manager.content(window.frame);
            let told = (content.width, content.height, is_active);
            if client.told != Some(told) {
                let (width, height, active) = told;
                let event = Event::Configure { width, height, scale: self.style.scale, active };
                if client.send(&event) {
                    client.told = Some(told);
                }
            }
            if !window.minimized && client.is_drawn && client.buffer.is_some() {
                now.push(Drawn {
                    id: window.id,
                    frame: window.frame,
                    is_placed: window.place.is_some(),
                    is_active,
                    hovered: hovered.filter(|(id, _)| *id == window.id).map(|(_, part)| part),
                    title: client.title.clone(),
                });
            }
        }
        if now != self.drawn {
            // Windows that were hidden go away with a movement.
            let is_there = |list: &[Drawn], id| list.iter().any(|drawn| drawn.id == id);
            let hidden: Vec<_> =
                self.drawn.iter().map(|w| w.id).filter(|&id| !is_there(&now, id)).collect();
            for id in hidden {
                // Closed ones have started their own already.
                if self.manager.find(id).is_some() {
                    self.animate_window(id, Kind::Minimize);
                }
            }
            let new: Vec<_> =
                now.iter().map(|w| w.id).filter(|&id| !is_there(&self.drawn, id)).collect();
            let changed = now
                .iter()
                .enumerate()
                .filter(|(index, new)| self.drawn.get(*index) != Some(new))
                .map(|(_, new)| new);
            let gone = self
                .drawn
                .iter()
                .enumerate()
                .filter(|(index, old)| now.get(*index) != Some(old))
                .map(|(_, old)| old);
            for window in changed.chain(gone) {
                self.damage.add(self.style.area(window.frame, window.is_placed));
            }
            self.drawn = now;
            for id in new {
                self.animate_window(id, Kind::Open);
            }
        }
        self.follow_states();

        let preview = self.manager.preview();
        if preview != self.preview {
            [self.preview, preview].into_iter().flatten().for_each(|area| self.damage.add(area));
            self.preview = preview;
        }

        let shape = self.pointer_shape();
        if shape != self.pointer.shape {
            self.pointer = Pointer::new(shape, self.style.scale);
        }
        if let Some(drag) = self.icon_drag.as_ref().filter(|drag| drag.moving)
            && self.pointer.area(self.position.0, self.position.1) != self.drawn_position
            && let Some(place) = self.dragged_place(drag)
        {
            let old = self.pointer.area(0, 0);
            let (x, y) = (self.drawn_position.x - old.x, self.drawn_position.y - old.y);
            self.damage.add(place.moved(x - self.position.0, y - self.position.1));
            self.damage.add(place);
        }
        let area = self.pointer.area(self.position.0, self.position.1);
        if area != self.drawn_position {
            self.damage.add(self.drawn_position);
            self.damage.add(area);
            self.drawn_position = area;
        }
    }

    /// Finds out which programs have windows, for the taskbar.
    fn follow_states(&mut self) {
        let active = self.manager.active();
        let state = |app: &App| {
            let mut windows = self.clients.iter().filter(|c| c.app == app.program && c.is_drawn);
            let is_active = |c: &Client| c.window.is_some() && c.window == active;
            (windows.clone().next().is_some(), windows.any(is_active))
        };
        let states: Vec<_> = self.apps.iter().map(state).collect();
        let is_shown = |index: &usize| self.apps[*index].pinned || states[*index].0;
        let shown: Vec<usize> = (0..self.apps.len()).filter(is_shown).collect();
        if shown != self.shown_apps {
            self.taskbar = Taskbar::new(self.area(), self.units, &shown, self.power.is_some());
            self.shown_apps = shown;
            self.damage.add(self.taskbar.area);
            self.tooltip_at = None;
        }
        for (index, state) in states.iter().enumerate() {
            if self.states.get(index) != Some(state) {
                // The mark reaches a little below.
                self.damage.add(self.taskbar.place(Item::App(index)).inset(-self.units.px(5)));
            }
        }
        self.states = states;
    }

    fn pointer_shape(&self) -> Shape {
        let on_panel = self.is_on_panel(self.position.0, self.position.1);
        let is_free = !self.manager.is_dragging() && self.held.is_none();
        if self.menu.is_some() || self.is_locked || on_panel && is_free {
            return Shape::Arrow;
        }
        if let Some(sides) = self.manager.grabbed_sides() {
            return sides.into();
        }
        let client = self.clients.iter().find(|c| self.over.is_some() && c.window == self.over);
        client.map_or(Shape::Arrow, |client| client.cursor.into())
    }

    /// Blurs what is behind panels that lie above windows.
    fn update_glass(&mut self, damage: &mut Damage) {
        if self.glazing.quality != Quality::Full || self.is_locked {
            return;
        }
        let mut panels = vec![self.taskbar.area];
        panels.extend(self.start.as_ref().map(|start| start.area));
        panels.extend(self.status.as_ref().map(|status| status.area));
        panels.extend(self.menu.as_ref().map(|menu| menu.area));
        let reach = BLUR * self.units.scale;
        let mut old = core::mem::take(&mut self.glazing.live);
        let (width, height) = (self.screen.info.width, self.screen.info.height);
        for panel in panels {
            let region = panel.inset(-reach).intersect(self.area());
            let has_windows = self.drawn.iter().any(|w| !w.frame.intersect(panel).is_empty());
            let known = old.iter().position(|backdrop| backdrop.area() == region);
            let known = known.map(|index| old.swap_remove(index));
            let is_touched = damage.parts().iter().any(|part| !part.intersect(region).is_empty());
            match (has_windows, known) {
                (false, None) => {}
                (false, Some(_)) => damage.add(panel),
                (true, Some(known)) if !is_touched => self.glazing.live.push(known),
                (true, _) => {
                    let mut pixels = core::mem::take(&mut self.picture);
                    if let Some(mut surface) = Surface::new(&mut pixels, width, height) {
                        surface.set_clip(region);
                        self.draw_below(&mut surface, region);
                        self.glazing.live.push(Backdrop::new(&surface, region, reach));
                    }
                    self.picture = pixels;
                    damage.add(region);
                }
            }
        }
    }

    fn draw(&mut self) {
        let start = time();
        let area = self.area();
        let mut damage = self.damage.take();
        self.update_glass(&mut damage);
        let mut pixels = core::mem::take(&mut self.picture);
        let (width, height) = (self.screen.info.width, self.screen.info.height);
        if let Some(mut surface) = Surface::new(&mut pixels, width, height) {
            for part in damage.parts() {
                let part = part.intersect(area);
                if part.is_empty() {
                    continue;
                }
                surface.set_clip(part);
                self.draw_scene(&mut surface, part, true);
                for y in part.y..part.bottom() {
                    let row = surface.row(y, part.x, part.width);
                    self.screen.show(part.x as usize, y as usize, row);
                }
            }
        }
        self.picture = pixels;
        for client in self.clients.iter_mut().filter(|client| client.wants_frame) {
            client.wants_frame = !client.send(&Event::Frame);
        }
        let took = time() - start;
        self.pictures += 1;
        self.total_time += took;
        self.longest = self.longest.max(took);
    }

    /// Draws everything into the clip area `part`.
    fn draw_scene(&mut self, surface: &mut Surface, part: Rect, with_pointer: bool) {
        if self.is_locked {
            self.draw_lock(surface);
        } else {
            self.draw_below(surface, part);
            self.draw_panels(surface);
        }
        if with_pointer {
            self.pointer.draw(surface, self.position.0, self.position.1);
        }
    }

    /// Wallpaper, icons and windows.
    fn draw_below(&mut self, surface: &mut Surface, part: Rect) {
        // Start with the highest window that hides everything below it.
        let is_hidden =
            |id: WindowId| self.ghosts.iter().any(|ghost| ghost.hides(Target::Window(id)));
        let first = self.drawn.iter().rposition(|window| {
            !is_hidden(window.id)
                && self.style.solid(window.frame, window.is_placed).contains_rect(part)
        });
        if first.is_none() {
            self.wallpaper.draw(surface);
            self.draw_widgets(surface);
        }
        for window in &self.drawn[first.unwrap_or(0)..] {
            let touches = self.style.area(window.frame, window.is_placed).intersect(part);
            let client = self.clients.iter().find(|client| client.window == Some(window.id));
            let Some(client) = client else { continue };
            let Some(buffer) = &client.buffer else { continue };
            let is_hidden = self.ghosts.iter().any(|ghost| ghost.hides(Target::Window(window.id)));
            if touches.is_empty() || is_hidden {
                continue;
            }
            let app = self.apps.iter().find(|app| app.program == client.app);
            let look = Look {
                frame: window.frame,
                content: self.manager.content(window.frame),
                is_placed: window.is_placed,
                is_active: window.is_active,
                hovered: window.hovered,
                title: &window.title,
                icon: app.map_or("file", |app| &app.icon),
                buffer,
            };
            let tools = (&mut self.fonts, &mut self.icons);
            self.style.draw(&look, surface, tools, &self.wallpaper);
        }
        let now = time();
        for ghost in self.ghosts.iter().filter(|g| matches!(g.target, Target::Window(_))) {
            ghost.draw(surface, now);
        }
        if let Some(preview) = self.preview {
            let s = self.style.scale;
            let area = preview.inset(8 * s);
            surface.glow(area, 18 * s, palette::ELECTRIC_PURPLE, 44);
            surface.ring(area, 18 * s, 2 * s, palette::SOFT_PURPLE, 170);
        }
    }

    /// Icons and clock on the desktop.
    fn draw_widgets(&mut self, surface: &mut Surface) {
        let u = self.units;
        let clock = self.clock_area();
        if self.settings.clock_widget && !clock.intersect(surface.clip()).is_empty() {
            let white = palette::PLATINUM_WHITE;
            let right = |fonts: &mut Fonts, weight, size, text: &str| {
                clock.right() - u.px(6) - fonts.face(weight).measure(text, size)
            };
            let size = u.text(88);
            let x = right(&mut self.fonts, Weight::Light, size, &self.clock);
            let place = (x, clock.y + u.px(86));
            surface.write((&mut self.fonts.light, size), place, white, &self.clock);
            let size = u.text(21);
            let x = right(&mut self.fonts, Weight::Regular, size, &self.date);
            let place = (x, clock.y + u.px(122));
            surface.write((&mut self.fonts.regular, size), place, white, &self.date);
        }
        let dragged = self.icon_drag.as_ref().filter(|drag| drag.moving);
        for (index, shortcut) in self.settings.shortcuts.iter().enumerate() {
            let (icon, name) = shortcuts::describe(shortcut, &self.apps);
            let mut place = self.grid.place(shortcut.place);
            let mut opacity = 255;
            if let Some(drag) = dragged.filter(|drag| drag.index == index) {
                place = self.dragged_place(drag).unwrap_or(place);
                opacity = 190;
            }
            let state = (self.hovered_icon == Some(index), self.selected == Some(index), opacity);
            let tools = (&mut self.fonts, &mut self.icons);
            self.grid.draw(surface, (&icon, &name), place, state, tools);
        }
    }

    /// Taskbar, Start menu, status, menus and tooltip.
    fn draw_panels(&mut self, surface: &mut Surface) {
        let glass = (&self.glazing, &self.wallpaper);
        let (fonts, icons, shadow) = (&mut self.fonts, &mut self.icons, &self.style.shadow);
        let contents = Contents {
            apps: &self.apps,
            states: &self.states,
            clock: &self.clock,
            start_is_open: self.start.is_some(),
            panel_is_open: self.status.is_some(),
            network: status::network(self.network.as_ref()).0,
            sound: status::sound(self.volume),
            battery: self.power,
            has_news: self.has_news,
        };
        let is_shown = |target| !self.ghosts.iter().any(|ghost| ghost.hides(target));
        self.taskbar.draw(surface, &contents, fonts, icons, glass);
        if let Some(start) = self.start.as_ref().filter(|_| is_shown(Target::Start)) {
            start.draw(surface, fonts, icons, shadow, glass);
        }
        if let Some(status) = self.status.as_ref().filter(|_| is_shown(Target::Status)) {
            let contents =
                (&*self.date, &self.notes, self.network.as_ref(), self.volume, self.power);
            status.draw(surface, contents, fonts, icons, shadow, glass);
        }
        let now = time();
        for ghost in
            self.ghosts.iter().filter(|g| matches!(g.target, Target::Start | Target::Status))
        {
            ghost.draw(surface, now);
        }
        if let Some(menu) = self.menu.as_ref().filter(|_| is_shown(Target::Menu)) {
            menu.draw(surface, fonts, shadow, glass);
        }
        for ghost in self.ghosts.iter().filter(|ghost| ghost.target == Target::Menu) {
            ghost.draw(surface, now);
        }
        if let Some((area, text)) = &self.tooltip {
            let s = self.units.scale;
            let radius = self.units.px(10);
            design::menu(radius, s).draw(surface, *area, glass.0.behind(*area, glass.1));
            let font = (Weight::Regular, self.units.text(14));
            design::centered(surface, fonts, *area, font, palette::PLATINUM_WHITE, text);
        }
    }

    fn draw_lock(&mut self, surface: &mut Surface) {
        let (u, area) = (self.units, self.area());
        self.wallpaper.draw(surface);
        let glass = luxe_graphics::Glass { edge: 0, shine: 0, ..design::panel(0, u.scale) };
        glass.draw(surface, area, self.glazing.behind(area, &self.wallpaper));
        let white = palette::PLATINUM_WHITE;
        let line = |y: i32, height: i32| Rect::new(area.x, y, area.width, height);
        let top = area.height / 2 - u.px(170);
        let fonts = &mut self.fonts;
        let big = (Weight::Light, u.text(128));
        design::centered(surface, fonts, line(top, u.px(150)), big, white, &self.clock);
        let font = (Weight::Regular, u.text(26));
        design::centered(surface, fonts, line(top + u.px(160), u.px(40)), font, white, &self.date);
        let font = (Weight::Regular, u.text(17));
        let quiet = palette::SECONDARY_TEXT;
        let place = line(area.height - u.px(120), u.px(30));
        design::centered(surface, fonts, place, font, quiet, "Click or press a key to go on");
    }
}
