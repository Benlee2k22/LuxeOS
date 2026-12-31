//! Installs, removes and goes back.
//!
//! New versions go into folders of their own. Only when all of them are complete
//! does the list of what is installed change, in one write. Whatever happens
//! before that changes nothing.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use luxe_package::{
    Change, Content, Entry, Head, INFO, Info, Installed, Key, Package, SIGNATURE, hash, unpack,
};
use luxe_programs::packages::{self, FOLDER, HISTORY, LISTS, OWN, State, folder};
use luxe_programs::settings::{make_folder, write_file};
use luxe_programs::{child, walk};
use luxe_sdk::{Error, files, system};

use crate::output::Progress;
use crate::source::Source;

/// Files between two others that are not worth a second connection.
const SMALL_GAP: u64 = 48 * 1024;

pub fn on_disk(e: Error) -> String {
    format!("The disk has a problem: {e}")
}

/// Removes a folder with everything in it.
pub fn remove_folder(path: &str) -> Result<(), Error> {
    if files::info(path) == Err(Error::NotFound) {
        return Ok(());
    }
    empty_folder(path)?;
    files::remove(path)
}

pub fn empty_folder(path: &str) -> Result<(), Error> {
    let mut all = Vec::new();
    walk(path, &mut |folder, name, _| {
        all.push(child(folder, name));
        Ok(())
    })?;
    // Contents come after their folders.
    all.iter().rev().try_for_each(|path| files::remove(path))
}

/// Gets the start of a package and compares it with the index.
pub fn get_head(source: &Source, entry: &Entry, keys: &[Key]) -> Result<Head, String> {
    let name = format!("{} {}", entry.info.name, entry.info.version);
    let file = source.read(&entry.path, (0, entry.head))?;
    let wrong = || format!("{name} is not what the repository promised, so it is not installed");
    let head = Head::open(&file, keys).filter(|head| head.length as u64 == entry.head);
    let head = head.ok_or_else(wrong)?;
    let ends = head.places().last().map_or(entry.head, |(at, content)| at + content.packed);
    let is_right = hash(&file) == entry.hash
        && ends == entry.length
        && head.info.without_files() == entry.info;
    if is_right { Ok(head) } else { Err(wrong()) }
}

/// Whether a folder holds a complete package, exactly as it was signed.
pub fn is_intact(folder: &str, keys: &[Key]) -> bool {
    let read = |name: &str| files::read(&child(folder, name)).ok();
    let (Some(text), Some(signature)) = (read(INFO), read(SIGNATURE)) else { return false };
    let Some(head) = Head::check(&text, &signature, keys) else { return false };
    head.info
        .files
        .iter()
        .all(|content| read(&content.path).is_some_and(|file| hash(&file) == content.hash))
}

/// Files that are there already, from an older version.
pub struct Old {
    folder: String,
    places: BTreeMap<[u8; 32], String>,
}

impl Old {
    pub fn new(folder: String, info: &Info) -> Self {
        let places = info.files.iter().map(|file| (file.hash, file.path.clone())).collect();
        Self { folder, places }
    }

    fn read(&self, content: &Content) -> Option<Vec<u8>> {
        let file = files::read(&child(&self.folder, self.places.get(&content.hash)?)).ok()?;
        (hash(&file) == content.hash).then_some(file)
    }

    fn has(&self, content: &Content) -> bool {
        self.places.contains_key(&content.hash)
    }
}

/// Bytes to get for a package.
pub fn missing_bytes(head: &Head, old: Option<&Old>) -> u64 {
    let is_new = |content: &&Content| old.is_none_or(|old| !old.has(content));
    head.info.files.iter().filter(is_new).map(|content| content.packed).sum()
}

fn save(folder: &str, path: &str, contents: &[u8]) -> Result<(), String> {
    for (at, _) in path.match_indices('/') {
        make_folder(&child(folder, &path[..at])).map_err(on_disk)?;
    }
    write_file(&child(folder, path), contents).map_err(on_disk)
}

/// Puts all files of a package into an empty folder. The description comes
/// last, so a folder with one is complete.
pub fn get_files(
    source: &Source,
    (path, head): (&str, &Head),
    old: Option<&Old>,
    folder: &str,
    progress: &Progress,
) -> Result<(), String> {
    // Neighbours come in one go.
    let mut runs: Vec<Vec<(u64, &Content)>> = Vec::new();
    let mut end = None;
    for (at, content) in head.places() {
        if let Some(file) = old.and_then(|old| old.read(content)) {
            save(folder, &content.path, &file)?;
            continue;
        }
        match runs.last_mut() {
            Some(run) if end.is_some_and(|end| at <= end + SMALL_GAP) => run.push((at, content)),
            _ => runs.push(Vec::from([(at, content)])),
        }
        end = Some(at + content.packed);
    }
    for run in runs {
        let (first, last) = (run[0].0, run[run.len() - 1]);
        let mut waiting = Vec::new();
        // The place of the first byte that waits.
        let mut place = first;
        let mut files = run.into_iter().peekable();
        let mut take = |waiting: &mut Vec<u8>| {
            while let Some(&(at, content)) = files.peek() {
                // Small files that are here already lie in between.
                let skipped = ((at - place) as usize).min(waiting.len());
                waiting.drain(..skipped);
                place += skipped as u64;
                if place < at || (waiting.len() as u64) < content.packed {
                    return Ok(());
                }
                let packed: Vec<u8> = waiting.drain(..content.packed as usize).collect();
                place += content.packed;
                let wrong = || format!("{} arrived damaged", content.path);
                save(folder, &content.path, &unpack(content, &packed).ok_or_else(wrong)?)?;
                files.next();
            }
            Ok::<_, String>(())
        };
        let end = last.0 + last.1.packed;
        source.read_part(path, (first, end), &mut |bytes| {
            waiting.extend_from_slice(bytes);
            progress.add(bytes.len() as u64);
            take(&mut waiting)
        })?;
        // Files without contents may be left.
        take(&mut waiting)?;
        if files.next().is_some() {
            return Err(format!("{path} is not complete"));
        }
    }
    save(folder, SIGNATURE, &head.signature)?;
    save(folder, INFO, head.text.as_bytes())
}

