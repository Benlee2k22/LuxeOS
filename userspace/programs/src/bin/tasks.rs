//! Task Manager: running programs, and how busy the computer is.
//!
//! Everything here comes from the kernel. What it does not know, such as
//! temperatures, is not shown.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_programs::settings::{self, App as Installed};
use luxe_programs::size;
use luxe_sdk::abi::PROCESSOR;
use luxe_sdk::power::Power;
use luxe_sdk::programs;
use luxe_sdk::system::{Report, report};
use luxe_ui::{App, Cell, Element, TextStyle, button, row, text};

luxe_sdk::program!(main);

/// Seconds that the graphs show.
const HISTORY: usize = 60;
const SECOND: u64 = 1_000_000;

#[derive(Clone)]
enum Message {
    Tick,
    Page(usize),
    Order(usize),
    Select(u64),
    /// Asks before it ends something.
    End,
    ReallyEnd,
    Keep,
}

struct Program {
    id: u64,
    name: String,
    threads: u64,
    memory: u64,
    time: u64,
    /// Share of all processors since the last look, in tenths of a percent.
    share: u64,
    /// The computer cannot be used without it.
    is_needed: bool,
}

/// Numbers of the whole computer at one moment.
#[derive(Clone, Copy, Default)]
struct Usage {
    processors: u64,
    time: u64,
    idle: u64,
    memory_used: u64,
    memory_total: u64,
    read: u64,
    written: u64,
    received: u64,
    sent: u64,
    files_free: u64,
    files_total: u64,
}

struct Tasks {
    installed: Vec<Installed>,
    page: usize,
    is_new_page: bool,
    order: usize,
    selected: Option<u64>,
    is_asking: bool,
    problem: String,
    programs: Vec<Program>,
    last: Usage,
    /// Bytes read, written, received and sent in the last second.
    rates: [u64; 4],
    processor: Vec<i32>,
    memory: Vec<i32>,
    system: Vec<(String, String)>,
    /// Degrees Celsius.
    temperature: Option<i32>,
}

const PAGES: [&str; 3] = ["Programs", "Performance", "This PC"];
const ORDERS: [&str; 3] = ["Name", "Processor", "Memory"];

fn usage() -> Usage {
    let text = report(Report::Usage).unwrap_or_default();
    let value = |name: &str| {
        let line = text.lines().filter_map(|line| line.split_once('\t')).find(|l| l.0 == name);
        line.and_then(|(_, value)| value.parse().ok()).unwrap_or(0)
    };
    Usage {
        processors: value("processors").max(1),
        time: value("time"),
        idle: value("idle"),
        memory_used: value("memory used"),
        memory_total: value("memory total").max(1),
        read: value("disk read"),
        written: value("disk written"),
        received: value("network received"),
        sent: value("network sent"),
        files_free: value("files free"),
        files_total: value("files total"),
    }
}

/// Tenths of a percent as text.
fn percent(share: u64) -> String {
    format!("{}.{}%", share / 10, share % 10)
}

impl Tasks {
    fn measure(&mut self) {
        let (now, last) = (usage(), self.last);
        let passed = now.time.saturating_sub(last.time).max(1);
        let is_first = last.time == 0;
        self.last = now;

        let list = report(Report::Programs).unwrap_or_default();
        let old = core::mem::take(&mut self.programs);
        for line in list.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            let [id, threads, memory, time, _, name, _] = parts[..] else { continue };
            let number = |text: &str| text.parse::<u64>().unwrap_or(0);
            let (id, time) = (number(id), number(time));
            let before = old.iter().find(|program| program.id == id).map(|program| program.time);
            // A new program has done all of its work since the last look.
            let spent = time.saturating_sub(before.unwrap_or(if is_first { time } else { 0 }));
            self.programs.push(Program {
                id,
                name: name.into(),
                threads: number(threads),
                memory: number(memory),
                time,
                share: (spent * 1000 / (passed * now.processors)).min(1000),
                is_needed: name == "desktop",
            });
        }
        // The first shell starts the desktop and everything else.
        let shells = self.programs.iter_mut().filter(|program| program.name == "shell");
        if let Some(first) = shells.min_by_key(|program| program.id) {
            first.is_needed = true;
        }
        match self.order {
            0 => self.programs.sort_by_cached_key(|p| (friendly(&self.installed, &p.name), p.id)),
            1 => self.programs.sort_by_key(|p| (u64::MAX - p.share, p.id)),
            _ => self.programs.sort_by_key(|p| (u64::MAX - p.memory, p.id)),
        }
        if self.selected().is_none() {
            (self.selected, self.is_asking) = (None, false);
        }

