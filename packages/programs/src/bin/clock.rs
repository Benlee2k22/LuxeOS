//! A stopwatch and a timer.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_sdk::abi::{Key, Modifiers};
use luxe_sdk::time;
use luxe_ui::{App, Cell, Element, TextStyle, button, row, text};

luxe_sdk::program!(main);

const SECOND: u64 = 1_000_000;
const MOST: u64 = 10 * 3600 * SECOND;
const STEPS: [(&str, u64); 4] = [("+10 s", 10), ("+1 min", 60), ("+5 min", 300), ("+1 h", 3600)];

#[derive(Clone)]
enum Message {
    Page(usize),
    Tick,
    StartOrStop,
    Lap,
    Reset,
    Add(u64),
}

/// Time that runs or stands still.
#[derive(Default)]
struct Span {
    /// What had passed before the last start.
    before: u64,
    since: Option<u64>,
}

impl Span {
    fn passed(&self) -> u64 {
        self.before + self.since.map_or(0, |since| time().saturating_sub(since))
    }

    fn start_or_stop(&mut self) {
        *self = match self.since {
            Some(_) => Self { before: self.passed(), since: None },
            None => Self { since: Some(time()), ..*self },
        };
    }
}

#[derive(Default)]
struct Clock {
    page: usize,
    is_new_page: bool,
    watch: Span,
    /// The time on the stopwatch at the end of each lap.
    laps: Vec<u64>,
    /// How long the timer runs, and how much of that is over.
    length: u64,
    timer: Span,
}

/// Hours only if there are some.
fn show(micros: u64, with_parts: bool) -> String {
    let seconds = micros / SECOND;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    let mut text = match hours {
        0 => format!("{minutes:02}:{:02}", seconds % 60),
        _ => format!("{hours}:{minutes:02}:{:02}", seconds % 60),
    };
    if with_parts {
        text += &format!(".{:02}", micros % SECOND / 10_000);
    }
    text
}

impl Clock {
    fn left(&self) -> u64 {
        self.length.saturating_sub(self.timer.passed())
    }

    fn is_over(&self) -> bool {
        self.length > 0 && self.left() == 0
    }

    fn span(&mut self) -> &mut Span {
        if self.page == 0 { &mut self.watch } else { &mut self.timer }
    }

    fn controls(&self) -> Element<Message> {
        let (span, can_start) = match self.page {
            0 => (&self.watch, true),
            _ => (&self.timer, self.left() > 0),
        };
        let is_running = span.since.is_some() && can_start;
        let start = Element::Button {
            label: if is_running { "Stop" } else { "Start" }.into(),
            primary: true,
            message: can_start.then_some(Message::StartOrStop),
        };
        let mut all = vec![Element::Fill, start];
        if self.page == 0 {
            all.push(Element::Button {
                label: "Lap".into(),
                primary: false,
                message: is_running.then_some(Message::Lap),
            });
        }
        all.extend([button("Reset", Message::Reset), Element::Fill]);
        row(all)
    }

    fn lap_list(&self) -> Element<Message> {
        let line = |(index, &end): (usize, &u64)| {
            let start = if index == 0 { 0 } else { self.laps[index - 1] };
            let cell = |text: String, width, quiet| Cell { text, width, right: true, quiet };
            Element::Item {
                cells: vec![
                    Cell {
                        text: format!("Lap {}", index + 1),
                        width: 0,
                        right: false,
                        quiet: true,
                    },
                    cell(show(end - start, true), 110, false),
                    cell(show(end, true), 110, true),
                ],
                selected: false,
                message: None,
            }
        };
        let lines = self.laps.iter().enumerate().rev().map(line).collect();
        Element::Scroll(Box::new(Element::Column { gap: 0, padding: 0, children: lines }))
    }
}

impl App for Clock {
    type Message = Message;

    fn view(&self) -> Element<Message> {
        let pages = Element::Choice {
            options: vec!["Stopwatch".into(), "Timer".into()],
            chosen: self.page,
            message: Message::Page,
        };
        let shown = match self.page {
            0 => show(self.watch.passed(), true),
            // The last second counts until it is over.
            _ => show(self.left().next_multiple_of(SECOND), false),
        };
        let mut children = vec![
            row(vec![Element::Fill, pages, Element::Fill]),
            Element::Number { text: shown, size: 58, quiet: self.page == 1 && self.length == 0 },
        ];
        if self.page == 0 {
            children.extend([self.controls(), Element::Line, self.lap_list()]);
        } else {
            let steps = STEPS.map(|(name, seconds)| button(name, Message::Add(seconds * SECOND)));
            let mut line = vec![Element::Fill];
            line.extend(steps);
            line.push(Element::Fill);
            children.extend([row(line), self.controls()]);
            if let Some(part) = (self.left() * 1000).checked_div(self.length) {
                children.push(row(vec![Element::Progress { value: part as i32, max: 1000 }]));
            }
            if self.is_over() {
                let words = text("The time is up", TextStyle::Heading);
                children.push(row(vec![Element::Fill, words, Element::Fill]));
            }
            children.push(Element::Fill);
        }
        Element::Column { gap: 16, padding: 20, children }
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Page(page) => (self.page, self.is_new_page) = (page, true),
            Message::Tick => {
                if self.is_over() && self.timer.since.is_some() {
                    self.timer = Span { before: self.length, since: None };
                }
            }
            Message::StartOrStop => {
                if self.page == 0 || self.left() > 0 {
                    self.span().start_or_stop();
                }
            }
            Message::Lap => {
                if self.page == 0 && self.watch.since.is_some() && self.laps.len() < 999 {
                    self.laps.push(self.watch.passed());
                }
            }
            Message::Reset if self.page == 0 => {
                self.watch = Span::default();
                self.laps.clear();
            }
            Message::Reset => (self.length, self.timer) = (0, Span::default()),
            Message::Add(more) => {
                if self.is_over() {
                    (self.length, self.timer) = (0, Span::default());
                }
                self.length = (self.length + more).min(MOST);
            }
        }
    }

    fn key(&self, key: Key, _modifiers: Modifiers) -> Option<Message> {
        Some(match key {
            Key::Character(' ') => Message::StartOrStop,
            Key::Character('l') => Message::Lap,
            Key::Character('r') => Message::Reset,
            Key::Tab => Message::Page(1 - self.page),
            _ => return None,
        })
    }

    fn is_new_page(&mut self) -> bool {
        core::mem::take(&mut self.is_new_page)
    }

    fn timer(&self) -> Option<(u64, Message)> {
        match (self.page, self.watch.since, self.timer.since) {
            (0, Some(_), _) => Some((33_000, Message::Tick)),
            // Often enough to change with the second.
            (_, _, Some(_)) => Some((100_000, Message::Tick)),
            _ => None,
        }
    }
}

fn main() {
    let clock = Clock::default();
    if let Err(e) = luxe_window::run(clock, "clock", "Clock", (440, 460), (380, 360)) {
        luxe_programs::explain_window_error(e);
    }
}
