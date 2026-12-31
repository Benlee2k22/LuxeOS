//! Letters: guess the word.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_package_logic::Chance;
use luxe_package_logic::word::{Game, TRIES, good_words};
use luxe_programs::packages;
use luxe_programs::settings::write_file;
use luxe_sdk::abi::{Key, Modifiers};
use luxe_sdk::{fail, files, system, time};
use luxe_ui::{App, Element, KeyKind, TextStyle, row, text};

luxe_sdk::program!(main);

const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const SCORE: &str = "/settings/programs/letters/score.txt";

#[derive(Clone)]
enum Message {
    Try(char),
    Next,
}

struct Letters {
    words: String,
    chance: Chance,
    game: Game,
    won: u32,
    played: u32,
}

impl Letters {
    fn next(&mut self) {
        let words = good_words(&self.words);
        let word = words.get(self.chance.below(words.len())).copied().unwrap_or("nothing");
        self.game = Game::new(word);
    }
}

impl App for Letters {
    type Message = Message;

    fn view(&self) -> Element<Message> {
        let game = &self.game;
        let left = game.tries_left();
        let words = match (game.is_won(), left) {
            (true, _) => "You found it. Enter starts the next word".into(),
            (_, 0) => "That was the word. Enter starts the next one".into(),
            (_, 1) => "The last try".into(),
            _ => format!("{left} wrong letters are left"),
        };
        let score = format!("{} of {} words found", self.won, self.played);
        let next = Element::Button {
            label: "Next word".into(),
            primary: game.is_over(),
            message: Some(Message::Next),
        };
        let mut children = vec![
            row(vec![text(score, TextStyle::Quiet), Element::Fill, next]),
            Element::Fill,
            row(vec![Element::Fill, text(game.shown(), TextStyle::Title), Element::Fill]),
            row(vec![Element::Progress { value: left as i32, max: TRIES as i32 }]),
            row(vec![Element::Fill, text(words, TextStyle::Body), Element::Fill]),
            Element::Fill,
        ];
        for letters in ROWS {
            let key = |letter: char| {
                let is_tried = game.tried.contains(&letter);
                let kind = match (is_tried, game.is_in_word(letter)) {
                    (true, true) => KeyKind::Main,
                    (true, false) => KeyKind::Quiet,
                    _ => KeyKind::Normal,
                };
                let is_wrong = is_tried && !game.is_in_word(letter);
                let label = if is_wrong { "·".into() } else { letter.to_ascii_uppercase().into() };
                Element::Key { label, kind, message: Message::Try(letter) }
            };
            let children_of_row =
                Element::Row { gap: 6, children: letters.chars().map(key).collect() };
            children.push(Element::Tall(Box::new(children_of_row)));
        }
        Element::Column { gap: 8, padding: 20, children }
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Next => self.next(),
            Message::Try(letter) if !self.game.is_over() => {
                self.game.try_letter(letter);
                if self.game.is_over() {
                    self.played += 1;
                    self.won += u32::from(self.game.is_won());
                    // Without a score, the game is still fun.
                    let _ = write_file(SCORE, format!("{} {}\n", self.won, self.played));
                }
            }
            Message::Try(_) => {}
        }
    }

    fn key(&self, key: Key, _modifiers: Modifiers) -> Option<Message> {
        match key {
            Key::Character(c) if c.is_ascii_alphabetic() => Some(Message::Try(c)),
            Key::Enter if self.game.is_over() => Some(Message::Next),
            _ => None,
        }
    }
}

fn main() {
    let Some(words) = packages::data_file("english-words", "words.txt") else {
        fail!("The list of words is missing. Type luxe repair")
    };
    let mut start = [0; 8];
    if system::random(&mut start).is_err() {
        start = time().to_le_bytes();
    }
    let score = String::from_utf8(files::read(SCORE).unwrap_or_default()).unwrap_or_default();
    let score: Vec<u32> = score.split_whitespace().filter_map(|word| word.parse().ok()).collect();
    let (won, played) = if let [won, played] = score[..] { (won, played) } else { (0, 0) };
    let chance = Chance::new(u64::from_le_bytes(start));
    let mut letters = Letters { words, chance, game: Game::new(""), won, played };
    letters.next();
    if let Err(e) = luxe_window::run(letters, "letters", "Letters", (560, 440), (460, 380)) {
        luxe_programs::explain_window_error(e);
    }
}
