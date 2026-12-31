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
/// Where files in the bin came from: name, tab and path in each line.
const BIN_ORIGINS: &str = "/settings/bin.txt";
pub const DOCUMENTS: &str = "/Documents";
pub const MUSIC: &str = "/Music";
pub const PICTURES: &str = "/Pictures";
/// Never larger than needed, because the desktop loads it.
pub const OWN_WALLPAPER: &str = "/settings/wallpaper.png";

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
    /// [`OWN_WALLPAPER`] instead of the one of the system.
    pub own_wallpaper: bool,
    /// Width and height of the screen, if the person has chosen one.
    pub screen: Option<(u32, u32)>,
    /// From 0 to 100.
    pub volume: u8,
    pub is_muted: bool,
    /// New messages can be heard.
    pub sounds: bool,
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
            own_wallpaper: false,
            screen: None,
            volume: 70,
            is_muted: false,
            sounds: true,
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
                "own wallpaper" => settings.own_wallpaper = yes,
                "screen" => {
                    let size = value.split_once(" x ");
                    let size = size.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                    settings.screen = size;
                }
                "volume" => {
                    if let Ok(volume @ 0..=100) = value.parse() {
                        settings.volume = volume;
                    }
                }
                "sound off" => settings.is_muted = yes,
                "message sounds" => settings.sounds = yes,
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
             own wallpaper: {}\nvolume: {}\nsound off: {}\nmessage sounds: {}\nname: {}\nshortcuts: {}\n",
            quality.map_or("Quality", |(_, name)| name),
            yes(self.animations),
            yes(self.long_clock),
            yes(self.clock_widget),
            yes(self.own_wallpaper),
            self.volume,
            yes(self.is_muted),
            yes(self.sounds),
            self.name,
            self.shortcuts.len()
        );
        if let Some((width, height)) = self.screen {
            text += &format!("screen: {width} x {height}\n");
        }
        for Shortcut { target, place: (x, y) } in &self.shortcuts {
            text += &format!("shortcut: {x} {y} {target}\n");
        }
        write_file(DESKTOP, text)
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

/// Creates a folder, unless it is there already.
pub fn make_folder(path: &str) -> Result<(), Error> {
    match files::create_folder(path) {
        Err(Error::AlreadyExists) => Ok(()),
        result => result,
    }
}

/// The picture of an icon. Installed programs bring their own.
pub fn icon_path(name: &str) -> String {
    if name.starts_with('/') { name.into() } else { format!("/system/icons/{name}.qoi") }
}

/// The icon for a file, by its name.
pub fn file_icon(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    let text = [".txt", ".md", ".log", ".toml", ".rs", ".csv", ".json"];
    match name.as_str() {
        name if luxe_pictures::is_picture(name) => "picture",
        name if luxe_music::is_song(name) => "song",
        name if text.iter().any(|ending| name.ends_with(ending)) => "text",
        _ => "file",
    }
}

/// Finds a name that is still free in a folder, such as `Notes 2.txt`.
pub fn free_name(folder: &str, name: &str) -> String {
    let (stem, ending) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    let names = (1..10_000).map(|number| match number {
        1 => name.into(),
        _ => format!("{stem} {number}{ending}"),
    });
    let mut names = names;
    names
        .find(|name| files::info(&crate::child(folder, name)).is_err())
        .unwrap_or_else(|| name.into())
}

/// Replaces the contents of a file.
pub fn write_file(path: &str, contents: impl AsRef<[u8]>) -> Result<(), Error> {
    let contents = contents.as_ref();
    let file = File::change(path)?;
    file.write(0, contents)?;
    file.set_size(contents.len() as u64)?;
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
    let _ = write_file(RECENT, text);
}

/// Moves a file or folder to the bin, under a name that is still free there.
pub fn move_to_bin(path: &str) -> Result<(), Error> {
    make_folder(BIN)?;
    let name = free_name(BIN, path.rsplit('/').next().unwrap_or(path));
    files::rename(path, &crate::child(BIN, &name))?;
    let mut origins = bin_origins();
    origins.retain(|(other, _)| *other != name);
    origins.push((name, path.into()));
    save_origins(&origins)
}

