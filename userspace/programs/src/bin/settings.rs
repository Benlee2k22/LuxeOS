//! Settings of the desktop and facts about the computer.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use luxe_network::settings::{Manual, parse_network, parse_servers};
use luxe_network::zones::{self, ZONES, Zone};
use luxe_network_protocol::parse_address;
use luxe_programs::packages::{UPDATE_CHOICES, Updates};
use luxe_programs::settings::{self, BIN, OWN_WALLPAPER, QUALITIES, Settings};
use luxe_programs::{size, walk};
use luxe_sdk::sound::{self, Sound, Volume};
use luxe_sdk::system::{self, Report, report};
use luxe_sdk::{arguments, files};
use luxe_ui::{App, Cell, Element, TextStyle, button, row, text};
use luxe_web::{Shown, Status, Watcher};

luxe_sdk::program!(main);

#[derive(Clone)]
enum Message {
    Screen(usize),
    Volume(i32),
    Mute,
    Sounds,
    Listen,
    Page(usize),
    Quality(usize),
    Animations,
    Wallpaper(usize),
    ChoosePicture,
    LongClock,
    Widget,
    Name(String),
    OpenBin,
    Zone(usize),
    SetsClock,
    /// Looks at the network again.
    Tick,
    /// An address from the router, or one that is typed here.
    ByHand(usize),
    Address(String),
    Router(String),
    Servers(String),
    UseNetwork,
    Updates(usize),
    OpenStore,
}

/// What is typed about the network, until somebody uses it.
#[derive(Default)]
struct Draft {
    by_hand: bool,
    address: String,
    router: String,
    servers: String,
}

impl Draft {
    fn new(settings: &luxe_network::settings::Settings) -> Self {
        let shown = |address: &[u8; 4]| Shown(*address).to_string();
        let manual = settings.manual.as_ref();
        Self {
            by_hand: manual.is_some(),
            address: manual
                .map_or(String::new(), |m| format!("{}/{}", shown(&m.address), m.prefix)),
            router: manual.and_then(|m| m.router.as_ref()).map_or(String::new(), shown),
            servers: settings.servers.iter().map(shown).collect::<Vec<_>>().join(" "),
        }
    }

    /// Checks everything and says what is wrong.
    fn read(&self, sets_clock: bool) -> Result<luxe_network::settings::Settings, &'static str> {
        let mut manual = None;
        if self.by_hand {
            let (address, prefix) = parse_network(&self.address)
                .ok_or("The address should look like 192.168.1.20/24")?;
            let router = match self.router.trim() {
                "" => None,
                text => Some(parse_address(text).ok_or("The router should look like 192.168.1.1")?),
            };
            manual = Some(Manual { address, prefix, router });
        }
        let servers = parse_servers(&self.servers)
            .ok_or("Name servers are up to three addresses, such as 1.1.1.1 9.9.9.9")?;
        Ok(luxe_network::settings::Settings { manual, servers, sets_clock })
    }
}

const PAGES: [&str; 8] =
    ["Look", "Clock", "Sound", "Network", "Updates", "Person", "Storage", "About"];
/// Places in that list.
const SOUND: usize = 2;
const NETWORK: usize = 3;
const UPDATES: usize = 4;
const PERSON: usize = 5;
const STORAGE: usize = 6;
const ABOUT: usize = 7;

struct Page {
    page: usize,
    is_new_page: bool,
    settings: Settings,
    /// The settings on the disk are older.
    changed: bool,
    problem: String,
    /// Sizes that the screen can have.
    sizes: Vec<(u32, u32)>,
    open: Option<String>,
    /// Names and values, from when the page was opened.
    facts: Vec<(String, String)>,
    /// Bytes in use and in total.
    space: (u64, u64),
    network: luxe_network::settings::Settings,
    draft: Draft,
    zone: &'static Zone,
    watcher: Option<Watcher>,
    status: Option<Status>,
    updates: Updates,
}

/// Name and explanation on the left, a control on the right.
fn setting(name: &str, about: &str, control: Element<Message>) -> Element<Message> {
    let words = Element::Column {
        gap: 2,
        padding: 0,
        children: vec![text(name, TextStyle::Body), text(about, TextStyle::Quiet)],
    };
    row(vec![Element::Wide(Box::new(words)), control])
}

fn toggle(on: bool, message: Message) -> Element<Message> {
    Element::Toggle { label: String::new(), on, message }
}

fn card(title: &str, mut children: Vec<Element<Message>>) -> Element<Message> {
    children.insert(0, text(title, TextStyle::Heading));
    Element::Card(Box::new(Element::Column { gap: 14, padding: 0, children }))
}

