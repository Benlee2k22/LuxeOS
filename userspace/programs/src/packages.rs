//! What is installed and what could be. Only the command `luxe` changes any of
//! this, the kernel refuses it for everything else.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use luxe_package::{
    Entry, Head, INFO, Index, Info, Installed, Key, Package, Rights, SYSTEM, Version, hash, newest,
    open_text, to_hex, unpack,
};
use luxe_sdk::files::{self, File};

use crate::settings::App;

/// Each version of a package has a folder of its own in here.
pub const FOLDER: &str = "/programs";
/// The list of what is installed, twice. See `luxe_package::Installed`.
pub const LISTS: [&str; 2] = ["/programs/list-1.txt", "/programs/list-2.txt"];
pub const HISTORY: &str = "/programs/history.txt";
pub const TAKEN: &str = "/programs/taken.txt";
/// Copies of the indexes from the web.
pub const INDEXES: &str = "/programs/indexes";
/// Programs keep their own settings here, in a folder with their name.
pub const OWN: &str = "/settings/programs";
/// Addresses and folders with packages, one per line.
const REPOSITORIES: &str = "/settings/repositories.txt";
/// The packages that come with the system.
pub const OFFLINE: &str = "/system/packages";
const ONLINE: &str = "https://raw.githubusercontent.com/Benlee2k22/LuxeOS/main/repository";
pub const INDEX: &str = "index.luxe";
const KEYS: &str = "/system/keys";

pub fn read_text(path: &str) -> Option<String> {
    String::from_utf8(files::read(path).ok()?).ok()
}

pub struct State {
    /// Which of the two lists is the current one.
    pub place: usize,
    pub installed: Installed,
    /// The list before the last change, to go back.
    pub before: Option<Installed>,
}

impl State {
    pub fn load() -> Self {
        let [a, b] = LISTS.map(|path| Installed::parse(&read_text(path)?));
        let (place, installed, before) = newest(a, b);
        Self { place, installed, before }
    }
}

pub fn folder(name: &str, version: Version) -> String {
    format!("{FOLDER}/{name}/{version}")
}

/// The description of an installed package.
pub fn info(package: &Package) -> Option<Info> {
    info_in(&folder(&package.name, package.version))
}

pub fn info_in(folder: &str) -> Option<Info> {
    Info::parse(&read_text(&format!("{folder}/{INFO}"))?)
}

/// The description of the running system.
pub fn system() -> Option<Info> {
    info_in("/system")
}

pub fn system_version() -> Version {
    system().map(|info| info.version).unwrap_or_default()
}

/// Finds an installed program by its name.
pub fn find_program(name: &str) -> Option<String> {
    State::load().installed.packages.iter().find_map(|package| {
        let info = info(package)?;
        let has = info.app.iter().chain(&info.commands).any(|other| other == name);
        has.then(|| format!("{}/{name}", folder(&package.name, package.version)))
    })
}

/// Reads a text file of an installed package, for programs that need it.
pub fn data_file(package: &str, name: &str) -> Option<String> {
    let installed = State::load().installed;
    let package = installed.get(package)?;
    read_text(&format!("{}/{name}", folder(&package.name, package.version)))
}

/// Names of the installed programs for the shell.
pub fn commands() -> Vec<String> {
    let infos = State::load().installed.packages.into_iter().filter_map(|p| info(&p));
    infos.flat_map(|info| info.commands.into_iter().chain(info.app)).collect()
}

/// The installed programs with windows.
pub fn apps() -> Vec<App> {
    let app = |package: &Package| {
        let (info, folder) = (info(package)?, folder(&package.name, package.version));
        let program = info.app?;
        Some(App {
            path: format!("{folder}/{program}"),
            program,
            icon: format!("{folder}/icon.qoi"),
            name: info.title,
            pinned: false,
        })
    };
    let mut apps: Vec<App> = State::load().installed.packages.iter().filter_map(app).collect();
    apps.sort_by(|a, b| a.name.cmp(&b.name));
    apps
}

/// The keys that may sign packages.
pub fn keys() -> Vec<Key> {
    let items = files::list(KEYS).unwrap_or_default();
    items
        .iter()
        .filter_map(|(name, _)| Key::parse(&read_text(&format!("{KEYS}/{name}"))?))
        .collect()
}

/// A place with packages, and what was in it at the last look.
pub struct Repository {
    /// A folder or a web address.
    pub place: String,
    pub index: Index,
}

impl Repository {
    pub fn is_online(place: &str) -> bool {
        !place.starts_with('/')
    }

    /// Where the index is kept.
    pub fn index_path(place: &str) -> String {
        if Self::is_online(place) {
            format!("{INDEXES}/{}.luxe", &to_hex(&hash(place.as_bytes()))[..16])
        } else {
            format!("{place}/{INDEX}")
        }
    }

