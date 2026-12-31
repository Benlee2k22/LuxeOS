//! Music: plays the songs in a folder, one after the other.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_music::{Problem, Song, is_song};
use luxe_programs::settings::{self, MUSIC};
use luxe_programs::{child, explain_window_error};
use luxe_sdk::abi::{Key, Modifiers};
use luxe_sdk::sound::{RATE, Sound};
use luxe_sdk::{Error, arguments, files};
use luxe_ui::{App, Cell, Element, TextStyle, button, row, text};

luxe_sdk::program!(main);

/// Larger files do not fit into the memory of a program.
const LARGEST: u64 = 160 << 20;
/// How far to stay ahead of what is heard, and how often to look: 400 ms, 50 ms.
const AHEAD: u64 = RATE as u64 * 2 / 5;
const LOOK: u64 = 50_000;

#[derive(Clone)]
enum Message {
    Tick,
    PlayOrPause,
    Before,
    Next,
    Choose(usize),
    /// Goes to this second of the song.
    Go(i32),
    Skip(i64),
}

struct Playing {
    song: Song,
    /// The next frame to hand over.
    next: u64,
}

struct Music {
    folder: String,
    songs: Vec<String>,
    /// Index in the list.
    chosen: usize,
    playing: Option<Playing>,
    /// Missing while there is a pause.
    sound: Option<Sound>,
    problem: String,
}

/// The name of a file without its ending.
fn title(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(title, _)| title)
}

fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

impl Music {
    fn new(path: Option<&str>) -> Self {
        let _ = settings::make_folder(MUSIC);
        let (folder, name) = match path.and_then(|path| path.rsplit_once('/')) {
            Some((folder, name)) => (if folder.is_empty() { "/" } else { folder }, Some(name)),
            None => (MUSIC, path),
        };
        let mut music = Self {
            folder: folder.into(),
            songs: Vec::new(),
            chosen: 0,
            playing: None,
            sound: None,
            problem: String::new(),
        };
        music.look();
        if let Some(index) = name.and_then(|name| music.songs.iter().position(|s| s == name)) {
            music.start(index);
        }
        music
    }

    /// Reads the folder again. The song that plays stays chosen.
    fn look(&mut self) {
        let old = self.songs.get(self.chosen).cloned();
        let items = files::list(&self.folder).unwrap_or_default();
        let songs = items.into_iter().filter(|(name, info)| !info.is_folder() && is_song(name));
        self.songs = songs.map(|(name, _)| name).collect();
        self.songs.sort_by_cached_key(|name| name.to_lowercase());
        self.chosen = self.songs.iter().position(|name| Some(name) == old.as_ref()).unwrap_or(0);
    }

    fn start(&mut self, index: usize) {
        let Some(name) = self.songs.get(index).cloned() else { return };
        self.pause();
        self.chosen = index;
        self.playing = None;
        let path = child(&self.folder, &name);
        let load = || -> Result<Song, String> {
            let size = files::info(&path).map_err(|e| format!("{e}"))?.size;
            if size > LARGEST {
                return Err("it is too large".into());
            }
            let bytes = files::read(&path).map_err(|e| format!("{e}"))?;
            Song::new(bytes).map_err(|problem| match problem {
                Problem::Unknown => "it is neither WAV nor MP3, or damaged".into(),
                Problem::Empty => "there is nothing in it".into(),
            })
        };
        match load() {
            Ok(song) => {
                self.playing = Some(Playing { song, next: 0 });
                self.go_on();
            }
            Err(problem) => self.problem = format!("Cannot play {}: {problem}", title(&name)),
        }
    }

    fn go_on(&mut self) {
        self.problem.clear();
        match Sound::open() {
            Ok(sound) => self.sound = Some(sound),
            Err(Error::NotFound) => {
                self.problem = "There is no sound card that Luxe OS knows".into();
            }
            Err(e) => self.problem = format!("Cannot play: {e}"),
        }
        self.feed();
    }

    /// Takes back what nobody has heard yet, so that it goes on exactly there.
    fn pause(&mut self) {
        if let Some(sound) = self.sound.take()
            && let Some(playing) = &mut self.playing
        {
            playing.next = playing.next.saturating_sub(sound.waiting());
            sound.forget();
        }
    }

    /// The frame that is heard now.
    fn place(&self) -> u64 {
        let waiting = self.sound.as_ref().map_or(0, Sound::waiting);
        self.playing.as_ref().map_or(0, |playing| playing.next.saturating_sub(waiting))
    }

    fn go_to(&mut self, frame: u64) {
        let Some(playing) = &mut self.playing else { return };
        playing.next = frame.min(playing.song.length());
        if let Some(sound) = &self.sound {
            sound.forget();
        }
        self.feed();
    }

