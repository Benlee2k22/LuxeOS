//! Programs: their address space, their threads and how they end.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use luxe_abi::{Error, Info, MEMORY_LIMIT, OPEN_LIMIT, PROGRAM_LIMIT};
use luxe_boot_protocol::elf::Elf;
use luxe_boot_protocol::{DIRECT_MAP_BASE, PAGE_SIZE};

use crate::arch::paging::{self, Kind};
use crate::arch::{interrupts, tlb};
use crate::channels::{Channel, Listener};
use crate::files::File;
use crate::firmware::FirmwareOwner;
use crate::memory::SharedMemory;
use crate::network::NetworkOwner;
use crate::rights::Owner;
use crate::sched::{self, Priority, Thread, Work};
use crate::screen::{ScreenMemory, ScreenOwner};
use crate::sound::SoundWriter;
use crate::streams::{PipeReader, PipeWriter, WaitList};
use crate::sync::SpinLock;
use crate::{kinfo, memory, power, timer};

/// Programs live between these addresses. The last pages of the lower half stay
/// empty, which `syscall::entry` relies on.
const USER_START: u64 = 0x1_0000;
pub const USER_END: u64 = 0x7fff_ffff_0000;
const STACK_SIZE: u64 = 1024 * 1024;
/// Where `MAP` starts looking for free addresses.
const MAP_START: u64 = 0x1000_0000_0000;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    Finished(i32),
    /// It broke a rule. The text says which.
    Fault(String),
    Stopped,
}

/// A range of addresses the program may use.
#[derive(Clone)]
struct Region {
    start: u64,
    end: u64,
    write: bool,
    execute: bool,
    /// Came from `MAP`, so `UNMAP` may remove it.
    removable: bool,
    backing: Backing,
}

/// Where the pages of a region come from.
#[derive(Clone)]
enum Backing {
    /// From the free memory, when they are first used.
    Own,
    /// All of them are there from the start. The reference keeps them.
    Shared(#[expect(dead_code)] Arc<SharedMemory>),
    /// Screen memory, which the kernel does not touch for programs.
    Screen,
}

/// The memory of one program.
///
/// Pages without contents are only allocated when the program first uses them.
struct AddressSpace {
    root: u64,
    regions: Vec<Region>,
    pages: u64,
}

impl AddressSpace {
    fn new() -> Option<Self> {
        let root = memory::allocate_table()?;
        // SAFETY: the page is new and zeroed.
        unsafe { paging::copy_kernel_half(root) };
        Some(Self { root, regions: Vec::new(), pages: 0 })
    }

    fn add(&mut self, region: Region) -> Result<(), Error> {
        let valid = region.start >= USER_START
            && region.start < region.end
            && region.end <= USER_END
            && self.regions.iter().all(|r| region.end <= r.start || r.end <= region.start);
        if !valid {
            return Err(Error::BadAddress);
        }
        self.regions.push(region);
        Ok(())
    }

    /// Bytes the program has reserved, whether used or not.
    fn reserved(&self) -> u64 {
        let own = |r: &&Region| matches!(r.backing, Backing::Own);
        self.regions.iter().filter(own).map(|r| r.end - r.start).sum()
    }

    /// Returns the physical page behind an address and allocates it if this is
    /// the first use. `write` asks for permission to write.
    fn page(&mut self, address: u64, write: bool) -> Result<u64, Error> {
        let region = self
            .regions
            .iter()
            .find(|r| (r.start..r.end).contains(&address))
            .filter(|r| r.write || !write)
            .ok_or(Error::BadAddress)?;
        let page = address & !(PAGE_SIZE - 1);
        // SAFETY: `&mut self` means that nothing else changes these tables.
        if let Some(frame) = unsafe { paging::translate(self.root, page) } {
            return Ok(frame);
        }
        if !matches!(region.backing, Backing::Own) {
            return Err(Error::BadAddress);
        }
        if self.pages * PAGE_SIZE >= MEMORY_LIMIT {
            return Err(Error::OutOfMemory);
        }
        // Tables and memory for programs must start without old contents.
        let frame = memory::allocate_table().ok_or(Error::OutOfMemory)?;
        let kind = Kind::Program { write: region.write, execute: region.execute };
        // SAFETY: the page is new, and the address has no mapping yet.
        if unsafe { paging::map(self.root, page, frame, kind, memory::allocate_table) }.is_none() {
            memory::free_frame(frame);
            return Err(Error::OutOfMemory);
        }
        self.pages += 1;
        Ok(frame)
    }

