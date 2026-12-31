//! Settings of the desktop, and other small files that several programs share.
//!
//! All of them are plain text, so they can be read and changed by hand.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use luxe_sdk::files::{self, File};
use luxe_sdk::{Error, abi::Date, system};

const DESKTOP: &str = "/settings/desktop.txt";
const RECENT: &str = "/settings/recent.txt";
const MOST_RECENT: usize = 12;
/// Deleted files wait here until somebody empties it.
pub const BIN: &str = "/Bin";

/// How much work goes into the look of the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// Solid surfaces, no movement, small shadows.
    Performance,
    /// Glass in front of the wallpaper only.
    Balanced,
    /// Glass also shows the windows behind it.
    Full,
}

pub const QUALITIES: [(Quality, &str); 3] = [
    (Quality::Performance, "Performance"),
    (Quality::Balanced, "Balanced"),
    (Quality::Full, "Quality"),
];

/// Something on the desktop that can be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    /// `computer`, `files`, `bin`, the name of a program or the path of a file.
    pub target: String,
    /// Column and row on the grid.
    pub place: (i32, i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub quality: Quality,
    pub animations: bool,
    pub long_clock: bool,
    pub clock_widget: bool,
    /// The name of the person in the Start menu.
    pub name: String,
    pub shortcuts: Vec<Shortcut>,
}

pub fn default_shortcuts() -> Vec<Shortcut> {
    let at =
        |(row, target): (usize, &str)| Shortcut { target: target.into(), place: (0, row as i32) };
    ["computer", "files", "bin"].into_iter().enumerate().map(at).collect()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: Quality::Full,
            animations: true,
            long_clock: true,
            clock_widget: true,
            name: "User".into(),
            shortcuts: default_shortcuts(),
        }
    }
}

impl Settings {
    /// Reads the settings. Whatever is missing or damaged keeps its default.
    pub fn load() -> Self {
        let mut settings = Self::default();
        let Ok(text) = files::read(DESKTOP) else { return settings };
        let mut shortcuts = Vec::new();
        let mut has_shortcuts = false;
        for line in String::from_utf8_lossy(&text).lines() {
            let Some((key, value)) = line.split_once(':') else { continue };
            let value = value.trim();
            let yes = value == "yes";
            match key.trim() {
                "quality" => {
                    if let Some((quality, _)) = QUALITIES.iter().find(|(_, name)| *name == value) {
                        settings.quality = *quality;
                    }
                }
                "animations" => settings.animations = yes,
                "24-hour clock" => settings.long_clock = yes,
                "clock on the desktop" => settings.clock_widget = yes,
                "name" if !value.is_empty() => settings.name = value.chars().take(40).collect(),
                "shortcuts" => has_shortcuts = true,
                "shortcut" => {
                    let mut words = value.splitn(3, ' ');
                    let mut number = || words.next()?.parse::<i32>().ok().map(|n| n.clamp(0, 200));
                    if let (Some(x), Some(y)) = (number(), number())
                        && let Some(target) = words.next()
                    {
                        shortcuts.push(Shortcut { target: target.into(), place: (x, y) });
                    }
                }
                _ => {}
            }
        }
        if has_shortcuts {
            settings.shortcuts = shortcuts;
        }
        settings
    }

    pub fn save(&self) -> Result<(), Error> {
        let yes = |value: bool| if value { "yes" } else { "no" };
        let quality = QUALITIES.iter().find(|(quality, _)| *quality == self.quality);
        let mut text = format!(
            "quality: {}\nanimations: {}\n24-hour clock: {}\nclock on the desktop: {}\n\
             name: {}\nshortcuts: {}\n",
            quality.map_or("Quality", |(_, name)| name),
            yes(self.animations),
            yes(self.long_clock),
            yes(self.clock_widget),
            self.name,
            self.shortcuts.len()
        );
        for Shortcut { target, place: (x, y) } in &self.shortcuts {
            text += &format!("shortcut: {x} {y} {target}\n");
        }
        write_file(DESKTOP, &text)
    }