        if !is_first {
            let idle = now.idle.saturating_sub(last.idle) * 1000 / (passed * now.processors);
            remember(&mut self.processor, 1000 - idle.min(1000) as i32);
            let rate = |new: u64, old: u64| new.saturating_sub(old) * SECOND / passed;
            self.rates = [
                rate(now.read, last.read),
                rate(now.written, last.written),
                rate(now.received, last.received),
                rate(now.sent, last.sent),
            ];
        }
        remember(&mut self.memory, (now.memory_used * 1000 / now.memory_total) as i32);
        let power = Power::read();
        self.temperature = power.temperature();
        if self.page == 2 {
            let text = report(Report::System).unwrap_or_default();
            let lines = text.lines().filter_map(|line| line.split_once('\t'));
            self.system = lines.map(|(name, value)| (name.into(), value.into())).collect();
            for (name, value) in &power.temperatures {
                let name = if name == PROCESSOR { name.clone() } else { format!("Sensor {name}") };
                self.system.push((format!("Temperature, {name}"), format!("{} °C", value / 10)));
            }
        }
    }

    fn selected(&self) -> Option<&Program> {
        self.programs.iter().find(|program| Some(program.id) == self.selected)
    }

    fn program_page(&self) -> Vec<Element<Message>> {
        let cell =
            |text: String, width: i32, quiet: bool| Cell { text, width, right: width > 0, quiet };
        let mut rows = Vec::new();
        for program in &self.programs {
            let name = friendly(&self.installed, &program.name);
            let cells = vec![
                cell(name, 0, false),
                cell(percent(program.share), 80, program.share == 0),
                cell(size(program.memory), 90, false),
                cell(format!("{}", program.threads), 64, true),
            ];
            let selected = self.selected == Some(program.id);
            rows.push(Element::Item {
                cells,
                selected,
                message: Some(Message::Select(program.id)),
            });
        }
        let order = Element::Choice {
            options: ORDERS.iter().map(|name| (*name).into()).collect(),
            chosen: self.order,
            message: Message::Order,
        };
        let count = self.programs.len();
        let list = Element::Column { gap: 2, padding: 0, children: rows };
        let titles = Element::Item {
            cells: vec![
                cell("Name".into(), 0, true),
                cell("Processor".into(), 80, true),
                cell("Memory".into(), 90, true),
                cell("Threads".into(), 64, true),
            ],
            selected: false,
            message: None,
        };
        let mut all = vec![
            row(vec![
                Element::Wide(Box::new(text(
                    format!("{count} {}", if count == 1 { "program" } else { "programs" }),
                    TextStyle::Quiet,
                ))),
                text("Sort by", TextStyle::Quiet),
                order,
            ]),
            titles,
            Element::Scroll(Box::new(list)),
            Element::Line,
        ];
        all.push(self.end_row());
        all
    }

    fn end_row(&self) -> Element<Message> {
        let words = |line: String| Element::Wide(Box::new(text(line, TextStyle::Quiet)));
        let locked =
            |label: &str| Element::Button { label: label.into(), primary: false, message: None };
        match self.selected() {
            _ if !self.problem.is_empty() => {
                row(vec![words(self.problem.clone()), locked("End program")])
            }
            None => row(vec![words("Choose a program to end it".into()), locked("End program")]),
            Some(program) if program.is_needed => {
                row(vec![words("The desktop needs this program".into()), locked("End program")])
            }
            Some(program) if self.is_asking => {
                let name = friendly(&self.installed, &program.name);
                row(vec![
                    words(format!("End {name}? What is not saved is lost.")),
                    button("Keep", Message::Keep),
                    Element::Button {
                        label: "End".into(),
                        primary: true,
                        message: Some(Message::ReallyEnd),
                    },
                ])
            }
            Some(program) => {
                let time = program.time / 1000;
                row(vec![
                    words(format!(
                        "{} has used the processor for {}.{:03} s",
                        friendly(&self.installed, &program.name),
                        time / 1000,
                        time % 1000
                    )),
                    button("End program", Message::End),
                ])
            }
        }
    }

    fn performance_page(&self) -> Vec<Element<Message>> {
        let last = &self.last;
        let graph = |name: &str, value: String, about: String, values: &[i32]| {
            let words = row(vec![
                text(name, TextStyle::Heading),
                Element::Wide(Box::new(text(about, TextStyle::Quiet))),
                text(value, TextStyle::Heading),
            ]);
            // An unfinished history starts at the right.
            let mut all = vec![-1; HISTORY.saturating_sub(values.len())];
            all.extend(values);
            let children = vec![words, Element::Tall(Box::new(Element::Graph { values: all }))];
            Element::Tall(Box::new(Element::Card(Box::new(Element::Column {
                gap: 10,
                padding: 0,
                children,
            }))))
        };
        let processors = match last.processors {
            1 => "1 processor".into(),
            count => format!("{count} processors"),
        };
        let processors = match self.temperature {
            Some(degrees) => format!("{processors}, {degrees} °C"),
            None => processors,
        };
        let busy = self.processor.last().map_or("–".into(), |value| percent(*value as u64));
        let used = percent(last.memory_used * 1000 / last.memory_total);
        let memory = format!("{} of {}", size(last.memory_used), size(last.memory_total));
        let fact = |name: &str, value: String| {
            Element::Wide(Box::new(Element::Column {
                gap: 2,
                padding: 0,
                children: vec![text(name, TextStyle::Quiet), text(value, TextStyle::Body)],
            }))
        };
        let seconds = last.time / SECOND;
        let running = format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
        let facts = row(vec![
            fact("Disk reads", format!("{}/s", size(self.rates[0]))),
            fact("Disk writes", format!("{}/s", size(self.rates[1]))),
            fact(
                "Free for files",
                match last.files_total {
                    0 => "No disk".into(),
                    _ => size(last.files_free),
                },
            ),
        ]);
        let more = row(vec![
            fact("Network receives", format!("{}/s", size(self.rates[2]))),
            fact("Network sends", format!("{}/s", size(self.rates[3]))),
            fact("Running for", running),
        ]);
        let facts = Element::Column { gap: 12, padding: 0, children: vec![facts, more] };
        vec![
            graph("Processor", busy, processors, &self.processor),
            graph("Memory", used, memory, &self.memory),
            Element::Card(Box::new(facts)),
        ]
    }

    fn system_page(&self) -> Vec<Element<Message>> {
        let line = |(name, value): &(String, String)| {
            let name = Element::Column {
                gap: 0,
                padding: 0,
                children: vec![text(name.as_str(), TextStyle::Quiet)],
            };
            row(vec![
                Element::Wide(Box::new(name)),
                Element::Wide(Box::new(text(value.as_str(), TextStyle::Body))),
            ])
        };
        let children = self.system.iter().map(line).collect();
        let list = Element::Column { gap: 14, padding: 0, children };
        vec![Element::Scroll(Box::new(Element::Card(Box::new(list))))]
    }
}