    /// Calls `action` with each piece of a range, as seen by the kernel.
    fn for_pieces(
        &mut self,
        address: u64,
        length: u64,
        write: bool,
        mut action: impl FnMut(*mut u8, usize),
    ) -> Result<(), Error> {
        let end = address.checked_add(length).ok_or(Error::BadAddress)?;
        let mut at = address;
        while at < end {
            let offset = at % PAGE_SIZE;
            let size = (PAGE_SIZE - offset).min(end - at);
            let is_screen =
                |r: &Region| matches!(r.backing, Backing::Screen) && (r.start..r.end).contains(&at);
            if self.regions.iter().any(is_screen) {
                return Err(Error::BadAddress);
            }
            let frame = self.page(at, write)?;
            action((DIRECT_MAP_BASE + frame + offset) as *mut u8, size as usize);
            at += size;
        }
        Ok(())
    }

    fn read(&mut self, address: u64, into: &mut [u8]) -> Result<(), Error> {
        let mut done = 0;
        self.for_pieces(address, into.len() as u64, false, |from, size| {
            for (offset, byte) in into[done..done + size].iter_mut().enumerate() {
                // SAFETY: the piece lies in one page of this program, which stays
                // allocated during the call. The program may change it at the
                // same time, so each byte is read once and without assumptions.
                *byte = unsafe { from.add(offset).read_volatile() };
            }
            done += size;
        })
    }

    fn write(&mut self, address: u64, from: &[u8]) -> Result<(), Error> {
        let mut done = 0;
        self.for_pieces(address, from.len() as u64, true, |to, size| {
            for (offset, &byte) in from[done..done + size].iter().enumerate() {
                // SAFETY: as in `read`, and the program may write to the page.
                unsafe { to.add(offset).write_volatile(byte) };
            }
            done += size;
        })
    }

    /// Fills memory that no thread uses yet, whatever its permissions.
    fn load(&mut self, address: u64, contents: &[u8]) -> Result<(), Error> {
        let mut done = 0;
        self.for_pieces(address, contents.len() as u64, false, |to, size| {
            // SAFETY: the piece lies in one page that only this space maps, and
            // the program has not started.
            unsafe { core::ptr::copy_nonoverlapping(contents[done..].as_ptr(), to, size) };
            done += size;
        })
    }

    fn map(&mut self, bytes: u64) -> Result<u64, Error> {
        if bytes == 0 {
            return Err(Error::BadValue);
        }
        if bytes > MEMORY_LIMIT || self.reserved() + bytes > MEMORY_LIMIT + STACK_SIZE {
            return Err(Error::OutOfMemory);
        }
        let size = bytes.next_multiple_of(PAGE_SIZE);
        self.add_block(size, Backing::Own)
    }

    /// Finds free addresses for a new region.
    fn add_block(&mut self, size: u64, backing: Backing) -> Result<u64, Error> {
        // Leave an empty page between blocks, so that overruns are caught.
        let start = self
            .regions
            .iter()
            .filter(|r| r.removable)
            .map(|r| r.end + PAGE_SIZE)
            .max()
            .unwrap_or(MAP_START);
        self.add(Region {
            start,
            end: start + size,
            write: true,
            execute: false,
            removable: true,
            backing,
        })?;
        Ok(start)
    }

