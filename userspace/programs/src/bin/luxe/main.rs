//! The package manager: `luxe install mines`.
//!
//! The only program that may change what is installed. The Luxe Store calls it
//! as well, with `--store` as the first word.
#![no_std]
#![no_main]

extern crate alloc;

mod change;
mod output;
mod source;
mod system;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use luxe_package::{
    Change, Entry, HEAD, Head, Index, Key, Kind, Package, Plan, Rights, SYSTEM, hash, open_text,
};
use luxe_programs::packages::{
    self, FOLDER, INDEX, INDEXES, Repository, State, TAKEN, Updates, available, describe, folder,
    system_version,
};
use luxe_programs::settings::{make_folder, write_file};
use luxe_programs::{child, size, table};
use luxe_sdk::abi::Date;
use luxe_sdk::messages::Listener;
use luxe_sdk::system::{Copies, Other, copies};
use luxe_sdk::{arguments, files};

use change::{apply, clean_up, commit, is_intact, on_disk};
use output::Progress;
use source::Source;

luxe_sdk::program!(main);

const HELP: &str = "\
luxe search [text]        Shows packages that can be installed
luxe info <package>       Describes a package
luxe install <package>    Installs a package, or a file such as /Downloads/mines.luxe
luxe remove <package>     Removes a package
luxe list                 Shows what is installed
luxe update               Looks for new versions
luxe upgrade [luxe-os]    Installs new versions of programs, or of Luxe OS
luxe undo [luxe-os]       Goes back to how it was before the last change
luxe allow <package> <network or files>
luxe forbid <package> <network or files>
luxe history              Shows what has changed
luxe clean                Removes what nobody needs any more
luxe repair               Checks every file and replaces damaged ones";

const LONGEST_INDEX: usize = 4 << 20;

fn main() {
    let mut words: Vec<String> = arguments().collect();
    let is_for_store = words.first().is_some_and(|word| word == "--store");
    if is_for_store {
        words.remove(0);
    }
    let progress = Progress::new(is_for_store);
    let (command, rest) = match words.split_first() {
        Some((command, rest)) => (command.as_str(), rest),
        None => ("help", &[][..]),
    };
    let changes = [
        "install",
        "remove",
        "update",
        "upgrade",
        "undo",
        "allow",
        "forbid",
        "clean",
        "repair",
        "automatic",
    ];
    // Two of them at once would get in each other's way. The name is free again
    // when this program ends, whatever happens.
    let mut lock = None;
    if changes.contains(&command) {
        match Listener::new("packages") {
            Ok(listener) => lock = Some(listener),
            Err(_) => {
                progress.end(Err("Luxe is changing something already. Try again later".into()))
            }
        }
        if let Err(e) = make_folder(FOLDER) {
            progress.end(Err(on_disk(e)));
        }
    }
    let mut manager = Manager { state: State::load(), keys: packages::keys(), progress };
    let result = match (command, rest) {
        ("search", _) => manager.search(&rest.join(" ")),
        ("info", [name]) => manager.info(name),
        ("list", []) => manager.list(),
        ("install", [_, ..]) => manager.install(rest),
        ("remove", [_, ..]) => manager.remove(rest),
        ("update", []) => manager.update(),
        ("upgrade", []) => manager.upgrade(),
        ("upgrade", [name]) if name == SYSTEM => manager.upgrade_system(),
        ("undo", []) => manager.undo(),
        ("undo", [name]) if name == SYSTEM => system::go_back(),
        ("allow", [name, right]) => manager.set_right(name, right, true),
        ("forbid", [name, right]) => manager.set_right(name, right, false),
        ("history", []) => history(),
        ("clean", []) => manager.clean(),
        ("repair", []) => manager.repair(),
        ("automatic", []) => manager.automatic(),
        ("help", _) => Ok(HELP.into()),
        _ => Err(format!("Luxe does not understand that\n\n{HELP}")),
    };
    drop(lock);
    manager.progress.end(result);
}

