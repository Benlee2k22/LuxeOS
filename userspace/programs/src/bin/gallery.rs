//! Shows every control of Luxe UI.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;

use luxe_ui::{App, Element, TextStyle, button, column, row, text};

luxe_sdk::program!(main);

#[derive(Clone)]
enum Message {
    Count(i32),
    Moving(bool),
    Speed(i32),
    Name(String),
    Size(usize),
    Tick,
}

struct Gallery {
    count: i32,
    moving: bool,
    speed: i32,
    progress: i32,
    name: String,
    size: usize,
}

const TICK: u64 = 33_000;

impl App for Gallery {
    type Message = Message;

    fn view(&self) -> Element<Message> {
        let greeting = match self.name.trim() {
            "" => "Type a name to be greeted.".into(),
            name => format!("Hello, {name}."),
        };
        let sample = [TextStyle::Quiet, TextStyle::Heading, TextStyle::Title][self.size];
        let heading = |name: &str| text(name, TextStyle::Heading);
        let counter = Element::Card(Box::new(column([
            heading("Buttons"),
            row([
                button("Less", Message::Count(self.count - 1)),
                button("More", Message::Count(self.count + 1)),
                Element::Button {
                    label: "Reset".into(),
                    primary: true,
                    message: (self.count != 0).then_some(Message::Count(0)),
                },
                Element::Fill,
                text(format!("{}", self.count), TextStyle::Title),
            ]),
        ])));
        let motion = Element::Card(Box::new(column([
            heading("Movement"),
            row([
                Element::Toggle {
                    label: "Move the bar".into(),
                    on: self.moving,
                    message: Message::Moving(!self.moving),
                },
                Element::Space(8),
                Element::Slider { value: self.speed, max: 100, message: Message::Speed },
            ]),
            Element::Progress { value: self.progress, max: 10_000 },
        ])));
        let words = Element::Card(Box::new(column([
            heading("Text"),
            Element::Field {
                text: self.name.clone(),
                hint: "Your name".into(),
                message: Message::Name,
            },
            row([
                Element::Wide(Box::new(text(greeting, sample))),
                Element::Choice {
                    options: vec!["Small".into(), "Medium".into(), "Large".into()],
                    chosen: self.size,
                    message: Message::Size,
                },
            ]),
        ])));
        Element::Column {
            gap: 14,
            padding: 20,
            children: vec![
                counter,
                motion,
                words,
                Element::Fill,
                text("Tab and the arrow keys work as well.", TextStyle::Quiet),
            ],
        }
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Count(count) => self.count = count,
            Message::Moving(moving) => self.moving = moving,
            Message::Speed(speed) => self.speed = speed,
            Message::Name(name) => self.name = name,
            Message::Size(size) => self.size = size,
            Message::Tick => self.progress = (self.progress + 4 * self.speed) % 10_000,
        }
    }

    fn timer(&self) -> Option<(u64, Message)> {
        self.moving.then_some((TICK, Message::Tick))
    }
}

fn main() {
    let app = Gallery {
        count: 0,
        moving: false,
        speed: 40,
        progress: 3500,
        name: String::new(),
        size: 0,
    };
    if let Err(e) = luxe_window::run(app, "gallery", "Controls", (520, 450), (460, 420)) {
        luxe_programs::explain_window_error(e);
    }
}
