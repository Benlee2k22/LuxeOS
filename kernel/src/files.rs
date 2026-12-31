//! Files and folders.
//!
//! All paths start at `/`, which is the data partition. `/system` shows the
//! running copy of Luxe OS on the boot partition, and nobody can change it.
//! `/update` is the other copy, which updates replace.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use luxe_abi::{self as abi, Date, Error, Info, Kind};
use luxe_block::{BlockDevice, Cache, DiskError, Partition, gpt, mbr};
use luxe_boot_protocol::choice::{self, Choice, Other};
use luxe_fat32::{NodeId, Timestamp, Volume};

use crate::arch::rtc;
use crate::drivers::{self, Disk};
use crate::mutex::{Mutex, MutexGuard};
use crate::sync::SpinLock;
use crate::{kinfo, kwarn, memory, timer, watchdog};

type Result<T> = core::result::Result<T, Error>;

const SYSTEM: &str = "system";
const UPDATE: &str = "update";
/// A USB stick that somebody has plugged in.
const GUEST: &str = "usb";
/// Everything in here is deleted at start-up.
const TEMPORARY: &str = "/temporary";

type AnyDevice = Box<dyn BlockDevice + Send>;

/// Lets the partitions of a disk share the disk and its cache.
#[derive(Clone)]
struct SharedDisk(Arc<Mutex<Cache<AnyDevice>>>);

impl BlockDevice for SharedDisk {
    fn sectors(&self) -> u64 {
        self.0.lock().sectors()
    }
    fn read(&mut self, first: u64, into: &mut [u8]) -> core::result::Result<(), DiskError> {
        self.0.lock().read(first, into)
    }
    fn write(&mut self, first: u64, from: &[u8]) -> core::result::Result<(), DiskError> {
        self.0.lock().write(first, from)
    }
    fn flush(&mut self) -> core::result::Result<(), DiskError> {
        self.0.lock().flush()
    }
}

type AnyVolume = Volume<Partition<SharedDisk>>;

struct Mount {
    /// `/system` and `/update` are on the same one.
    volume: Arc<Mutex<AnyVolume>>,
    /// The folder of the volume where the mount starts.
    base: &'static str,
    writable: bool,
}

/// A stick with files of somebody else.
pub struct Guest {
    pub disk: Disk,
    /// Set as soon as the stick is pulled out.
    pub is_gone: Arc<AtomicBool>,
}

struct MountedGuest {
    mount: Arc<Mount>,
    is_gone: Arc<AtomicBool>,
}

struct Mounts {
    data: Option<Arc<Mount>>,
    system: Option<Arc<Mount>>,
    update: Option<Arc<Mount>>,
    guest: Option<MountedGuest>,
}

static MOUNTS: SpinLock<Mounts> =
    SpinLock::new(Mounts { data: None, system: None, update: None, guest: None });

/// The copy of the system that runs.
static COPY: AtomicUsize = AtomicUsize::new(0);

/// Seconds from 1970 to the start of the kernel, in local time.
static STARTED: AtomicU64 = AtomicU64::new(0);

pub fn seconds_now() -> u64 {
    STARTED.load(Ordering::Relaxed) + timer::now() / 1_000_000
}

/// Sets the clock, also the one on the mainboard if that is wrong.
pub fn set_clock(seconds: u64) -> Result<()> {
    // From 2020 to 2107, the last year that FAT32 knows.
    if !(1_577_836_800..4_354_819_200).contains(&seconds) {
        return Err(Error::BadValue);
    }
    STARTED.store(seconds - timer::now() / 1_000_000, Ordering::Relaxed);
    let is_wrong = rtc::read().is_none_or(|date| date.to_seconds().abs_diff(seconds) > 2);
    if is_wrong {
        rtc::write(Date::from_seconds(seconds));
        kinfo!("clock: the one on the mainboard is set to {}", Date::from_seconds(seconds));
    }
    Ok(())
}

/// Turns the errors of the filesystem into those that programs know.
fn explain(error: luxe_fat32::Error) -> Error {
    use luxe_fat32::Error as E;
    match error {
        E::Disk(_) | E::NotFat32 | E::Damaged => {
            kwarn!("files: {error:?}");
            Error::DiskProblem
        }
        E::NotFound => Error::NotFound,
        E::AlreadyExists => Error::AlreadyExists,
        E::NotAFolder | E::NotAFile => Error::WrongKind,
        E::NotEmpty => Error::NotEmpty,
        E::NoSpace => Error::NoSpace,
        E::TooLarge => Error::TooLarge,
        E::BadName => Error::BadName,
        E::InUse => Error::InUse,
    }
}