struct Manager {
    state: State,
    keys: Vec<Key>,
    progress: Progress,
}

/// What a package needs besides the system.
fn needs(package: &Package) -> Vec<String> {
    let info = packages::info(package);
    info.map_or(Vec::new(), |info| info.needs.into_iter().map(|need| need.name).collect())
}

fn history() -> Result<String, String> {
    let text = packages::read_text(packages::HISTORY).unwrap_or_default();
    let line = |line: &str| {
        let (time, text) = line.split_once('\t')?;
        Some(format!("{}\t{text}\n", Date::from_seconds(time.parse().ok()?)))
    };
    let lines: String = text.lines().filter_map(line).collect();
    if lines.is_empty() {
        return Ok("Nothing has changed so far".into());
    }
    table(&lines);
    Ok(String::new())
}

impl Manager {
    fn search(&self, wanted: &str) -> Result<String, String> {
        let wanted = wanted.to_lowercase();
        let mut entries = available(&packages::repositories());
        entries.retain(|Entry { info, .. }| {
            info.kind == Kind::Program
                && [&info.name, &info.title, &info.summary]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&wanted))
        });
        if entries.is_empty() {
            return Ok("Nothing found. Type luxe update to look for new packages".into());
        }
        let line = |Entry { info, .. }: &Entry| {
            let there = self.state.installed.get(&info.name);
            let state = there.map_or("", |p| {
                if p.version < info.version { " (update)" } else { " (installed)" }
            });
            format!("{} {}{state}\t{}\n", info.name, info.version, info.summary)
        };
        table(&entries.iter().map(line).collect::<String>());
        Ok(String::new())
    }

    fn list(&self) -> Result<String, String> {
        let mut lines = format!("{SYSTEM} {}\tThe system itself\n", system_version());
        for package in &self.state.installed.packages {
            let info = packages::info(package);
            let summary = info.map_or("Damaged. Type luxe repair".into(), |info| info.summary);
            lines += &format!("{} {}\t{summary}\n", package.name, package.version);
        }
        table(&lines);
        Ok(String::new())
    }

    fn info(&self, name: &str) -> Result<String, String> {
        let entries = available(&packages::repositories());
        let entry = entries.iter().find(|entry| entry.info.name == name);
        let there = self.state.installed.get(name);
        let installed = there
            .and_then(packages::info)
            .or_else(|| if name == SYSTEM { packages::system() } else { None });
        let info = match (entry, &installed) {
            (Some(entry), _) => &entry.info,
            (None, Some(info)) => info,
            (None, None) => return Err(format!("There is no package called {name}")),
        };
        let mut lines = format!("{}\t{}\n", info.title, info.summary);
        let mut add = |name: &str, value: &str| lines += &format!("{name}\t{value}\n");
        info.about.iter().for_each(|line| add("", line));
        if let Some(entry) = entry {
            add("Newest version", &info.version.to_string());
            let (get, disk) = (size(entry.length), size(entry.size));
            add("Size", &format!("{get} to get, {disk} on the disk"));
        }
        let version = installed.as_ref().map(|info| info.version.to_string());
        add("Installed", version.as_deref().unwrap_or("No"));
        if let Some(command) = info.commands.first() {
            add("Command", command);
        }
        for need in &info.needs {
            add("Needs", &format!("{} {}", need.name, need.version));
        }
        if info.kind == Kind::Program {
            let taken = packages::taken(name);
            let rights = describe(info.rights);
            for words in &rights {
                let is_taken = describe(taken).contains(words);
                add("May", &format!("{words}{}", if is_taken { " (you said no)" } else { "" }));
            }
            if rights.is_empty() {
                add("May", "Nothing but keep its own settings");
            }
        }
        for (index, line) in info.news.iter().enumerate() {
            add(if index == 0 { "News" } else { "" }, line);
        }
        table(&lines);
        Ok(String::new())
    }

    /// A package in a file, as if there were a repository with nothing else.
    fn open_file(&self, path: &str) -> Result<Repository, String> {
        let current = files::current_folder().unwrap_or_default();
        let path = if path.starts_with('/') { path.into() } else { child(&current, path) };
        let (place, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let source = Source::Folder(place.into());
        let length = files::info(&path).map_err(|e| format!("Cannot open {path}: {e}"))?.size;
        let wrong = || format!("{name} is not a package");
        let start = source.read(name, (0, HEAD as u64)).map_err(|_| wrong())?;
        let head = Head::length(&start).ok_or_else(wrong)? as u64;
        let file = source.read(name, (0, head)).map_err(|_| wrong())?;
        let Some(opened) = Head::open(&file, &self.keys) else {
            return Err(format!("{name} is damaged, or signed by nobody that Luxe OS trusts"));
        };
        let entry = Entry {
            size: opened.info.size(),
            info: opened.info.without_files(),
            path: name.into(),
            length,
            head,
            hash: hash(&file),
        };
        Ok(Repository {
            place: place.into(),
            index: Index { entries: vec![entry], ..Index::default() },
        })
    }

    /// Shows what will happen, and does it.
    fn perform(&mut self, plan: Plan, repositories: &[Repository]) -> Result<String, String> {
        let plan: Vec<(Change, Entry, String)> = plan
            .into_iter()
            .map(|change| {
                let repository = &repositories[change.source.0];
                let entry = repository.index.entries[change.source.1].clone();
                (change, entry, repository.place.clone())
            })
            .collect();
        for (change, entry, _) in &plan {
            for words in describe(entry.info.rights) {
                self.progress.step(&format!("{} may: {words}", entry.info.title));
            }
            if !change.is_wanted && change.old.is_none() {
                self.progress.step(&format!("{} is needed as well", entry.info.title));
            }
        }
        apply(&mut self.state, &plan, &self.keys, &self.progress)
    }

    fn install(&mut self, names: &[String]) -> Result<String, String> {
        let mut repositories = Vec::new();
        let mut wanted = Vec::new();
        for name in names {
            if name == SYSTEM {
                return Err(format!("Type luxe upgrade {SYSTEM} for a new version of Luxe OS"));
            }
            if name.ends_with(".luxe") || name.contains('/') {
                let repository = self.open_file(name)?;
                let info = &repository.index.entries[0].info;
                if info.kind == Kind::System {
                    let (entry, place) = (&repository.index.entries[0], &repository.place);
                    if info.version <= system_version() {
                        return Err(format!("Luxe OS {} is there already", system_version()));
                    }
                    return system::install(entry, place, &self.keys, &self.progress);
                }
                wanted.push(info.name.clone());
                repositories.push(repository);
            } else {
                wanted.push(name.clone());
            }
        }
        repositories.extend(packages::repositories());
        let indexes: Vec<Index> = repositories.iter().map(|r| r.index.clone()).collect();
        let installed = &self.state.installed;
        let plan = luxe_package::install(&indexes, installed, system_version(), &wanted)
            .map_err(|problem| problem.to_string())?;
        if plan.is_empty() {
            // Now somebody asked for it, so it stays.
            let mut packages = installed.packages.clone();
            let is_new = |p: &&mut Package| wanted.contains(&p.name) && !p.is_wanted;
            let mut count = 0;
            packages
                .iter_mut()
                .filter(is_new)
                .for_each(|p| (p.is_wanted, count) = (true, count + 1));
            if count > 0 {
                commit(&mut self.state, packages, &format!("Kept {}", wanted.join(", ")))?;
            }
            return Ok("That is installed already, in the newest version".into());
        }
        self.perform(plan, &repositories)
    }

    fn remove(&mut self, names: &[String]) -> Result<String, String> {
        if names.iter().any(|name| name == SYSTEM) {
            return Err("Luxe OS cannot be removed".into());
        }
        luxe_package::remove(&self.state.installed, names, needs).map_err(|p| p.to_string())?;
        let mut left = self.state.installed.clone();
        left.packages.retain(|package| !names.contains(&package.name));
        let title = |name: &String| {
            let info = self.state.installed.get(name).and_then(packages::info);
            info.map_or_else(|| name.clone(), |info| info.title)
        };
        let titles: Vec<String> = names.iter().map(title).collect();
        let text = format!("Removed {}", titles.join(", "));
        // What came along with it before is no longer needed, but the person
        // decides about that.
        let rest = luxe_package::unneeded(&left, needs);
        commit(&mut self.state, left.packages, &text)?;
        clean_up(&self.state);
        if rest.is_empty() {
            return Ok(text);
        }
        let rest: Vec<String> = rest.into_iter().map(|package| package.name).collect();
        Ok(format!("{text}. Nobody needs {} any more: luxe clean", rest.join(", ")))
    }

    /// Gets the indexes from the web. Returns what did not work.
    fn refresh(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for place in packages::places().iter().filter(|place| Repository::is_online(place)) {
            self.progress.step(&format!("Asking {}", place.split('/').nth(2).unwrap_or(place)));
            if let Err(problem) = self.refresh_one(place) {
                problems.push(problem);
            }
        }
        problems
    }

    fn refresh_one(&self, place: &str) -> Result<(), String> {
        let file = Source::new(place).read_all(INDEX, LONGEST_INDEX)?;
        let index = open_text(&file, &self.keys).and_then(Index::parse);
        let index =
            index.ok_or("the list of packages is not signed by anybody that Luxe OS trusts")?;
        // An old list could hide that there is an update.
        let known = Repository::load(place, &self.keys).map_or(0, |old| old.index.number);
        if index.number < known {
            return Err("the server sends an older list than before".into());
        }
        make_folder(INDEXES).map_err(on_disk)?;
        write_file(&Repository::index_path(place), &file).map_err(on_disk)?;
        self.get_icons(place, &index);
        Ok(())
    }

    /// Gets icons for the Luxe Store. Without them, it shows a box.
    fn get_icons(&self, place: &str, index: &Index) {
        let source = Source::new(place);
        for entry in &index.entries {
            let path = packages::icon_path(&entry.info);
            let is_there = entry.info.app.is_none() || files::info(&path).is_ok();
            if is_there || packages::icon(&entry.info, &packages::repositories()).is_some() {
                continue;
            }
            let read = |from, to| source.read(&entry.path, (from, to)).ok();
            if let Some(icon) = packages::unpack_icon(entry, read) {
                let _ = write_file(&path, icon);
            }
        }
        // Those of versions that are gone.
        let icons = files::list(INDEXES).unwrap_or_default();
        for (name, _) in icons.iter().filter(|(name, _)| name.ends_with(".qoi")) {
            let path = child(INDEXES, name);
            let mut entries = index.entries.iter();
            if !entries.any(|entry| packages::icon_path(&entry.info) == path) {
                let _ = files::remove(&path);
            }
        }
    }

    /// New versions of programs, and of the system.
    fn news(&self) -> (Plan, Vec<Repository>, Option<(Entry, String)>) {
        let repositories = packages::repositories();
        let indexes: Vec<Index> = repositories.iter().map(|r| r.index.clone()).collect();
        let version = system_version();
        let plan = luxe_package::upgrade(&indexes, &self.state.installed, version);
        let entries =
            repositories.iter().flat_map(|r| r.index.entries.iter().map(|e| (e, &r.place)));
        let system = entries
            .filter(|(entry, _)| entry.info.name == SYSTEM && entry.info.version > version)
            .max_by_key(|(entry, _)| entry.info.version)
            .map(|(entry, place)| (entry.clone(), place.clone()));
        (plan, repositories, system)
    }

    fn update(&self) -> Result<String, String> {
        let problems = self.refresh();
        let (plan, _, system) = self.news();
        let mut lines: Vec<String> =
            plan.iter().map(|change| format!("{} {}", change.name, change.version)).collect();
        if let Some((entry, _)) = &system {
            lines.push(format!("Luxe OS {}: luxe upgrade {SYSTEM}", entry.info.version));
        }
        if let Some(problem) = problems.first() {
            return Err(format!("Cannot look for new versions: {problem}"));
        }
        Ok(match lines.len() {
            0 => "Everything is up to date".into(),
            _ => format!("There is something new:\n{}", lines.join("\n")),
        })
    }

    fn upgrade(&mut self) -> Result<String, String> {
        let (plan, repositories, system) = self.news();
        let more = system.map_or(String::new(), |(entry, _)| {
            format!("\nThere is also Luxe OS {}: luxe upgrade {SYSTEM}", entry.info.version)
        });
        if plan.is_empty() {
            return Ok(format!("All programs are up to date{more}"));
        }
        self.perform(plan, &repositories).map(|text| text + &more)
    }

    fn upgrade_system(&self) -> Result<String, String> {
        match self.news().2 {
            Some((entry, place)) => system::install(&entry, &place, &self.keys, &self.progress),
            None => Ok(format!(
                "Luxe OS {} is the newest version that is known. luxe update looks for more",
                system_version()
            )),
        }
    }

    fn undo(&mut self) -> Result<String, String> {
        let Some(before) = self.state.before.clone() else {
            return Err("There is nothing to undo".into());
        };
        let is_gone = |p: &&Package| !is_intact(&folder(&p.name, p.version), &self.keys);
        if let Some(package) = before.packages.iter().find(is_gone) {
            let (name, version) = (&package.name, package.version);
            return Err(format!("{name} {version} is no longer on the disk"));
        }
        let text = match self.state.installed.change.strip_prefix("Undone: ") {
            Some(change) => change.into(),
            None => format!("Undone: {}", self.state.installed.change),
        };
        commit(&mut self.state, before.packages, &text)?;
        clean_up(&self.state);
        Ok(text)
    }

    fn set_right(&self, name: &str, right: &str, is_allowed: bool) -> Result<String, String> {
        let package = self.state.installed.get(name).and_then(packages::info);
        let info = package.ok_or_else(|| format!("{name} is not installed"))?;
        let mut asked = info.rights;
        let Some(true) = asked.get_mut(right) else {
            let names = Rights::NAMES.join(" or ");
            return Err(format!("{} does not ask for that. It could be {names}", info.title));
        };
        let old = packages::read_text(TAKEN).unwrap_or_default();
        let mut taken = Rights::taken(&old, name);
        if let Some(place) = taken.get_mut(right) {
            *place = !is_allowed;
        }
        write_file(TAKEN, Rights::take(&old, name, taken)).map_err(on_disk)?;
        let words = if is_allowed { "may use" } else { "may not use" };
        let text = format!("{} {words}: {right}", info.title);
        change::remember(&text);
        Ok(format!("{text}. That counts from its next start"))
    }

    fn clean(&mut self) -> Result<String, String> {
        let rest = luxe_package::unneeded(&self.state.installed, needs);
        let mut packages = self.state.installed.packages.clone();
        packages.retain(|package| !rest.contains(package));
        let names: Vec<String> = rest.into_iter().map(|package| package.name).collect();
        let text = match names.len() {
            0 => "Cleaned up".into(),
            _ => format!("Removed {}", names.join(", ")),
        };
        // Both lists are the same afterwards, so nothing old is needed.
        commit(&mut self.state, packages.clone(), &text)?;
        commit(&mut self.state, packages, "Cleaned up")?;
        let freed = clean_up(&self.state);
        Ok(format!("{text}. {} are free again", size(freed)))
    }

    fn repair(&mut self) -> Result<String, String> {
        self.progress.step("Checking Luxe OS");
        let system = system::check();
        let repositories = packages::repositories();
        let (mut fixed, mut broken) = (Vec::new(), Vec::new());
        for package in self.state.installed.packages.clone() {
            let target = folder(&package.name, package.version);
            if is_intact(&target, &self.keys) {
                continue;
            }
            self.progress.step(&format!("{} {} is damaged", package.name, package.version));
            let mut places = repositories
                .iter()
                .flat_map(|r| r.index.entries.iter().map(|entry| (entry, &r.place)));
            let found = places.find(|(entry, _)| {
                entry.info.name == package.name && entry.info.version == package.version
            });
            let result = found.map(|(entry, place)| {
                let source = Source::new(place);
                let head = change::get_head(&source, entry, &self.keys)?;
                self.progress.start(change::missing_bytes(&head, None));
                change::remove_folder(&target).map_err(on_disk)?;
                make_folder(&child(FOLDER, &package.name)).map_err(on_disk)?;
                make_folder(&target).map_err(on_disk)?;
                let what = (entry.path.as_str(), &head);
                change::get_files(&source, what, None, &target, &self.progress)
            });
            match result {
                Some(Ok(())) => fixed.push(package.name),
                Some(Err(problem)) => broken.push(format!("{}: {problem}", package.name)),
                None => broken.push(format!("{} is in no repository", package.name)),
            }
        }
        clean_up(&self.state);
        if !fixed.is_empty() {
            change::remember(&format!("Repaired {}", fixed.join(", ")));
        }
        system?;
        match (fixed.is_empty(), broken.is_empty()) {
            (_, false) => Err(format!("Cannot repair {}", broken.join(", "))),
            (true, true) => Ok("Everything is as it should be".into()),
            (false, true) => Ok(format!("Repaired {}", fixed.join(", "))),
        }
    }

    /// What the desktop starts once a day, if somebody wants that. The last line
    /// tells about it.
    fn automatic(&mut self) -> Result<String, String> {
        let wish = Updates::load();
        if wish == Updates::Nothing {
            return Ok(String::new());
        }
        // Without a connection there is nothing to tell.
        self.refresh();
        let (plan, repositories, system) = self.news();
        let is_welcome = |entry: &Entry| match wish {
            Updates::Everything => true,
            Updates::Security => entry.info.is_security,
            _ => false,
        };
        let (mut done, mut left) = (Vec::new(), Vec::new());
        let entry_of =
            |change: &Change| &repositories[change.source.0].index.entries[change.source.1];
        // New rights are something that only the person can agree to.
        let asks_for_more = |change: &Change| {
            let old = self.state.installed.get(&change.name).and_then(packages::info);
            let old = old.map_or(Rights::default(), |info| info.rights);
            entry_of(change).info.rights.without(old) != Rights::default()
        };
        let is_wanted: Vec<bool> =
            plan.iter().map(|c| is_welcome(entry_of(c)) && !asks_for_more(c)).collect();
        // Packages may need each other, so all of them or none.
        if !plan.is_empty() && is_wanted.iter().all(|&is| is) {
            done.push(self.perform(plan, &repositories)?);
        } else {
            left.extend(plan.iter().map(|c| format!("{} {}", entry_of(c).info.title, c.version)));
        }
        if let Some((entry, place)) = system {
            let is_ready = matches!(copies(Copies::Look), Ok((Other::Next, _)));
            if is_welcome(&entry) && !is_ready {
                done.push(system::install(&entry, &place, &self.keys, &self.progress)?);
            } else if !is_ready {
                left.push(format!("Luxe OS {}", entry.info.version));
            }
        }
        if !left.is_empty() {
            done.push(format!("New in the Luxe Store: {}", left.join(", ")));
        }
        Ok(done.join(". "))
    }
}