/// Names in the bin and where they came from.
fn bin_origins() -> Vec<(String, String)> {
    let text = files::read(BIN_ORIGINS).unwrap_or_default();
    let split = |line: &str| line.split_once('\t').map(|(name, path)| (name.into(), path.into()));
    String::from_utf8_lossy(&text).lines().filter_map(split).collect()
}

fn save_origins(origins: &[(String, String)]) -> Result<(), Error> {
    let lines = origins.iter().map(|(name, path)| format!("{name}\t{path}\n"));
    write_file(BIN_ORIGINS, lines.collect::<String>())
}

/// Moves something from the bin back to where it was. Returns its new path.
pub fn restore(name: &str) -> Result<String, Error> {
    let mut origins = bin_origins();
    let index = origins.iter().position(|(other, _)| other == name);
    let origin = index.map_or_else(|| crate::child("/", name), |index| origins[index].1.clone());
    let (folder, old_name) = origin.rsplit_once('/').unwrap_or(("", &origin));
    // The folder may be gone in the meantime.
    let is_there = files::info(folder).is_ok_and(|info| info.is_folder());
    let folder = if is_there { folder } else { "/" };
    let target = crate::child(folder, &free_name(folder, old_name));
    files::rename(&crate::child(BIN, name), &target)?;
    if let Some(index) = index {
        origins.remove(index);
        save_origins(&origins)?;
    }
    Ok(target)
}

/// Deletes one thing in the bin for good.
pub fn delete_from_bin(name: &str) -> Result<(), Error> {
    let path = crate::child(BIN, name);
    remove_all(&path)?;
    let mut origins = bin_origins();
    origins.retain(|(other, _)| other != name);
    save_origins(&origins)
}

/// Removes a file, or a folder with everything in it.
fn remove_all(path: &str) -> Result<(), Error> {
    if files::info(path)?.is_folder() {
        let mut all = Vec::new();
        crate::walk(path, &mut |folder, name, _| {
            all.push(crate::child(folder, name));
            Ok(())
        })?;
        // Contents come after their folders.
        all.iter().rev().try_for_each(|path| files::remove(path))?;
    }
    files::remove(path)
}

/// Deletes everything in the bin for good.
pub fn empty_bin() -> Result<(), Error> {
    let items = match files::list(BIN) {
        Err(Error::NotFound) => return Ok(()),
        result => result?,
    };
    items.iter().try_for_each(|(name, _)| remove_all(&crate::child(BIN, name)))?;
    save_origins(&[])
}

/// A program with a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub program: String,
    /// Where the program is.
    pub path: String,
    /// A name in `/system/icons`, or the path of a picture.
    pub icon: String,
    pub name: String,
    /// Always in the taskbar.
    pub pinned: bool,
}

/// The programs with windows that are on this computer. `/system/apps.txt` holds
/// their names and icons. A plus marks those that are always in the taskbar.
/// Programs from the Luxe Store follow.
pub fn installed_apps() -> Vec<App> {
    let list = files::read("/system/apps.txt").unwrap_or_default();
    let mut apps: Vec<App> = String::from_utf8_lossy(&list)
        .lines()
        .filter_map(|line| {
            let (line, pinned) = match line.strip_prefix('+') {
                Some(line) => (line, true),
                None => (line, false),
            };
            let mut words = line.splitn(3, ' ');
            let (program, icon, name) = (words.next()?, words.next()?, words.next()?);
            let path = format!("/system/programs/{program}");
            let (program, icon, name) = (program.into(), icon.into(), name.into());
            Some(App { program, path, icon, name, pinned })
        })
        .filter(|app| files::info(&app.path).is_ok())
        .collect();
    for app in crate::packages::apps() {
        // Nothing takes the place of a program of the system.
        if !apps.iter().any(|other| other.program == app.program) {
            apps.push(app);
        }
    }
    apps
}
