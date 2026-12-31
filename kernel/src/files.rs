//! Files and folders.
//!
//! All paths start at `/`, which is the data partition. `/system` shows the
//! part of the boot partition that belongs to Luxe OS, and nobody can change it.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use luxe_abi::{Date, Error, Info, Kind};
use luxe_block::{BlockDevice, Cache, DiskError, Partition, gpt};
use luxe_fat32::{NodeId, Timestamp, Volume};

use crate::arch::rtc;
use crate::drivers::{self, Disk};
use crate::mutex::{Mutex, MutexGuard};
use crate::sync::SpinLock;
use crate::{kinfo, kwarn, memory, timer};

type Result<T> = core::result::Result<T, Error>;

/// The folder of the boot partition that appears as `/system`.
const SYSTEM_FOLDER: &str = "luxe";
const SYSTEM: &str = "system";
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
    volume: Mutex<AnyVolume>,
    /// The folder of the volume where the mount starts.
    base: &'static str,
    writable: bool,
}

struct Mounts {
    data: Option<Arc<Mount>>,
    system: Option<Arc<Mount>>,
}

static MOUNTS: SpinLock<Mounts> = SpinLock::new(Mounts { data: None, system: None });

/// Seconds from 1970 to the start of the kernel, in local time.
static STARTED: AtomicU64 = AtomicU64::new(0);

pub fn seconds_now() -> u64 {
    STARTED.load(Ordering::Relaxed) + timer::now() / 1_000_000
}

/// Sets the clock. The clock on the mainboard stays as it is, because other
/// systems may use it as well.
pub fn set_clock(seconds: u64) -> Result<()> {
    // From 2020 to 2107, the last year that FAT32 knows.
    if !(1_577_836_800..4_354_819_200).contains(&seconds) {
        return Err(Error::BadValue);
    }
    STARTED.store(seconds - timer::now() / 1_000_000, Ordering::Relaxed);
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
    let is_system = first.eq_ignore_ascii_case(SYSTEM);
    let mounts = MOUNTS.lock();
    let mount = if is_system { mounts.system.clone() } else { mounts.data.clone() };
    drop(mounts);
    let mount = mount.ok_or(Error::NotFound)?;
    let inside = if is_system { format!("{}/{rest}", mount.base) } else { path };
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
    if mount.writable && inside == "/" {
        // Whatever has this name on the data partition cannot be reached.
        items.retain(|(name, _)| !name.eq_ignore_ascii_case(SYSTEM));
        items.push((SYSTEM.into(), Info { size: 0, modified: seconds_now(), kind: Kind::Folder }));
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
        // One of them is always the system.
        return Err(Error::ReadOnly);
    }
    change(&mount, |volume| volume.rename(&from, &to))
}

/// Finishes all changes and lets nobody start new ones. For the last moments
/// before the computer turns off.
pub fn close_for_good() {
    let Some(mount) = MOUNTS.lock().data.clone() else { return };
    let mut volume = mount.volume();
    if let Err(e) = volume.flush() {
        kwarn!("files: {e:?}");
    }
    // The volume stays locked.
    core::mem::forget(volume);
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
/// Only the partition made for the files of Luxe OS is ever written to.
pub fn start(disks: Vec<Disk>) -> core::result::Result<(), &'static str> {
    match rtc::read() {
        Some(date) => {
            kinfo!("clock: {date}");
            STARTED.store(date.to_seconds() - timer::now() / 1_000_000, Ordering::Relaxed);
        }
        None => kwarn!("the clock of this computer is not set"),
    }

    // A sixteenth of the memory, within reason.
    let cache = (memory::usage().free / 16).clamp(1 << 20, 32 << 20) as usize;
    let mut system = None;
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
        let mount = |kind, base, writable| {
            let entry = partitions.iter().find(|entry| entry.kind == kind)?;
            let partition = Partition::new(shared.clone(), entry.start, entry.sectors)?;
            match Volume::mount(partition) {
                Ok(volume) => Some(Mount { volume: Mutex::new(volume), base, writable }),
                Err(e) => {
                    kwarn!("partition {}: {e:?}", entry.name);
                    None
                }
            }
        };
        let boot = mount(gpt::EFI_SYSTEM, SYSTEM_FOLDER, false).filter(|boot| {
            let mut volume = boot.volume();
            let folder = volume.open(SYSTEM_FOLDER, false);
            folder.map(|node| volume.close(node)).is_ok()
        });
        if let Some(data) = mount(gpt::LUXE_DATA, "", true) {
            *MOUNTS.lock() = Mounts { data: Some(Arc::new(data)), system: boot.map(Arc::new) };
            return Ok(());
        }
        system = system.or(boot);
    }
    let found_system = system.is_some();
    MOUNTS.lock().system = system.map(Arc::new);
    Err(if found_system { "There is no partition for files" } else { "Luxe OS is on no disk" })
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