impl Mount {
    fn volume(&self) -> MutexGuard<'_, AnyVolume> {
        let mut volume = self.volume.lock();
        let d = Date::from_seconds(seconds_now());
        volume.set_time(Timestamp::new(d.year, d.month, d.day, d.hour, d.minute, d.second));
        volume
    }

    /// The volume, if it may be changed.
    fn writable(&self) -> Result<MutexGuard<'_, AnyVolume>> {
        if self.writable { Ok(self.volume()) } else { Err(Error::ReadOnly) }
    }
}

/// Removes `.`, `..` and extra separators. The result starts with `/`.
pub fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => _ = parts.pop(),
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

/// Finds the mount for a path and the path on its volume.
fn resolve(path: &str) -> Result<(Arc<Mount>, String)> {
    let path = normalize(path);
    let (first, rest) = path[1..].split_once('/').unwrap_or((&path[1..], ""));
    let mounts = MOUNTS.lock();
    let (mount, is_part) = match first {
        first if first.eq_ignore_ascii_case(SYSTEM) => (mounts.system.clone(), true),
        first if first.eq_ignore_ascii_case(UPDATE) => (mounts.update.clone(), true),
        first if first.eq_ignore_ascii_case(GUEST) => {
            (mounts.guest.as_ref().map(|guest| guest.mount.clone()), true)
        }
        _ => (mounts.data.clone(), false),
    };
    drop(mounts);
    let mount = mount.ok_or(Error::NotFound)?;
    let inside = if is_part { format!("{}/{rest}", mount.base) } else { path };
    Ok((mount, inside))
}

/// An open file. It closes when nobody uses it any more.
pub struct File {
    mount: Arc<Mount>,
    node: NodeId,
    changed: AtomicBool,
}

impl File {
    pub fn read(&self, offset: u64, into: &mut [u8]) -> Result<usize> {
        self.mount.volume().read(self.node, offset, into).map_err(explain)
    }

    pub fn write(&self, offset: u64, from: &[u8]) -> Result<()> {
        self.changed.store(true, Ordering::Relaxed);
        self.mount.writable()?.write(self.node, offset, from).map_err(explain)
    }

    pub fn set_size(&self, size: u64) -> Result<()> {
        self.changed.store(true, Ordering::Relaxed);
        self.mount.writable()?.set_size(self.node, size).map_err(explain)
    }

    pub fn info(&self) -> Result<Info> {
        self.mount.volume().info(self.node).map(convert).map_err(explain)
    }

    /// Returns when all changes would survive a power cut.
    pub fn flush(&self) -> Result<()> {
        if self.changed.swap(false, Ordering::Relaxed) {
            self.mount.volume().flush().map_err(explain)?;
        }
        Ok(())
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // Whoever cares about errors has called `flush` before.
        let _ = self.flush();
        self.mount.volume().close(self.node);
    }
}

fn convert(info: luxe_fat32::Info) -> Info {
    let (year, month, day, hour, minute, second) = info.modified.parts();
    let modified = Date { year, month, day, hour, minute, second }.to_seconds();
    Info { size: info.size, modified, kind: if info.folder { Kind::Folder } else { Kind::File } }
}

/// What a path leads to.
pub enum Opened {
    File(File),
    /// The contents of a folder at this moment.
    Folder(Vec<(String, Info)>),
}

pub fn open(path: &str, create: bool) -> Result<Opened> {
    let (mount, inside) = resolve(path)?;
    if create && !mount.writable {
        return Err(Error::ReadOnly);
    }
    let mut volume = mount.volume();
    let node = volume.open(&inside, create).map_err(explain)?;
    let is_folder = volume.info(node).map_err(explain)?.folder;
    if !is_folder {
        drop(volume);
        return Ok(Opened::File(File { mount, node, changed: AtomicBool::new(create) }));
    }
    let items = volume.list(node);
    volume.close(node);
    let items = items.map_err(explain)?;
    let mut items: Vec<_> = items.into_iter().map(|i| (i.name, convert(i.info))).collect();
    if normalize(path) == "/" {
        // Whatever has these names on the data partition cannot be reached. The
        // other copy concerns nobody but the package manager.
        let hidden = [SYSTEM, UPDATE, GUEST];
        items.retain(|(name, _)| !hidden.iter().any(|hidden| name.eq_ignore_ascii_case(hidden)));
        let has_guest = MOUNTS.lock().guest.is_some();
        let folder = Info { size: 0, modified: seconds_now(), kind: Kind::Folder };
        items.push((SYSTEM.into(), folder));
        if has_guest {
            items.push((GUEST.into(), folder));
        }
    }
    Ok(Opened::Folder(items))
}

