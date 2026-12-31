//! Settings of the desktop and facts about the computer.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_programs::settings::{self, BIN, OWN_WALLPAPER, QUALITIES, Settings};
use luxe_programs::{size, walk};
use luxe_sdk::files;
use luxe_sdk::system::{Report, report};
use luxe_ui::{App, Cell, Element, TextStyle, button, row, text};

luxe_sdk::program!(main);

#[derive(Clone)]
enum Message {
    Page(usize),
    Quality(usize),
    Animations,
    Wallpaper(usize),
    ChoosePicture,
    LongClock,
    Widget,
    Name(String),
    OpenBin,
}

const PAGES: [&str; 5] = ["Look", "Clock", "Person", "Storage", "About"];

struct Page {
    page: usize,
    is_new_page: bool,
    settings: Settings,
    /// The settings on the disk are older.
    changed: bool,
    problem: String,
    open: Option<String>,
    /// Names and values, from when the page was opened.
    facts: Vec<(String, String)>,
    /// Bytes in use and in total.
    space: (u64, u64),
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
        ]
    }

    fn clock(&self) -> Vec<Element<Message>> {
        let s = &self.settings;
        vec![card(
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
            ],
        )]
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
            3 => {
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
                    ("Bin", BIN),
                    ("Settings", "/settings"),
                ];
                folders.map(|(name, path)| (name.into(), size(bytes_in(path)))).into()
            }
            4 => lines(Report::System),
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
            2 => self.person(),
            3 => self.storage(),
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
            Message::ChoosePicture => return self.open = Some("photos".into()),
            Message::OpenBin => return self.open = Some(BIN.into()),
            Message::Wallpaper(index) => {
                if index == 1 && files::info(OWN_WALLPAPER).is_err() {
                    // There is none yet, so choose one first.
                    return self.open = Some("photos".into());
                }
                s.own_wallpaper = index == 1;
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
    let page = Page {
        page: 0,
        is_new_page: false,
        settings: Settings::load(),
        changed: false,
        problem: String::new(),
        open: None,
        facts: Vec::new(),
        space: (0, 0),
    };
    if let Err(e) = luxe_window::run(page, "settings", "Settings", (800, 520), (720, 400)) {
        luxe_programs::explain_window_error(e);
    }
}