    /// Reads and checks the index that is on the disk.
    pub fn load(place: &str, keys: &[Key]) -> Option<Self> {
        let file = files::read(&Self::index_path(place)).ok()?;
        let index = Index::parse(open_text(&file, keys)?)?;
        Some(Self { place: place.into(), index })
    }
}

/// All places with packages. The one on the disk comes first, because it is the
/// quickest.
pub fn places() -> Vec<String> {
    let mut places = Vec::from([String::from(OFFLINE)]);
    match read_text(REPOSITORIES) {
        Some(text) => {
            let lines = text.lines().map(str::trim);
            let lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
            places.extend(lines.map(|line| line.trim_end_matches('/').into()));
        }
        None => places.push(ONLINE.into()),
    }
    places
}

pub fn repositories() -> Vec<Repository> {
    let keys = keys();
    places().iter().filter_map(|place| Repository::load(place, &keys)).collect()
}

/// The newest version of every package that works on this system, and of the
/// system itself, by title.
pub fn available(repositories: &[Repository]) -> Vec<Entry> {
    let version = system_version();
    let mut all: Vec<Entry> = Vec::new();
    for entry in repositories.iter().flat_map(|repository| &repository.index.entries) {
        let needs = &entry.info.needs;
        if needs.iter().any(|need| need.name == SYSTEM && need.version > version) {
            continue;
        }
        match all.iter_mut().find(|other| other.info.name == entry.info.name) {
            Some(other) if other.info.version < entry.info.version => *other = entry.clone(),
            Some(_) => {}
            None => all.push(entry.clone()),
        }
    }
    all.sort_by(|a, b| a.info.title.cmp(&b.info.title));
    all
}

/// The name of the icon in a package.
pub const ICON: &str = "icon.qoi";

/// Where the icons of packages from the web are kept.
pub fn icon_path(info: &Info) -> String {
    format!("{INDEXES}/{}-{}.qoi", info.name, info.version)
}

/// Finds the icon of a package, installed or not.
pub fn icon(info: &Info, repositories: &[Repository]) -> Option<Vec<u8>> {
    if let Ok(file) = files::read(&format!("{}/{ICON}", folder(&info.name, info.version))) {
        return Some(file);
    }
    for repository in repositories.iter().filter(|r| !Repository::is_online(&r.place)) {
        let mut entries = repository.index.entries.iter();
        if let Some(entry) = entries.find(|entry| entry.info == *info) {
            let file = File::open(&format!("{}/{}", repository.place, entry.path)).ok()?;
            return unpack_icon(entry, |from, to| {
                let mut data = alloc::vec![0; (to - from) as usize];
                let read = file.read(from, &mut data).ok()?;
                (read == data.len()).then_some(data)
            });
        }
    }
    files::read(&icon_path(info)).ok()
}

/// Gets only the icon out of a package. `read` returns some bytes of it.
pub fn unpack_icon(
    entry: &Entry,
    mut read: impl FnMut(u64, u64) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let start = read(0, entry.head)?;
    // The hash in the signed index makes a second signature unnecessary.
    let head = Some(start).filter(|start| hash(start) == entry.hash)?;
    let head = Head::open_checked(&head)?;
    let (at, content) = head.places().find(|(_, content)| content.path == ICON)?;
    unpack(content, &read(at, at + content.packed)?)
}

/// What a program may do, in words.
pub fn describe(rights: Rights) -> Vec<&'static str> {
    let all = [(rights.network, "Use the network"), (rights.files, "Open and change your files")];
    all.into_iter().filter(|(has, _)| *has).map(|(_, words)| words).collect()
}

/// The rights that a package asks for but does not get.
pub fn taken(package: &str) -> Rights {
    Rights::taken(&read_text(TAKEN).unwrap_or_default(), package)
}

/// What Luxe OS does about updates on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Updates {
    #[default]
    Nothing,
    Tell,
    /// Installs what closes security holes, and tells about the rest.
    Security,
    Everything,
}

const UPDATES: &str = "/settings/updates.txt";
pub const UPDATE_CHOICES: [(Updates, &str); 4] = [
    (Updates::Nothing, "Nothing"),
    (Updates::Tell, "Tell me"),
    (Updates::Security, "Security"),
    (Updates::Everything, "All"),
];

impl Updates {
    pub fn load() -> Self {
        let text = read_text(UPDATES).unwrap_or_default();
        let choice = text.lines().next().unwrap_or("").strip_prefix("updates: ");
        let choice = UPDATE_CHOICES.iter().find(|(_, name)| Some(*name) == choice);
        choice.map(|(choice, _)| *choice).unwrap_or_default()
    }

    pub fn save(self) -> Result<(), luxe_sdk::Error> {
        let name = UPDATE_CHOICES.iter().find(|(choice, _)| *choice == self);
        let name = name.map_or("", |(_, name)| *name);
        crate::settings::write_file(UPDATES, format!("updates: {name}\n"))
    }
}