    /// Maps pages that exist already.
    fn map_existing(
        &mut self,
        backing: Backing,
        kind: Kind,
        size: u64,
        page: impl Fn(u64) -> u64,
    ) -> Result<u64, Error> {
        let start = self.add_block(size, backing)?;
        for offset in (0..size).step_by(PAGE_SIZE as usize) {
            let (virt, phys) = (start + offset, page(offset / PAGE_SIZE));
            // SAFETY: the addresses are new, and the caller chose the pages for
            // this program.
            let mapped =
                unsafe { paging::map(self.root, virt, phys, kind, memory::allocate_table) };
            if mapped.is_none() {
                self.unmap(start)?;
                return Err(Error::OutOfMemory);
            }
        }
        Ok(start)
    }

    fn map_shared(&mut self, shared: Arc<SharedMemory>) -> Result<u64, Error> {
        let kind = Kind::Program { write: true, execute: false };
        let pages = shared.clone();
        self.map_existing(Backing::Shared(shared), kind, pages.size(), |index| {
            pages.pages()[index as usize]
        })
    }

    fn unmap(&mut self, address: u64) -> Result<(), Error> {
        let index = self
            .regions
            .iter()
            .position(|r| r.removable && r.start == address)
            .ok_or(Error::BadAddress)?;
        let region = self.regions.swap_remove(index);
        let pages = || (region.start..region.end).step_by(PAGE_SIZE as usize);
        // SAFETY: `&mut self` protects the tables. Other threads of the program
        // lose access with the flush, before any page is used again.
        unsafe {
            pages().for_each(|page| paging::unmap(self.root, page));
            tlb::flush_everywhere();
            for frame in pages().filter_map(|page| paging::take_unmapped(self.root, page)) {
                if matches!(region.backing, Backing::Own) {
                    memory::free_frame(frame);
                    self.pages -= 1;
                }
            }
        }
        Ok(())
    }
}

impl Drop for AddressSpace {
    fn drop(&mut self) {
        for region in self.regions.iter().filter(|r| !matches!(r.backing, Backing::Own)) {
            for page in (region.start..region.end).step_by(PAGE_SIZE as usize) {
                // SAFETY: as below, so no flush is needed.
                unsafe { paging::take_unmapped(self.root, page) };
            }
        }
        // SAFETY: the last thread is gone, and every processor leaves the tables
        // of a program before its thread is freed. All pages that are left were
        // allocated by `page` for this program alone.
        unsafe { paging::free_program_half(self.root, &mut memory::free_frame) };
        memory::free_frame(self.root);
    }
}

/// Something a program can read from, write to or ask about.
pub enum Item {
    File(File),
    /// The contents of a folder at the moment it was opened.
    Folder(Vec<(String, Info)>),
    Console,
    Reader(PipeReader),
    Writer(PipeWriter),
    /// Keeps what a program writes, for the kernel's own checks.
    Text(SpinLock<String>),
    Process(Arc<Process>),
    Shared(Arc<SharedMemory>),
    Listener(Listener),
    Channel(Channel),
    Screen(ScreenOwner),
    Network(NetworkOwner),
    Firmware(FirmwareOwner),
    Sound(SoundWriter),
}

pub struct Handle {
    pub item: Item,
    pub writable: bool,
    /// Where a file continues, for whoever does not name a place.
    pub position: AtomicU64,
}

impl Handle {
    pub fn new(item: Item, writable: bool) -> Arc<Self> {
        Arc::new(Self { item, writable, position: AtomicU64::new(0) })
    }
}

struct Handles {
    open: BTreeMap<u64, Arc<Handle>>,
    last: u64,
}

/// Everything a new program gets.
pub struct Launch<'a> {
    pub name: &'a str,
    pub file: &'a [u8],
    pub owner: Owner,
    pub arguments: &'a str,
    /// Input, output and errors.
    pub streams: [Arc<Handle>; 3],
    pub folder: String,
    /// Ctrl+C stops it.
    pub foreground: bool,
}

