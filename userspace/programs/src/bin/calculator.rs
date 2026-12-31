//! Calculator: works out a whole line, so that what was typed stays visible.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use luxe_calculator::{Problem, calculate};
use luxe_sdk::abi::{Key, Modifiers};
use luxe_ui::{App, Element, KeyKind, row};

luxe_sdk::program!(main);

/// Longer lines would not be readable.
const LONGEST: usize = 200;

#[derive(Clone)]
enum Message {
    /// Text that joins the line.
    Add(&'static str),
    Paste(String),
    Negate,
    Back,
    Clear,
    Equals,
    Copy,
}

#[derive(Default)]
struct Calculator {
    line: String,
    /// The line that led to the current result.
    before: String,
    /// The line is a result: a number starts a new line, a sign goes on.
    is_result: bool,
    problem: Option<Problem>,
    copy: Option<String>,
}

const KEYS: [[&str; 4]; 6] = [
    ["C", "(", ")", "Del"],
    ["√", "x²", "%", "÷"],
    ["7", "8", "9", "×"],
    ["4", "5", "6", "−"],
    ["1", "2", "3", "+"],
    ["±", "0", ".", "="],
];

/// What a key on the screen does, and how it looks.
fn meaning(label: &'static str) -> (Message, KeyKind) {
    match label {
        "C" => (Message::Clear, KeyKind::Quiet),
        "Del" => (Message::Back, KeyKind::Quiet),
        "±" => (Message::Negate, KeyKind::Normal),
        "=" => (Message::Equals, KeyKind::Main),
        "x²" => (Message::Add("²"), KeyKind::Quiet),
        "÷" => (Message::Add(" ÷ "), KeyKind::Quiet),
        "×" => (Message::Add(" × "), KeyKind::Quiet),
        "−" => (Message::Add(" − "), KeyKind::Quiet),
        "+" => (Message::Add(" + "), KeyKind::Quiet),
        "(" | ")" | "√" | "%" => (Message::Add(label), KeyKind::Quiet),
        _ => (Message::Add(label), KeyKind::Normal),
    }
}

impl Calculator {
    fn add(&mut self, new: &str) {
        self.problem = None;
        if core::mem::take(&mut self.is_result) {
            let goes_on = new.starts_with([' ', '²', '%']);
            self.before.clear();
            if !goes_on {
                self.line.clear();
            }
        }
        if self.line.len() + new.len() > LONGEST {
            return;
        }
        let is_sign = new.len() > 2 && new.starts_with(' ');
        if !is_sign {
            self.line.push_str(new);
            return;
        }
        let is_minus = new == " − ";
        let line = self.line.trim_end();
        if is_minus && (line.is_empty() || line.ends_with(['(', '√', '×', '÷'])) {
            // A minus that belongs to the next number.
            self.line.push('−');
        } else if line.ends_with(['+', '−', '×', '÷']) {
            // Another sign instead of the last one.
            self.back();
            if !self.line.is_empty() {
                self.line.push_str(new);
            }
        } else if !line.is_empty() && !line.ends_with(['(', '√']) {
            self.line.push_str(new);
        }
    }

    fn back(&mut self) {
        self.problem = None;
        self.is_result = false;
        self.before.clear();
        // A sign goes together with its spaces.
        let is_sign = self.line.ends_with(' ');
        self.line.pop();
        if is_sign {
            self.line.pop();
            self.line.pop();
        }
    }

    fn negate(&mut self) {
        if self.line.is_empty() {
            return;
        }
        (self.is_result, self.problem) = (false, None);
        self.before.clear();
        let inside = self.line.strip_prefix("−(").and_then(|line| line.strip_suffix(')'));
        // Only if the first bracket is closed by the last one.
        let belongs = |text: &str| {
            let mut depth = 0;
            text.chars().all(|c| {
                depth += i32::from(c == '(') - i32::from(c == ')');
                depth >= 0
            })
        };
        let is_number =
            |text: &str| text.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',');
        self.line = match (inside, self.line.strip_prefix('−')) {
            (Some(inside), _) if belongs(inside) => inside.into(),
            (_, Some(number)) if is_number(number) => number.into(),
            _ if is_number(&self.line) => String::from("−") + &self.line,
            _ => String::from("−(") + &self.line + ")",
        };
    }