pub fn open_file(path: &str, create: bool) -> Result<File> {
    match open(path, create)? {
        Opened::File(file) => Ok(file),
        Opened::Folder(_) => Err(Error::WrongKind),
    }
}

/// Reads a whole file. Refuses more than `limit` bytes.
pub fn read(path: &str, limit: u64) -> Result<Vec<u8>> {
    let file = open_file(path, false)?;
    let size = file.info()?.size;
    if size > limit {
        return Err(Error::TooLarge);
    }
    let mut data = buffer(size as usize)?;
    let read = file.read(0, &mut data)?;
    data.truncate(read);
    Ok(data)
}

/// Memory for file contents. Running out of it is an error, not a crash.
pub fn buffer(size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size).map_err(|_| Error::OutOfMemory)?;
    data.resize(size, 0);
    Ok(data)
}

/// Makes one change to a volume and waits until it is safe.
fn change(
    mount: &Mount,
    action: impl FnOnce(&mut AnyVolume) -> luxe_fat32::Result<()>,
) -> Result<()> {
    let mut volume = mount.writable()?;
    action(&mut volume).and_then(|()| volume.flush()).map_err(explain)
}

pub fn create_folder(path: &str) -> Result<()> {
    let (mount, inside) = resolve(path)?;
    change(&mount, |volume| volume.create_folder(&inside))
}

/// Removes a file or an empty folder.
pub fn remove(path: &str) -> Result<()> {
    let (mount, inside) = resolve(path)?;
    change(&mount, |volume| volume.remove(&inside))
}

pub fn rename(from: &str, to: &str) -> Result<()> {
    let (mount, from) = resolve(from)?;
    let (target, to) = resolve(to)?;
    if !Arc::ptr_eq(&mount, &target) {
        // One of them is always a copy of the system.
        return Err(Error::ReadOnly);
    }
    change(&mount, |volume| volume.rename(&from, &to))
}

/// Finishes all changes and lets nobody start new ones. For the last moments
/// before the computer turns off.
pub fn close_for_good() {
    let mounts = {
        let mounts = MOUNTS.lock();
        [mounts.data.clone(), mounts.update.clone()]
    };
    for mount in mounts.iter().flatten() {
        let mut volume = mount.volume();
        if let Err(e) = volume.flush() {
            kwarn!("files: {e:?}");
        }
        // The volume stays locked.
        core::mem::forget(volume);
    }
}

/// Changes which copy of the system starts, and returns the state from before as
/// `abi::COPIES` describes it.
pub fn copies(action: u64) -> Result<u64> {
    let running = COPY.load(Ordering::Relaxed);
    let update = MOUNTS.lock().update.clone().ok_or(Error::NotFound)?;
    let mut volume = update.writable()?;
    let mut read = |path| {
        let node = volume.open(path, false).ok()?;
        let mut data = [0; choice::SIZE];
        let length = volume.read(node, 0, &mut data);
        volume.close(node);
        Choice::parse(&data[..length.ok()?])
    };
    let (now, place) = Choice::newest(choice::FILES.map(&mut read));
    let is_trial = running != now.normal;
    let new = match action {
        abi::COPIES_LOOK => None,
        // With this, the failure of the other copy counts as noticed.
        abi::COPIES_KEEP if now.other == Other::Failed => Some(now.with(Other::Unfinished)),
        abi::COPIES_KEEP => now.keep(running),
        // The old copy is the way back until the new one is kept.
        _ if is_trial => return Err(Error::InUse),
        abi::COPIES_CHANGE => {
            let lost = volume.free_lost().map_err(explain)?;
            if lost > 0 {
                kinfo!("files: {lost} lost pieces of the boot partition are free again");
            }
            Some(now.with(Other::Unfinished))
        }
        abi::COPIES_NEXT => Some(now.with(Other::Next(choice::TRIES))),
        abi::COPIES_STAY if matches!(now.other, Other::Next(_)) => Some(now.with(Other::Ready)),
        abi::COPIES_STAY => None,
        _ => return Err(Error::BadValue),
    };
    if action == abi::COPIES_KEEP {
        watchdog::stop();
    }
    if let Some(new) = new {
        // First everything else, so that the choice never leads to half a copy.
        volume.flush().map_err(explain)?;
        let node = volume.open(choice::FILES[place], true).map_err(explain)?;
        let result = volume.write(node, 0, &new.write());
        volume.close(node);
        result.and_then(|()| volume.flush()).map_err(explain)?;
        kinfo!("files: {new:?}");
    }
    let other = match now.other {
        Other::Unfinished => abi::OTHER_UNFINISHED,
        Other::Ready => abi::OTHER_READY,
        Other::Next(_) => abi::OTHER_NEXT,
        Other::Failed => abi::OTHER_FAILED,
    };
    Ok(other + if running == now.normal { 0 } else { abi::ON_TRIAL })
}