pub struct Process {
    pub id: u64,
    pub owner: Owner,
    pub name: String,
    /// The text that followed the name.
    pub arguments: String,
    pub foreground: bool,
    /// Where paths without a `/` at the start begin.
    folder: SpinLock<String>,
    root: u64,
    space: SpinLock<AddressSpace>,
    handles: SpinLock<Handles>,
    threads: AtomicUsize,
    /// Time stamp counts that its threads have run.
    ran: AtomicU64,
    /// All threads have ended and all files are closed.
    over: AtomicBool,
    /// Whoever waits for that.
    watchers: WaitList,
    /// The threads must end as soon as they are about to return to the program.
    stopping: AtomicBool,
    ending: SpinLock<Option<Ending>>,
    /// Weak, because threads hold their program. A thread can even end before it
    /// gets into this list.
    members: SpinLock<Vec<Weak<Thread>>>,
}

/// All programs. They stay alive through their threads, not through this.
static ALL: SpinLock<Vec<Weak<Process>>> = SpinLock::new(Vec::new());
/// The program that Ctrl+C never stops.
static SHELL: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum StartError {
    /// The file could not be read.
    File(Error),
    Damaged,
    OutOfMemory,
    TooMany,
}

/// The programs that have not ended.
pub fn all() -> Vec<Arc<Process>> {
    let listed: Vec<_> = ALL.lock().iter().filter_map(Weak::upgrade).collect();
    // Whatever is dropped here must be dropped without the lock.
    listed.into_iter().filter(|process| !process.over.load(Ordering::SeqCst)).collect()
}

pub fn set_shell(process: &Process) {
    SHELL.store(process.id, Ordering::SeqCst);
}

/// Stops what the shell is waiting for.
pub fn stop_foreground() {
    let shell = SHELL.load(Ordering::SeqCst);
    for process in all().iter().filter(|p| p.foreground && p.id != shell) {
        process.stop(Ending::Stopped);
    }
}

/// Stops all programs but one and waits for them, for two seconds at most.
pub fn stop_all_except(id: u64) {
    let limit = timer::now() + 2_000_000;
    loop {
        let others: Vec<_> = all().into_iter().filter(|p| p.id != id).collect();
        if others.is_empty() || timer::now() > limit {
            break;
        }
        others.iter().for_each(|process| process.stop(Ending::Stopped));
        sched::sleep(1000);
    }
}