fn read_text(path: &str) -> String {
    String::from_utf8(files::read(path).unwrap_or_default()).unwrap_or_default()
}

/// Lines of the kernel about the whole computer.
fn lines(which: Report) -> Vec<(String, String)> {
    let text = report(which).unwrap_or_default();
    let lines = text.lines().filter_map(|line| line.split_once('\t'));
    lines.map(|(name, value)| (name.into(), value.into())).collect()
}

/// Bytes of all files in a folder.
fn bytes_in(folder: &str) -> u64 {
    let mut all = 0;
    // A folder that is missing is empty.
    let _ = walk(folder, &mut |_, _, info| {
        all += if info.is_folder() { 0 } else { info.size };
        Ok(())
    });
    all
}

impl Page {
    fn look(&self) -> Vec<Element<Message>> {
        let s = &self.settings;
        let chosen = QUALITIES.iter().position(|(quality, _)| *quality == s.quality).unwrap_or(0);
        let has_own = files::info(OWN_WALLPAPER).is_ok();
        let choice = Element::Choice {
            options: vec!["Luxe OS".into(), "Own picture".into()],
            chosen: usize::from(s.own_wallpaper),
            message: Message::Wallpaper,
        };
        let items = self.sizes.iter().enumerate().map(|(index, size)| Element::Item {
            cells: vec![Cell {
                text: format!("{} × {}", size.0, size.1),
                width: 0,
                right: false,
                quiet: false,
            }],
            selected: s.screen == Some(*size),
            message: Some(Message::Screen(index)),
        });
        let about = if self.sizes.is_empty() {
            "This screen keeps the size that the computer has chosen"
        } else {
            "Changes at once. Windows stay open"
        };
        let mut screen = vec![text(about, TextStyle::Quiet)];
        if !self.sizes.is_empty() {
            screen.push(Element::Column { gap: 2, padding: 0, children: items.collect() });
        }
        vec![
            card(
                "Wallpaper",
                vec![
                    setting(
                        "Picture",
                        if has_own {
                            "Behind everything else"
                        } else {
                            "Choose your own in Photos"
                        },
                        choice,
                    ),
                    setting(
                        "Another picture",
                        "Open one in Photos and use it as the wallpaper",
                        button("Open Photos", Message::ChoosePicture),
                    ),
                ],
            ),
            card(
                "Effects",
                vec![
                    setting(
                        "Visual quality",
                        match chosen {
                            0 => "No glass, no movement",
                            1 => "Glass over the wallpaper",
                            _ => "Glass over everything",
                        },
                        Element::Choice {
                            options: QUALITIES.iter().map(|(_, name)| (*name).into()).collect(),
                            chosen,
                            message: Message::Quality,
                        },
                    ),
                    setting(
                        "Animations",
                        "Windows and menus appear smoothly",
                        toggle(s.animations, Message::Animations),
                    ),
                ],
            ),
            card("Size of the screen", screen),
        ]
    }

    fn clock(&self) -> Vec<Element<Message>> {
        let s = &self.settings;
        let zone = |(index, zone): (usize, &'static Zone)| Element::Item {
            cells: vec![Cell { text: zone.name.into(), width: 0, right: false, quiet: false }],
            selected: self.zone == zone,
            message: Some(Message::Zone(index)),
        };
        let zones = ZONES.iter().enumerate().map(zone).collect();
        let zones = Element::Column { gap: 2, padding: 0, children: zones };
        let about = format!("{}. Needs the time from the internet", self.zone.name);
        let about = text(about, TextStyle::Quiet);
        vec![
            card(
                "Clock",
                vec![
                    setting(
                        "24-hour clock",
                        "20:42 instead of 8:42 pm",
                        toggle(s.long_clock, Message::LongClock),
                    ),
                    setting(
                        "Clock on the desktop",
                        "Large, in the corner at the top right",
                        toggle(s.clock_widget, Message::Widget),
                    ),
                    setting(
                        "Set the clock over the internet",
                        "Asks time.cloudflare.com twice a day",
                        toggle(self.network.sets_clock, Message::SetsClock),
                    ),
                ],
            ),
            card("Time zone", vec![about, zones]),
        ]
    }