pub struct Space {
    pub free: u64,
    pub total: u64,
}

pub fn space() -> Option<Space> {
    let mount = MOUNTS.lock().data.clone()?;
    let volume = mount.volume();
    Some(Space { free: volume.free_bytes(), total: volume.total_bytes() })
}

/// Finds the disk with Luxe OS and makes its files available. Returns what is
/// wrong otherwise.
///
/// Only the two partitions of Luxe OS are ever written to, and on the boot
/// partition only the copy of the system that is not running. `copy` is the one
/// that is.
pub fn start(disks: Vec<Disk>, copy: usize) -> core::result::Result<(), &'static str> {
    match rtc::read() {
        Some(date) => {
            kinfo!("clock: {date}");
            STARTED.store(date.to_seconds() - timer::now() / 1_000_000, Ordering::Relaxed);
        }
        None => kwarn!("the clock of this computer is not set"),
    }

    let copy = copy.min(1);
    COPY.store(copy, Ordering::Relaxed);
    // A sixteenth of the memory, within reason.
    let cache = (memory::usage().free / 16).clamp(1 << 20, 32 << 20) as usize;
    let mut found_system = false;
    for disk in disks {
        let mut shared =
            SharedDisk(Arc::new(Mutex::new(Cache::new(drivers::counted(disk.device), cache))));
        let partitions = match gpt::read(&mut shared) {
            Ok(Some(partitions)) => partitions,
            Ok(None) => continue,
            Err(e) => {
                kwarn!("{} disk: {e:?}", disk.kind);
                continue;
            }
        };
        let mount = |kind| {
            let entry = partitions.iter().find(|entry| entry.kind == kind)?;
            let partition = Partition::new(shared.clone(), entry.start, entry.sectors)?;
            match Volume::mount(partition) {
                Ok(volume) => Some(Arc::new(Mutex::new(volume))),
                Err(e) => {
                    kwarn!("partition {}: {e:?}", entry.name);
                    None
                }
            }
        };
        let boot = mount(gpt::EFI_SYSTEM).filter(|boot| {
            let mut volume = boot.lock();
            let folder = volume.open(choice::FOLDERS[copy], false);
            folder.map(|node| volume.close(node)).is_ok()
        });
        let part = |volume: &Arc<Mutex<AnyVolume>>, base, writable| {
            Some(Arc::new(Mount { volume: volume.clone(), base, writable }))
        };
        let system = boot.as_ref().and_then(|boot| part(boot, choice::FOLDERS[copy], false));
        let update = boot.as_ref().and_then(|boot| part(boot, choice::FOLDERS[1 - copy], true));
        if let Some(data) = mount(gpt::LUXE_DATA) {
            let data = part(&data, "", true);
            *MOUNTS.lock() = Mounts { data, system, update, guest: None };
            return Ok(());
        }
        // Without a place for files, at least the programs work.
        found_system |= system.is_some();
        let mut mounts = MOUNTS.lock();
        if mounts.system.is_none() {
            mounts.system = system;
        }
    }
    Err(if found_system { "There is no partition for files" } else { "Luxe OS is on no disk" })
}

/// Whether a disk has a place for the files of Luxe OS.
pub fn is_ours(disk: &mut Disk) -> bool {
    let table = gpt::read(&mut disk.device).ok().flatten();
    table.is_some_and(|entries| entries.iter().any(|entry| entry.kind == gpt::LUXE_DATA))
}