    fn equals(&mut self) {
        if self.is_result || self.line.trim().is_empty() {
            return;
        }
        match calculate(&self.line) {
            Ok(result) => {
                let shown = result.to_string().replace('-', "−");
                self.before = core::mem::replace(&mut self.line, shown) + " =";
                self.is_result = true;
            }
            Err(problem) => self.problem = Some(problem),
        }
    }

    /// The small line: how the result came about, or what it would be so far.
    fn small(&self) -> String {
        if let Some(problem) = self.problem {
            return problem.to_string();
        }
        if self.is_result {
            return self.before.clone();
        }
        let is_sum = self.line.contains(['+', '×', '÷', '√', '²', '%', '('])
            || self.line.chars().skip(1).any(|c| c == '−');
        match calculate(&self.line) {
            Ok(result) if is_sum => String::from("= ") + &result.to_string().replace('-', "−"),
            _ => String::new(),
        }
    }
}

impl App for Calculator {
    type Message = Message;

    fn view(&self) -> Element<Message> {
        let text = if self.line.is_empty() { "0" } else { &self.line };
        let mut all = vec![
            Element::Number { text: self.small(), size: 15, quiet: true },
            Element::Number { text: text.into(), size: 44, quiet: false },
            Element::Space(4),
        ];
        for keys in KEYS {
            let keys = keys.map(|label| {
                let (message, kind) = meaning(label);
                Element::Key { label: label.into(), kind, message }
            });
            let Element::Row { children, .. } = row(Vec::from(keys)) else { continue };
            all.push(Element::Tall(Box::new(Element::Row { gap: 8, children })));
        }
        Element::Column { gap: 8, padding: 16, children: all }
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Add(text) => self.add(text),
            Message::Paste(text) => self.add(&text),
            Message::Negate => self.negate(),
            Message::Back => self.back(),
            Message::Clear => *self = Self::default(),
            Message::Equals => self.equals(),
            Message::Copy => {
                self.copy = match calculate(&self.line) {
                    Ok(result) => Some(result.to_string().replace(',', "")),
                    Err(_) => None,
                }
            }
        }
    }

    fn key(&self, key: Key, _modifiers: Modifiers) -> Option<Message> {
        Some(match key {
            Key::Enter | Key::Character('=') => Message::Equals,
            Key::Backspace => Message::Back,
            Key::Escape | Key::Delete => Message::Clear,
            Key::Control('c') => Message::Copy,
            Key::Character(c) => Message::Add(match c {
                '*' | 'x' | '×' => " × ",
                '/' | ':' | '÷' => " ÷ ",
                '-' | '−' => " − ",
                '+' => " + ",
                '(' => "(",
                ')' => ")",
                '%' => "%",
                '.' | ',' => ".",
                '²' | '^' => "²",
                '0'..='9' => {
                    let digit = c as usize - '0' as usize;
                    &"0123456789"[digit..=digit]
                }
                _ => return None,
            }),
            _ => return None,
        })
    }

    fn paste(&self, text: &str) -> Option<Message> {
        let line = text.lines().next()?.trim();
        // Only what can be calculated at all.
        let known = |c: char| c.is_ascii_digit() || " .,+-−*×/÷()%²√".contains(c);
        let is_known = !line.is_empty() && line.len() < LONGEST && line.chars().all(known);
        is_known.then(|| Message::Paste(line.into()))
    }

    fn take_copy(&mut self) -> Option<String> {
        self.copy.take()
    }
}

fn main() {
    let app = Calculator::default();
    if let Err(e) = luxe_window::run(app, "calculator", "Calculator", (340, 470), (280, 390)) {
        luxe_programs::explain_window_error(e);
    }
}