    fn sound(&self) -> Vec<Element<Message>> {
        let Some(volume) = sound::volume() else {
            let about = "There is no sound card that Luxe OS knows";
            return vec![card("Sound", vec![text(about, TextStyle::Quiet)])];
        };
        let slider =
            Element::Slider { value: volume.level.into(), max: 100, message: Message::Volume };
        let level = format!("{}%", volume.level);
        vec![
            card(
                "Volume",
                vec![
                    row(vec![slider, text(level, TextStyle::Body)]),
                    setting(
                        "Sound",
                        "Off means silence for all programs",
                        toggle(!volume.is_muted, Message::Mute),
                    ),
                ],
            ),
            card(
                "Messages",
                vec![
                    setting(
                        "Play a sound for new messages",
                        "Two soft notes",
                        toggle(self.settings.sounds, Message::Sounds),
                    ),
                    setting("Listen to it", "", button("Play", Message::Listen)),
                ],
            ),
        ]
    }

    fn connection(&self) -> Vec<Element<Message>> {
        let facts = Element::Column { gap: 0, padding: 0, children: self.table() };
        let draft = &self.draft;
        let field = |name: &str, text: &str, hint: &str, message: fn(String) -> Message| {
            let field = Element::Field { text: text.into(), hint: hint.into(), message };
            Element::Column {
                gap: 6,
                padding: 0,
                children: vec![crate::text(name, TextStyle::Quiet), row(vec![field])],
            }
        };
        let choice = Element::Choice {
            options: vec!["Automatic".into(), "By hand".into()],
            chosen: usize::from(draft.by_hand),
            message: Message::ByHand,
        };
        let mut form = vec![setting("Address", "Usually, the router gives one", choice)];
        if draft.by_hand {
            let hint = "192.168.1.20/24";
            form.push(field("Address of this computer", &draft.address, hint, Message::Address));
            form.push(field("Router", &draft.router, "192.168.1.1", Message::Router));
        }
        let hint = "From the router";
        form.push(field("Name servers", &draft.servers, hint, Message::Servers));
        form.push(Element::Button {
            label: "Use these settings".into(),
            primary: true,
            message: Some(Message::UseNetwork),
        });
        vec![card("Connection", vec![facts]), card("Settings", form)]
    }

    /// Describes the network at this moment.
    fn look_at_network(&mut self) -> Vec<(String, String)> {
        if self.watcher.is_none() {
            self.watcher = Watcher::open().ok();
        }
        match self.watcher.as_ref().map(|watcher| watcher.next()) {
            Some(Ok(Some(status))) => self.status = Some(status),
            Some(Err(_)) => (self.watcher, self.status) = (None, None),
            _ => {}
        }
        let line = |name: &str, value: String| (name.into(), value);
        let Some(status) = &self.status else {
            return vec![line("State", "No network card that Luxe OS knows".into())];
        };
        let shown = |address: &[u8; 4]| Shown(*address).to_string();
        let state = match (status.has_cable, &status.address) {
            (false, _) => "The cable is not plugged in",
            (true, None) => "Waiting for an address",
            (true, Some(_)) => "Connected",
        };
        let mut facts = vec![line("State", state.into())];
        if let Some((address, prefix)) = &status.address {
            facts.push(line("Address", format!("{}/{prefix}", shown(address))));
        }
        facts.extend(status.router.as_ref().map(|router| line("Router", shown(router))));
        let servers: Vec<_> = status.servers.iter().map(shown).collect();
        if !servers.is_empty() {
            facts.push(line("Name servers", servers.join(", ")));
        }
        let card: Vec<_> = status.card.iter().map(|byte| format!("{byte:02x}")).collect();
        facts.push(line("Card", card.join(":")));
        facts
    }

    /// Saves what concerns the network service, and tells it.
    fn save_network(&mut self, path: &str, contents: &str) {
        self.problem = match settings::write_file(path, contents) {
            // Without a card there is nobody to tell.
            Ok(()) => {
                let _ = luxe_web::reload();
                String::new()
            }
            Err(e) => format!("Cannot save the settings: {e}"),
        };
    }

    fn updates_page(&self) -> Vec<Element<Message>> {
        let chosen = UPDATE_CHOICES.iter().position(|(choice, _)| *choice == self.updates);
        let about = match self.updates {
            Updates::Nothing => "Only looks when you open the Luxe Store",
            Updates::Tell => "Looks once a day and tells you",
            Updates::Security => "Installs what closes security holes, and tells about the rest",
            Updates::Everything => "Installs everything that asks for no new rights",
        };
        let choice = Element::Choice {
            options: UPDATE_CHOICES.iter().map(|(_, name)| (*name).into()).collect(),
            chosen: chosen.unwrap_or(0),
            message: Message::Updates,
        };
        vec![
            card(
                "On its own",
                vec![
                    text(about, TextStyle::Body),
                    row(vec![choice]),
                    text("Luxe OS never restarts on its own", TextStyle::Quiet),
                ],
            ),
            card(
                "Luxe Store",
                vec![setting(
                    "Look for updates now",
                    "Also goes back to the version before",
                    button("Open the store", Message::OpenStore),
                )],
            ),
        ]
    }