    /// The time of day the way the person wants to see it.
    pub fn clock(&self, date: Date) -> String {
        if self.long_clock {
            return format!("{:02}:{:02}", date.hour, date.minute);
        }
        let half = if date.hour < 12 { "am" } else { "pm" };
        format!("{}:{:02} {half}", (date.hour + 11) % 12 + 1, date.minute)
    }
}

/// Replaces the contents of a text file.
pub fn write_file(path: &str, text: &str) -> Result<(), Error> {
    let file = File::change(path)?;
    file.write(0, text.as_bytes())?;
    file.set_size(text.len() as u64)?;
    file.close()
}

/// For example "Wednesday, 30 December".
pub fn long_date(date: Date) -> String {
    const DAYS: [&str; 7] =
        ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    // The first day of 1970 was a Thursday.
    let day = DAYS[((date.to_seconds() / 86_400 + 4) % 7) as usize];
    let month = MONTHS[usize::from(date.month).clamp(1, 12) - 1];
    format!("{day}, {} {month}", date.day)
}

/// How long ago something was, in a few words.
pub fn ago(seconds: u64) -> String {
    let now = system::date().to_seconds();
    let passed = now.saturating_sub(seconds);
    match passed {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", passed / 60),
        _ if now / 86_400 == seconds / 86_400 => format!("{} h ago", passed / 3600),
        _ if now / 86_400 == seconds / 86_400 + 1 => "Yesterday".into(),
        _ => {
            let date = Date::from_seconds(seconds).to_string();
            date.split(' ').take(2).collect::<Vec<_>>().join(" ")
        }
    }
}

/// Files that were opened last, with the time, newest first. Files that are gone
/// are left out.
pub fn recent() -> Vec<(u64, String)> {
    let text = files::read(RECENT).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter_map(|(time, path)| Some((time.parse().ok()?, path.into())))
        .filter(|(_, path): &(u64, String)| files::info(path).is_ok())
        .collect()
}

pub fn remember_recent(path: &str) {
    let mut all = recent();
    all.retain(|(_, other)| other != path);
    all.insert(0, (system::date().to_seconds(), path.into()));
    let text: String =
        all.iter().take(MOST_RECENT).map(|(time, path)| format!("{time} {path}\n")).collect();
    // Without a working disk there are just no recent files.
    let _ = write_file(RECENT, &text);
}

/// Moves a file or folder to the bin, under a name that is still free there.
pub fn move_to_bin(path: &str) -> Result<(), Error> {
    match files::create_folder(BIN) {
        Ok(()) | Err(Error::AlreadyExists) => {}
        Err(e) => return Err(e),
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let (stem, ending) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    for number in 1..1000 {
        let new = match number {
            1 => format!("{BIN}/{name}"),
            _ => format!("{BIN}/{stem} {number}{ending}"),
        };
        match files::rename(path, &new) {
            Err(Error::AlreadyExists) => {}
            result => return result,
        }
    }
    Err(Error::AlreadyExists)
}

/// Deletes everything in the bin for good.
pub fn empty_bin() -> Result<(), Error> {
    let mut all = Vec::new();
    match crate::walk(BIN, &mut |folder, name, _| {
        all.push(crate::child(folder, name));
        Ok(())
    }) {
        Err(Error::NotFound) => return Ok(()),
        result => result?,
    }
    // Contents come after their folders.
    all.iter().rev().try_for_each(|path| files::remove(path))
}

/// A program with a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub program: String,
    pub icon: String,
    pub name: String,
}

/// The programs with windows that are on this computer. `/system/apps.txt` holds
/// their names and icons.
pub fn installed_apps() -> Vec<App> {
    let list = files::read("/system/apps.txt").unwrap_or_default();
    String::from_utf8_lossy(&list)
        .lines()
        .filter_map(|line| {
            let mut words = line.splitn(3, ' ');
            let (program, icon, name) = (words.next()?, words.next()?, words.next()?);
            Some(App { program: program.into(), icon: icon.into(), name: name.into() })
        })
        .filter(|app| files::info(&format!("/system/programs/{}", app.program)).is_ok())
        .collect()
}