fn remember(values: &mut Vec<i32>, new: i32) {
    if values.len() >= HISTORY {
        values.remove(0);
    }
    values.push(new);
}

/// The name that people know, for programs with a window.
fn friendly(installed: &[Installed], program: &str) -> String {
    match installed.iter().find(|app| app.program == program) {
        Some(app) => app.name.clone(),
        None if program == "networking" => "Network".into(),
        None => {
            let mut letters = program.chars();
            let first = letters.next().map(|c| c.to_ascii_uppercase());
            first.into_iter().chain(letters).collect()
        }
    }
}

impl App for Tasks {
    type Message = Message;

    fn view(&self) -> Element<Message> {
        let pages = Element::Choice {
            options: PAGES.iter().map(|name| (*name).into()).collect(),
            chosen: self.page,
            message: Message::Page,
        };
        let mut all = vec![pages];
        all.extend(match self.page {
            0 => self.program_page(),
            1 => self.performance_page(),
            _ => self.system_page(),
        });
        Element::Column { gap: 12, padding: 18, children: all }
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Tick => self.measure(),
            Message::Page(page) => {
                (self.page, self.is_new_page) = (page, true);
                if page == 2 {
                    self.measure();
                }
            }
            Message::Order(order) => {
                self.order = order;
                self.is_new_page = true;
                self.measure();
            }
            Message::Select(id) => {
                (self.selected, self.is_asking) = (Some(id), false);
                self.problem.clear();
            }
            Message::End => self.is_asking = true,
            Message::Keep => self.is_asking = false,
            Message::ReallyEnd => {
                self.is_asking = false;
                let Some(id) = self.selected.take() else { return };
                if let Err(e) = programs::stop(id) {
                    self.problem = format!("Cannot end this program: {e}");
                }
                self.measure();
            }
        }
    }

    fn is_new_page(&mut self) -> bool {
        core::mem::take(&mut self.is_new_page)
    }

    fn timer(&self) -> Option<(u64, Message)> {
        Some((SECOND, Message::Tick))
    }
}

fn main() {
    let mut app = Tasks {
        installed: settings::installed_apps(),
        page: 0,
        is_new_page: false,
        order: 0,
        selected: None,
        is_asking: false,
        problem: String::new(),
        programs: Vec::new(),
        last: Usage::default(),
        rates: [0; 4],
        processor: Vec::new(),
        memory: Vec::new(),
        system: Vec::new(),
        temperature: None,
    };
    app.measure();
    if let Err(e) = luxe_window::run(app, "tasks", "Task Manager", (640, 540), (560, 420)) {
        luxe_programs::explain_window_error(e);
    }
}