    fn person(&self) -> Vec<Element<Message>> {
        let field = Element::Field {
            text: self.settings.name.clone(),
            hint: "Shown in the Start menu".into(),
            message: Message::Name,
        };
        vec![card(
            "Your name",
            vec![row(vec![field]), text("Shown in the Start menu", TextStyle::Quiet)],
        )]
    }

    fn table(&self) -> Vec<Element<Message>> {
        let line = |(name, value): &(String, String)| Element::Item {
            cells: vec![
                Cell { text: name.clone(), width: 110, right: false, quiet: true },
                Cell { text: value.clone(), width: 0, right: false, quiet: false },
            ],
            selected: false,
            message: None,
        };
        self.facts.iter().map(line).collect()
    }

    fn storage(&self) -> Vec<Element<Message>> {
        let (used, total) = self.space;
        if total == 0 {
            return vec![card(
                "Storage",
                vec![text("There is no disk for files", TextStyle::Quiet)],
            )];
        }
        let percent = used * 100 / total;
        let words = format!("{} of {} in use, {percent}%", size(used), size(total));
        let bar = Element::Progress { value: (used * 1000 / total) as i32, max: 1000 };
        let folders = Element::Column { gap: 0, padding: 0, children: self.table() };
        vec![
            card("Files", vec![text(words, TextStyle::Body), row(vec![bar])]),
            card("What needs the space", vec![folders, button("Open the bin", Message::OpenBin)]),
        ]
    }

    fn about(&self) -> Vec<Element<Message>> {
        vec![card(
            "This computer",
            vec![Element::Column { gap: 0, padding: 0, children: self.table() }],
        )]
    }

    /// Finds out what the page shows.
    fn load(&mut self) {
        self.facts = match self.page {
            STORAGE => {
                let usage = lines(Report::Usage);
                let value = |name: &str| {
                    let line = usage.iter().find(|line| line.0 == name);
                    line.and_then(|(_, value)| value.parse::<u64>().ok()).unwrap_or(0)
                };
                let total = value("files total");
                self.space = (total.saturating_sub(value("files free")), total);
                let folders = [
                    ("Documents", settings::DOCUMENTS),
                    ("Pictures", settings::PICTURES),
                    ("Music", settings::MUSIC),
                    ("Bin", BIN),
                    ("Settings", "/settings"),
                ];
                folders.map(|(name, path)| (name.into(), size(bytes_in(path)))).into()
            }
            ABOUT => lines(Report::System),
            NETWORK => self.look_at_network(),
            _ => Vec::new(),
        };
    }
}

impl App for Page {
    type Message = Message;

    fn view(&self) -> Element<Message> {
        let page = |(index, name): (usize, &&str)| Element::Item {
            cells: vec![Cell { text: (**name).into(), width: 0, right: false, quiet: false }],
            selected: self.page == index,
            message: Some(Message::Page(index)),
        };
        let pages = PAGES.iter().enumerate().map(page).collect();
        let side = Element::Column { gap: 4, padding: 0, children: pages };
        let mut children = match self.page {
            0 => self.look(),
            1 => self.clock(),
            SOUND => self.sound(),
            NETWORK => self.connection(),
            UPDATES => self.updates_page(),
            PERSON => self.person(),
            STORAGE => self.storage(),
            _ => self.about(),
        };
        if !self.problem.is_empty() {
            children.push(text(self.problem.as_str(), TextStyle::Quiet));
        }
        let page = Element::Column { gap: 14, padding: 0, children };
        let all = Element::Row { gap: 20, children: vec![side, Element::Scroll(Box::new(page))] };
        Element::Column { gap: 0, padding: 20, children: vec![Element::Tall(Box::new(all))] }
    }