/// Shows the files of a USB stick in `/usb`, without ever changing them. Only the
/// first stick counts.
pub fn add_guest(Guest { disk, is_gone }: Guest) {
    let cache = 1 << 20;
    let mut shared =
        SharedDisk(Arc::new(Mutex::new(Cache::new(drivers::counted(disk.device), cache))));
    let all = shared.sectors();
    // A table of the new or old kind, or no table at all.
    let places = match gpt::read(&mut shared) {
        Ok(Some(entries)) => {
            let entries = entries.iter().filter(|entry| entry.kind == gpt::BASIC_DATA);
            entries.map(|entry| (entry.start, entry.sectors)).collect()
        }
        Ok(None) => mbr::fat32_partitions(&mut shared).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    for (start, sectors) in places.into_iter().chain([(0, all)]) {
        let Some(partition) = Partition::new(shared.clone(), start, sectors) else { continue };
        let Ok(volume) = Volume::mount(partition) else { continue };
        let volume = Arc::new(Mutex::new(volume));
        let mount = Arc::new(Mount { volume, base: "", writable: false });
        let new = MountedGuest { mount, is_gone: is_gone.clone() };
        let mut mounts = MOUNTS.lock();
        if mounts.guest.is_none() {
            mounts.guest = Some(new);
            drop(mounts);
            kinfo!("files: a USB stick shows its files in /usb");
        }
        // It may have been pulled out meanwhile.
        return remove_guests();
    }
    if is_gone.load(Ordering::Acquire) {
        return;
    }
    kwarn!("files: a USB stick has no FAT32, so its files cannot be read");
}

/// Forgets the files of a stick that was pulled out.
pub fn remove_guests() {
    // Dropping it takes time, so the lock must be open again.
    let old = MOUNTS.lock().guest.take_if(|guest| guest.is_gone.load(Ordering::Acquire));
    drop(old);
}

/// Deletes the files in the folder for temporary ones.
pub fn clear_temporary() -> Result<()> {
    match create_folder(TEMPORARY) {
        Ok(()) | Err(Error::AlreadyExists) => {}
        Err(e) => return Err(e),
    }
    remove_contents(TEMPORARY, 0)
}

fn remove_contents(folder: &str, depth: usize) -> Result<()> {
    // Deeper trees are more likely a damaged disk.
    if depth > 16 {
        return Err(Error::DiskProblem);
    }
    let Opened::Folder(items) = open(folder, false)? else { return Err(Error::WrongKind) };
    for (name, info) in items {
        let path = format!("{folder}/{name}");
        if info.kind == Kind::Folder {
            remove_contents(&path, depth + 1)?;
        }
        remove(&path)?;
    }
    Ok(())
}

/// Writes a file, reads it back from the disk and deletes it. Returns whether
/// everything matched and all space came back.
pub fn self_test() -> Result<bool> {
    const SIZE: usize = 300_000;
    let path = format!("{TEMPORARY}/self-test");
    let before = space().ok_or(Error::NotFound)?.free;
    let pattern: Vec<u8> = (0..SIZE as u32).map(|i| (i * 7 + (i >> 8)) as u8).collect();
    let start = timer::now();
    let file = open_file(&path, true)?;
    file.write(0, &pattern)?;
    file.flush()?;
    let written = timer::now();
    // New contents are not in the cache, so this comes from the disk.
    let mut data = vec![0; SIZE];
    let same = file.read(0, &mut data)? == SIZE && data == pattern;
    let read = timer::now();
    drop(file);
    remove(&path)?;
    kinfo!("disk: {} interrupts so far", drivers::interrupts());
    kinfo!("files: {SIZE} bytes written in {} us, read in {} us", written - start, read - written);
    Ok(same && space().is_some_and(|space| space.free == before))
}

/// Counts the starts from this disk in a file and returns the new number.
pub fn count_start() -> Result<u64> {
    match create_folder("/settings") {
        Ok(()) | Err(Error::AlreadyExists) => {}
        Err(e) => return Err(e),
    }
    let file = open_file("/settings/starts.txt", true)?;
    let mut text = [0; 20];
    let length = file.read(0, &mut text)?;
    let old = core::str::from_utf8(&text[..length]).ok().and_then(|t| t.trim().parse().ok());
    let number = old.unwrap_or(0u64).saturating_add(1);
    file.write(0, format!("{number}").as_bytes())?;
    file.flush()?;
    Ok(number)
}