impl Process {
    /// Loads a program and starts it.
    pub fn start(launch: Launch) -> Result<Arc<Self>, StartError> {
        let Launch { name, file, owner, arguments, streams, folder, foreground } = launch;
        if power::is_stopping() {
            return Err(StartError::TooMany);
        }
        {
            let mut all = ALL.lock();
            all.retain(|process| process.strong_count() > 0);
            if all.len() >= PROGRAM_LIMIT {
                return Err(StartError::TooMany);
            }
        }
        let elf = Elf::parse(file).map_err(|_| StartError::Damaged)?;
        let mut space = AddressSpace::new().ok_or(StartError::OutOfMemory)?;
        for segment in elf.segments() {
            let end = segment.address + segment.memory_size;
            space
                .add(Region {
                    start: segment.address,
                    end: end.next_multiple_of(PAGE_SIZE),
                    write: segment.writable,
                    execute: segment.executable,
                    removable: false,
                    backing: Backing::Own,
                })
                .map_err(|_| StartError::Damaged)?;
            space.load(segment.address, segment.data).map_err(|_| StartError::OutOfMemory)?;
        }
        let stack = Region {
            start: USER_END - STACK_SIZE,
            end: USER_END,
            write: true,
            execute: false,
            removable: false,
            backing: Backing::Own,
        };
        space.add(stack).map_err(|_| StartError::Damaged)?;

        let process = Arc::new(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            owner,
            name: name.into(),
            arguments: arguments.into(),
            root: space.root,
            space: SpinLock::new(space),
            foreground,
            folder: SpinLock::new(folder),
            handles: SpinLock::new(Handles {
                open: (0..).zip(streams).collect(),
                last: luxe_abi::ERRORS,
            }),
            ran: AtomicU64::new(0),
            watchers: WaitList::new(),
            threads: AtomicUsize::new(0),
            over: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            ending: SpinLock::new(None),
            members: SpinLock::new(Vec::new()),
        });
        // A call would have pushed a return address, which the code expects.
        Self::start_thread(&process, elf.entry, USER_END - 8, 0)
            .map_err(|_| StartError::OutOfMemory)?;
        ALL.lock().push(Arc::downgrade(&process));
        Ok(process)
    }

    /// Physical address of the top-level page table.
    pub fn root(&self) -> u64 {
        self.root
    }

    pub fn start_thread(
        process: &Arc<Self>,
        code: u64,
        stack: u64,
        value: u64,
    ) -> Result<u64, Error> {
        if !(USER_START..USER_END).contains(&code) || !(USER_START..USER_END).contains(&stack) {
            return Err(Error::BadAddress);
        }
        process.threads.fetch_add(1, Ordering::SeqCst);
        let owner = Some(process.clone());
        let work = Work::Program { code, stack, value };
        match sched::start(Priority::Normal, owner, work) {
            Some(thread) => {
                let id = thread.id;
                process.members.lock().push(Arc::downgrade(&thread));
                if process.is_stopping() {
                    // `stop` may have missed the new member.
                    sched::wake(&thread);
                }
                Ok(id)
            }
            None => {
                process.threads.fetch_sub(1, Ordering::SeqCst);
                Err(Error::OutOfMemory)
            }
        }
    }

    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// Ends the program. Its threads notice when they next leave the kernel.
    /// Only the first reason counts.
    pub fn stop(&self, reason: Ending) {
        self.ending.lock().get_or_insert(reason);
        self.stopping.store(true, Ordering::SeqCst);
        let members = core::mem::take(&mut *self.members.lock());
        for thread in members.iter().filter_map(Weak::upgrade) {
            sched::wake(&thread);
        }
    }

    /// How the program ended, or `None` while it still has threads or files.
    pub fn ending(&self) -> Option<Ending> {
        if !self.over.load(Ordering::SeqCst) {
            return None;
        }
        self.ending.lock().clone()
    }

    pub fn is_over(&self) -> bool {
        self.over.load(Ordering::SeqCst)
    }

    /// Whoever waits for the end of the program.
    pub fn watchers(&self) -> &WaitList {
        &self.watchers
    }

    /// Waits until the program is over.
    pub fn wait(&self) -> Result<Ending, Error> {
        self.watchers.wait_for(|| self.ending())
    }

    pub fn threads(&self) -> usize {
        self.threads.load(Ordering::Relaxed)
    }

    /// Bytes of memory in use.
    pub fn memory(&self) -> u64 {
        self.space.lock().pages * PAGE_SIZE
    }

    /// Microseconds of processor time.
    pub fn time(&self) -> u64 {
        timer::micros(self.ran.load(Ordering::Relaxed))
    }

    /// Adds time stamp counts that a thread has run.
    pub fn charge(&self, ticks: u64) {
        self.ran.fetch_add(ticks, Ordering::Relaxed);
    }

    pub fn folder(&self) -> String {
        self.folder.lock().clone()
    }

    pub fn set_folder(&self, path: String) {
        let old = core::mem::replace(&mut *self.folder.lock(), path);
        drop(old);
    }

    pub fn read(&self, address: u64, into: &mut [u8]) -> Result<(), Error> {
        self.space.lock().read(address, into)
    }

    pub fn write(&self, address: u64, from: &[u8]) -> Result<(), Error> {
        self.space.lock().write(address, from)
    }

    /// Keeps something open for the program and returns its number.
    pub fn add_handle(&self, handle: Arc<Handle>) -> Result<u64, Error> {
        let mut handles = self.handles.lock();
        if handles.open.len() >= OPEN_LIMIT {
            // Closing takes time, so it must happen after the lock opens again.
            drop(handles);
            return Err(Error::BadHandle);
        }
        handles.last += 1;
        let number = handles.last;
        handles.open.insert(number, handle);
        Ok(number)
    }

    pub fn handle(&self, number: u64) -> Result<Arc<Handle>, Error> {
        self.handles.lock().open.get(&number).cloned().ok_or(Error::BadHandle)
    }

    /// Takes a handle away from the program. It closes when the last call that
    /// uses it is over.
    pub fn remove_handle(&self, number: u64) -> Result<Arc<Handle>, Error> {
        self.handles.lock().open.remove(&number).ok_or(Error::BadHandle)
    }

    pub fn map(&self, bytes: u64) -> Result<u64, Error> {
        self.space.lock().map(bytes)
    }

    pub fn unmap(&self, address: u64) -> Result<(), Error> {
        self.space.lock().unmap(address)
    }

    pub fn map_shared(&self, shared: Arc<SharedMemory>) -> Result<u64, Error> {
        self.space.lock().map_shared(shared)
    }

    pub fn map_screen(&self, screen: &ScreenMemory) -> Result<u64, Error> {
        let size = screen.bytes.next_multiple_of(PAGE_SIZE);
        self.space.lock().map_existing(Backing::Screen, Kind::Screen, size, |index| {
            screen.physical + index * PAGE_SIZE
        })
    }

    /// Takes the screen memory away again.
    pub fn unmap_screen(&self) {
        let mut space = self.space.lock();
        let is_screen = |region: &&Region| matches!(region.backing, Backing::Screen);
        if let Some(start) = space.regions.iter().find(is_screen).map(|region| region.start) {
            let _ = space.unmap(start);
        }
    }
}

