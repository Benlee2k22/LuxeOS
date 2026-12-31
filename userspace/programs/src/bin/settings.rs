//! Settings of the desktop.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_programs::settings::{QUALITIES, Settings};
use luxe_ui::{App, Element, TextStyle, row, text};

luxe_sdk::program!(main);

#[derive(Clone)]
enum Message {
    Quality(usize),
    Animations,
    LongClock,
    Widget,
    Name(String),
}

struct Page {
    settings: Settings,
    /// The settings on the disk are older.
    changed: bool,
    problem: String,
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

impl App for Page {
    type Message = Message;

    fn view(&self) -> Element<Message> {
        let s = &self.settings;
        let chosen = QUALITIES.iter().position(|(quality, _)| *quality == s.quality).unwrap_or(0);
        let look = card(
            "Look",
            vec![
                setting(
                    "Visual quality",
                    match chosen {
                        0 => "Solid surfaces and no movement",
                        1 => "Only wallpaper behind glass",
                        _ => "Everything behind glass",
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
        );
        let clock = card(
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
        );
        let person = card(
            "Your name",
            vec![row(vec![Element::Field {
                text: s.name.clone(),
                hint: "Shown in the Start menu".into(),
                message: Message::Name,
            }])],
        );
        let mut all = vec![look, clock, person, Element::Fill];
        if !self.problem.is_empty() {
            all.push(text(self.problem.as_str(), TextStyle::Quiet));
        }
        Element::Column { gap: 14, padding: 22, children: all }
    }

    fn update(&mut self, message: Message) {
        let s = &mut self.settings;
        match message {
            Message::Quality(index) => s.quality = QUALITIES[index.min(2)].0,
            Message::Animations => s.animations = !s.animations,
            Message::LongClock => s.long_clock = !s.long_clock,
            Message::Widget => s.clock_widget = !s.clock_widget,
            Message::Name(name) => s.name = name.chars().take(40).collect(),
        }
        // The desktop may have moved its icons in the meantime.
        s.shortcuts = Settings::load().shortcuts;
        self.problem = match s.save() {
            Ok(()) => String::new(),
            Err(e) => alloc::format!("Cannot save the settings: {e}"),
        };
        self.changed = true;
    }

    fn changes_desktop(&mut self) -> bool {
        core::mem::take(&mut self.changed)
    }
}

fn main() {
    let page = Page { settings: Settings::load(), changed: false, problem: String::new() };
    if let Err(e) = luxe_window::run(page, "settings", "Settings", (640, 520), (600, 500)) {
        luxe_programs::explain_window_error(e);
    }
}