/// Adds a line to the history. Without one, everything else still works.
pub fn remember(text: &str) {
    let old = packages::read_text(HISTORY).unwrap_or_default();
    let start = old.lines().count().saturating_sub(199);
    let mut new: String = old.lines().skip(start).map(|line| format!("{line}\n")).collect();
    new += &format!("{}\t{text}\n", system::date().to_seconds());
    let _ = write_file(HISTORY, new);
}

/// Makes a new list the current one. The one before stays as the way back.
pub fn commit(state: &mut State, packages: Vec<Package>, change: &str) -> Result<(), String> {
    let new = Installed {
        number: state.installed.number + 1,
        date: system::date().to_seconds(),
        change: change.into(),
        packages,
    };
    let place = 1 - state.place;
    write_file(LISTS[place], new.write()).map_err(on_disk)?;
    state.before = Some(core::mem::replace(&mut state.installed, new));
    state.place = place;
    remember(change);
    Ok(())
}

/// Deletes versions that neither list needs, and the settings of packages that
/// are in none. What cannot be deleted now is deleted the next time.
pub fn clean_up(state: &State) -> u64 {
    let lists = [Some(&state.installed), state.before.as_ref()];
    let needed: Vec<&Package> = lists.into_iter().flatten().flat_map(|l| &l.packages).collect();
    let mut freed = 0;
    let folders = |path: &str| {
        let items = files::list(path).unwrap_or_default();
        items.into_iter().filter(|(_, info)| info.is_folder()).map(|(name, _)| name)
    };
    let bytes = |path: &str| {
        let mut all = 0;
        let _ = walk(path, &mut |_, _, info| {
            all += if info.is_folder() { 0 } else { info.size };
            Ok(())
        });
        all
    };
    for name in folders(FOLDER).filter(|name| name != "indexes") {
        let path = child(FOLDER, &name);
        for version in folders(&path) {
            let is_needed = |p: &&&Package| p.name == name && p.version.to_string() == version;
            if needed.iter().find(is_needed).is_none() {
                let path = child(&path, &version);
                let size = bytes(&path);
                freed += remove_folder(&path).map_or(0, |()| size);
            }
        }
        if !needed.iter().any(|package| package.name == name) {
            let _ = files::remove(&path);
        }
    }
    for name in folders(OWN) {
        if !needed.iter().any(|package| package.name == name) {
            let _ = remove_folder(&child(OWN, &name));
        }
    }
    freed
}

/// Installs everything in a plan, or nothing.
pub fn apply(
    state: &mut State,
    plan: &[(Change, Entry, String)],
    keys: &[Key],
    progress: &Progress,
) -> Result<String, String> {
    let mut work = Vec::new();
    for (change, entry, place) in plan {
        let target = folder(&change.name, change.version);
        // It may still be there from before.
        if is_intact(&target, keys) {
            continue;
        }
        let source = Source::new(place);
        let head = get_head(&source, entry, keys)?;
        let old = change.old.and_then(|version| {
            let folder = folder(&change.name, version);
            let info = packages::info_in(&folder)?;
            Some(Old::new(folder, &info))
        });
        work.push((source, entry, head, old, target));
    }
    let needed: u64 = work.iter().map(|(_, entry, ..)| entry.size).sum();
    let usage = system::report(system::Report::Usage).unwrap_or_default();
    let free = usage.lines().find_map(|line| line.strip_prefix("files free\t")?.parse().ok());
    // Folders and unused ends of clusters need some room as well.
    if free.is_some_and(|free: u64| free < needed + needed / 10 + (1 << 20)) {
        let size = luxe_programs::size(needed);
        return Err(format!("There is not enough space on the disk. It takes {size}"));
    }
    progress.start(work.iter().map(|(_, _, head, old, _)| missing_bytes(head, old.as_ref())).sum());
    for (source, entry, head, old, target) in &work {
        progress.step(&format!("Getting {} {}", entry.info.title, entry.info.version));
        remove_folder(target).map_err(on_disk)?;
        let parent = target.rsplit_once('/').map_or("", |(parent, _)| parent);
        [FOLDER, parent, target].iter().try_for_each(|path| make_folder(path)).map_err(on_disk)?;
        let result = get_files(source, (&entry.path, head), old.as_ref(), target, progress);
        if let Err(problem) = result {
            let _ = remove_folder(target);
            return Err(format!("Cannot get {}: {problem}", entry.info.title));
        }
    }

    let mut packages = state.installed.packages.clone();
    let mut words = Vec::new();
    for (change, entry, _) in plan {
        let new = Package {
            name: change.name.clone(),
            version: change.version,
            is_wanted: change.is_wanted,
        };
        let own = child(OWN, &change.name);
        [OWN, &own].iter().try_for_each(|path| make_folder(path)).map_err(on_disk)?;
        match packages.iter_mut().find(|package| package.name == change.name) {
            Some(package) => *package = new,
            None => packages.push(new),
        }
        if change.is_wanted || plan.len() == 1 {
            words.push(format!("{} {}", entry.info.title, change.version));
        }
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    let verb = if plan.iter().all(|(c, ..)| c.old.is_some()) { "Updated" } else { "Installed" };
    let text = format!("{verb} {}", words.join(", "));
    commit(state, packages, &text)?;
    clean_up(state);
    Ok(text)
}