/// Ends the current thread of a program, and the program with its last one.
pub fn end_thread() -> ! {
    // The interrupt that led here is over, if there was one. Closing files
    // needs others.
    interrupts::enable();
    {
        let thread = sched::current();
        if let Some(process) = &thread.process {
            process.members.lock().retain(|member| member.as_ptr() != Arc::as_ptr(&thread));
            if process.threads.fetch_sub(1, Ordering::SeqCst) == 1 {
                let handles = core::mem::take(&mut process.handles.lock().open);
                drop(handles);
                process.ending.lock().get_or_insert(Ending::Finished(0));
                process.over.store(true, Ordering::SeqCst);
                let ending = process.ending();
                kinfo!("program {} ({}): {ending:?}", process.id, process.name);
                process.watchers.wake_all();
            }
        }
    }
    sched::end()
}

/// Called on every way back to a program.
pub fn end_if_stopped() {
    if sched::current().process.as_ref().is_some_and(|p| p.is_stopping()) {
        end_thread();
    }
}

/// Handles a page fault of a program. Returns whether it can continue.
///
/// Allowed accesses fault only once, when the page is first used. If the page
/// is there already, another thread of the program was faster.
pub fn provide_page(address: u64, write: bool, execute: bool) -> bool {
    let thread = sched::current();
    let Some(process) = &thread.process else { return false };
    let mut space = process.space.lock();
    if execute && !space.regions.iter().any(|r| r.execute && (r.start..r.end).contains(&address)) {
        return false;
    }
    match space.page(address, write) {
        Ok(_) => true,
        Err(Error::OutOfMemory) => {
            process.stop(Ending::Fault("out of memory".into()));
            // The way back to the program ends it.
            true
        }
        Err(_) => false,
    }
}

/// Ends the current program because it broke a rule.
pub fn end_with_fault(reason: &str) -> ! {
    if let Some(process) = &sched::current().process {
        process.stop(Ending::Fault(reason.into()));
    }
    end_thread()
}