    /// Hands over the next piece.
    fn feed(&mut self) {
        let (Some(sound), Some(playing)) = (&self.sound, &mut self.playing) else { return };
        let waiting = sound.waiting();
        if playing.next >= playing.song.length() {
            if waiting == 0 {
                self.sound = None;
                self.playing = None;
                if self.chosen + 1 < self.songs.len() {
                    self.start(self.chosen + 1);
                }
            }
            return;
        }
        let count = AHEAD.saturating_sub(waiting) as usize;
        let frames = playing.song.read(playing.next, count);
        playing.next += frames.len() as u64;
        if sound.play(&frames).is_err() {
            self.pause();
        }
    }

    fn play_or_pause(&mut self) {
        match (&self.playing, &self.sound) {
            (Some(_), Some(_)) => self.pause(),
            (Some(_), None) => self.go_on(),
            (None, _) => {
                self.look();
                self.start(self.chosen);
            }
        }
    }
}

impl App for Music {
    type Message = Message;

    fn view(&self) -> Element<Message> {
        let name = self.songs.get(self.chosen).filter(|_| self.playing.is_some());
        let (heading, about) = match (name, &self.playing) {
            (Some(name), Some(playing)) => {
                let rate = playing.song.rate;
                let about = format!("{}.{} kHz", rate / 1000, rate % 1000 / 100);
                (title(name), about)
            }
            _ if self.songs.is_empty() => {
                ("No songs here yet", "Put MP3 or WAV files into the folder Music".into())
            }
            _ => ("Music", format!("{} songs", self.songs.len())),
        };
        let second = u64::from(RATE);
        let length = self.playing.as_ref().map_or(0, |playing| playing.song.length() / second);
        let place = (self.place() / second).min(length);
        let is_on = self.sound.is_some();
        let mut children = vec![
            text(heading, TextStyle::Title),
            text(about, TextStyle::Quiet),
            Element::Space(4),
            Element::Slider {
                value: place as i32,
                max: length.max(1) as i32,
                message: Message::Go,
            },
            row(vec![
                text(clock(place), TextStyle::Quiet),
                Element::Fill,
                text(clock(length), TextStyle::Quiet),
            ]),
            row(vec![
                Element::Fill,
                button("Back", Message::Before),
                Element::Button {
                    label: if is_on { "Pause" } else { "Play" }.into(),
                    primary: true,
                    message: (!self.songs.is_empty()).then_some(Message::PlayOrPause),
                },
                button("Next", Message::Next),
                Element::Fill,
            ]),
        ];
        if !self.problem.is_empty() {
            children.push(text(self.problem.as_str(), TextStyle::Quiet));
        }
        children.push(Element::Line);
        let item = |(index, name): (usize, &String)| Element::Item {
            cells: vec![Cell { text: title(name).into(), width: 0, right: false, quiet: false }],
            selected: index == self.chosen && self.playing.is_some(),
            message: Some(Message::Choose(index)),
        };
        let list = self.songs.iter().enumerate().map(item).collect();
        let list = Element::Column { gap: 2, padding: 0, children: list };
        children.push(Element::Tall(Box::new(Element::Scroll(Box::new(list)))));
        Element::Column { gap: 10, padding: 20, children }
    }

    fn update(&mut self, message: Message) {
        let second = u64::from(RATE);
        match message {
            Message::Tick => self.feed(),
            Message::PlayOrPause => self.play_or_pause(),
            Message::Choose(index) => self.start(index),
            // Like all players: first to the start of the song.
            Message::Before if self.place() > 3 * second || self.chosen == 0 => self.go_to(0),
            Message::Before => self.start(self.chosen - 1),
            Message::Next => self.start(self.chosen + 1),
            Message::Go(to) => self.go_to(to.max(0) as u64 * second),
            Message::Skip(seconds) => {
                let place = self.place() as i64 + seconds * second as i64;
                self.go_to(place.max(0) as u64);
            }
        }
    }

    fn key(&self, key: Key, _modifiers: Modifiers) -> Option<Message> {
        Some(match key {
            Key::Character(' ') => Message::PlayOrPause,
            Key::Left => Message::Skip(-5),
            Key::Right => Message::Skip(5),
            _ => return None,
        })
    }

    fn timer(&self) -> Option<(u64, Message)> {
        self.sound.is_some().then_some((LOOK, Message::Tick))
    }
}

fn main() {
    let path = arguments().next();
    let music = Music::new(path.as_deref());
    if let Err(e) = luxe_window::run(music, "music", "Music", (460, 520), (360, 380)) {
        explain_window_error(e);
    }
}