    fn update(&mut self, message: Message) {
        // The desktop may have moved its icons in the meantime, and Photos may
        // have changed the wallpaper. A name that was made empty stays that way
        // here, until something is typed.
        let name = core::mem::take(&mut self.settings.name);
        self.settings = Settings { name, ..Settings::load() };
        let s = &mut self.settings;
        match message {
            Message::Page(page) => {
                (self.page, self.is_new_page) = (page, true);
                self.problem.clear();
                return self.load();
            }
            Message::Tick => {
                if self.page == NETWORK {
                    self.facts = self.look_at_network();
                }
                return;
            }
            Message::Zone(index) => {
                self.zone = &ZONES[index.min(ZONES.len() - 1)];
                return self.save_network(zones::PATH, self.zone.name);
            }
            Message::SetsClock => {
                self.network.sets_clock = !self.network.sets_clock;
                return self.save_network(luxe_network::settings::PATH, &self.network.write());
            }
            Message::ByHand(index) => return self.draft.by_hand = index == 1,
            Message::Address(text) => return self.draft.address = text,
            Message::Router(text) => return self.draft.router = text,
            Message::Servers(text) => return self.draft.servers = text,
            Message::UseNetwork => {
                match self.draft.read(self.network.sets_clock) {
                    Ok(settings) => {
                        self.network = settings;
                        self.save_network(luxe_network::settings::PATH, &self.network.write());
                        if self.problem.is_empty() {
                            self.problem = "Luxe OS uses these settings now".into();
                        }
                    }
                    Err(problem) => self.problem = problem.into(),
                }
                return;
            }
            Message::Updates(index) => {
                self.updates = UPDATE_CHOICES[index.min(UPDATE_CHOICES.len() - 1)].0;
                self.problem = match self.updates.save() {
                    Ok(()) => String::new(),
                    Err(e) => format!("Cannot save the settings: {e}"),
                };
                return;
            }
            Message::OpenStore => return self.open = Some("store".into()),
            Message::ChoosePicture => return self.open = Some("photos".into()),
            Message::OpenBin => return self.open = Some(BIN.into()),
            Message::Wallpaper(index) => {
                if index == 1 && files::info(OWN_WALLPAPER).is_err() {
                    // There is none yet, so choose one first.
                    return self.open = Some("photos".into());
                }
                s.own_wallpaper = index == 1;
            }
            Message::Screen(index) => s.screen = self.sizes.get(index).copied().or(s.screen),
            Message::Volume(level) => {
                let level = level.clamp(0, 100) as u8;
                (s.volume, s.is_muted) = (level, false);
                let _ = sound::set_volume(Volume { level, is_muted: false });
                self.problem.clear();
                // The desktop notices the volume by itself.
                let _ = s.save();
                return;
            }
            Message::Mute => {
                s.is_muted = !s.is_muted;
                let _ = sound::set_volume(Volume { level: s.volume, is_muted: s.is_muted });
            }
            Message::Sounds => s.sounds = !s.sounds,
            Message::Listen => {
                if let Ok(sound) = Sound::open() {
                    let _ = sound.play(&luxe_sound::chime());
                }
                return;
            }
            Message::Quality(index) => s.quality = QUALITIES[index.min(2)].0,
            Message::Animations => s.animations = !s.animations,
            Message::LongClock => s.long_clock = !s.long_clock,
            Message::Widget => s.clock_widget = !s.clock_widget,
            Message::Name(name) => s.name = name.chars().take(40).collect(),
        }
        self.problem = match s.save() {
            Ok(()) => String::new(),
            Err(e) => format!("Cannot save the settings: {e}"),
        };
        self.changed = true;
    }

    fn timer(&self) -> Option<(u64, Message)> {
        (self.page == NETWORK).then_some((1_000_000, Message::Tick))
    }

    fn is_new_page(&mut self) -> bool {
        core::mem::take(&mut self.is_new_page)
    }

    fn take_path(&mut self) -> Option<String> {
        self.open.take()
    }

    fn changes_desktop(&mut self) -> bool {
        core::mem::take(&mut self.changed)
    }
}

fn main() {
    let network = luxe_network::settings::Settings::parse(&read_text(luxe_network::settings::PATH));
    let first = arguments().next().unwrap_or_default();
    let first = PAGES.iter().position(|name| name.eq_ignore_ascii_case(&first)).unwrap_or(0);
    let mut page = Page {
        page: first,
        is_new_page: false,
        settings: Settings::load(),
        changed: false,
        problem: String::new(),
        sizes: system::screen_sizes(),
        open: None,
        facts: Vec::new(),
        space: (0, 0),
        draft: Draft::new(&network),
        network,
        zone: Zone::parse(&read_text(zones::PATH)),
        watcher: None,
        status: None,
        updates: Updates::load(),
    };
    page.load();
    if let Err(e) = luxe_window::run(page, "settings", "Settings", (800, 520), (720, 400)) {
        luxe_programs::explain_window_error(e);
    }
}
