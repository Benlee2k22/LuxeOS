//! Drivers for storage devices and network cards.
//!
//! Each storage driver handles one request at a time and copies data through a buffer
//! of its own. The thread that waits for an answer sleeps until the device sends
//! an interrupt. If interrupts do not arrive, it still looks every millisecond.

mod ac97;
mod ahci;
pub mod graphics;
mod hda;
mod intel_gigabit;
mod intel_network;
pub mod lines;
mod nvme;
mod realtek;
pub mod usb;
mod virtio;
mod virtio_disk;
mod virtio_network;
pub mod vmmdev;
mod xhci;

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use luxe_abi::LONGEST_FRAME;
use luxe_block::{BlockDevice, DiskError};
use luxe_pci::{ConfigSpace, Device};

use crate::arch::pci::PciPorts;
use crate::arch::{interrupts, percpu};
use crate::memory;
use crate::sched::{self, Thread};
use crate::sync::SpinLock;
use crate::{kinfo, kwarn, timer};

pub struct Disk {
    pub kind: &'static str,
    pub device: Box<dyn BlockDevice + Send>,
}

/// Bytes that were read and written since the start.
static READ: AtomicU64 = AtomicU64::new(0);
static WRITTEN: AtomicU64 = AtomicU64::new(0);

pub fn transferred() -> (u64, u64) {
    (READ.load(Ordering::Relaxed), WRITTEN.load(Ordering::Relaxed))
}

struct Counted(Box<dyn BlockDevice + Send>);

/// The same disk, with everything counted that goes through it.
pub fn counted(device: Box<dyn BlockDevice + Send>) -> Box<dyn BlockDevice + Send> {
    Box::new(Counted(device))
}

impl BlockDevice for Counted {
    fn sectors(&self) -> u64 {
        self.0.sectors()
    }
    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<(), DiskError> {
        READ.fetch_add(into.len() as u64, Ordering::Relaxed);
        self.0.read(first, into)
    }
    fn write(&mut self, first: u64, from: &[u8]) -> Result<(), DiskError> {
        WRITTEN.fetch_add(from.len() as u64, Ordering::Relaxed);
        self.0.write(first, from)
    }
    fn flush(&mut self) -> Result<(), DiskError> {
        self.0.flush()
    }
}

/// Starts the driver for the mouse of a virtual machine, if there is one that
/// knows positions. Returns its name.
pub fn find_mouse(devices: &[Device]) -> Option<&'static str> {
    let device = devices.iter().find(|d| (d.vendor, d.id) == (0x80ee, 0xcafe))?;
    match vmmdev::start(device) {
        Ok(()) => Some("VirtualBox"),
        Err(problem) => {
            kwarn!("mouse of VirtualBox: {problem}");
            None
        }
    }
}

/// Starts the driver of every storage device. Returns the disks.
pub fn find_disks(devices: &[Device]) -> Vec<Disk> {
    let mut disks = Vec::new();
    for device in devices {
        let found =
            match (device.vendor, device.id, device.class, device.subclass, device.interface) {
                (0x1af4, 0x1001 | 0x1042, ..) => virtio_disk::start(device, &mut disks),
                (_, _, 0x01, 0x06, 0x01) => ahci::start(device, &mut disks),
                (_, _, 0x01, 0x08, 0x02) => nvme::start(device, &mut disks),
                _ => continue,
            };
        if let Err(problem) = found {
            kwarn!("{} at {}: {problem}", device.kind(), device.address);
        }
    }
    for disk in &disks {
        kinfo!("disk: {}, {} MB", disk.kind, disk.device.sectors() >> 11);
    }
    disks
}

/// A network card. Frames are complete Ethernet frames without their checksum.
pub trait NetworkCard: Send {
    fn address(&self) -> [u8; 6];
    /// Whether a cable is plugged in.
    fn is_connected(&self) -> bool;
    fn has_frame(&self) -> bool;
    /// Copies the next frame and returns its length.
    fn receive(&mut self, into: &mut [u8; LONGEST_FRAME]) -> Option<usize>;
    /// Returns whether there was room for the frame.
    fn send(&mut self, frame: &[u8]) -> bool;
    /// Tells a card on an old wire that its interrupt was noticed, and whether it
    /// should send more. While it is busy, looking often costs less.
    fn calm(&mut self, _more: bool) {}
}

pub struct FoundCard {
    pub kind: &'static str,
    pub card: Box<dyn NetworkCard>,
    /// Which interrupt it uses. Cards without one have to be asked.
    pub interrupt: Option<usize>,
}

/// Starts the driver of the first network card that is supported.
pub fn find_network_card(devices: &[Device]) -> Option<FoundCard> {
    for device in devices {
        let found = match (device.vendor, device.id) {
            (0x1af4, 0x1000 | 0x1041) => virtio_network::start(device),
            (0x8086, id) if intel_network::CARDS.contains(&id) => intel_network::start(device),
            (0x8086, id) if intel_gigabit::CARDS.contains(&id) => intel_gigabit::start(device),
            (0x10ec, id) if id == realtek::OLD || realtek::NEW.contains(&id) => {
                realtek::start(device)
            }
            _ => continue,
        };
        match found {
            Ok(card) => return Some(card),
            Err(problem) => kwarn!("{} at {}: {problem}", device.kind(), device.address),
        }
    }
    None
}

/// Bytes in the ring that sound cards play: 48 kHz, 16 bits, two channels.
pub const SOUND_RING: usize = 64 * 1024;

/// A sound card that plays its ring in circles.
pub trait SoundCard: Send {
    fn ring(&self) -> &Buffer;
    fn play(&mut self);
    fn stop(&mut self);
    /// The byte in the ring that plays now.
    fn position(&mut self) -> usize;
}

pub struct FoundSound {
    pub kind: &'static str,
    pub card: Box<dyn SoundCard>,
}

/// Starts the driver of the first sound card that works.
pub fn find_sound_card(devices: &[Device]) -> Option<FoundSound> {
    for device in devices {
        let found = match (device.class, device.subclass) {
            (0x04, 0x01) if device.vendor == 0x8086 => ac97::start(device),
            (0x04, 0x03) => hda::start(device),
            _ => continue,
        };
        match found {
            Ok(card) => return Some(card),
            Err(problem) => kwarn!("{} at {}: {problem}", device.kind(), device.address),
        }
    }
    None
}

type Problem = &'static str;

/// Device registers.
#[derive(Clone, Copy)]
struct Registers {
    base: u64,
    size: u64,
}

impl Registers {
    /// Maps the registers in one slot of a device.
    fn map(device: &Device, slot: u8, size: u64) -> Result<Self, Problem> {
        let address = device.memory(&mut PciPorts, slot).ok_or("it has no registers in memory")?;
        Self::at(address, size)
    }

    fn at(address: u64, size: u64) -> Result<Self, Problem> {
        let base = memory::map_device(address, size).ok_or("out of memory")?;
        Ok(Self { base, size })
    }

    fn pointer<T>(self, offset: u64) -> *mut T {
        let size = size_of::<T>() as u64;
        assert!(offset + size <= self.size && offset.is_multiple_of(size), "bad register");
        (self.base + offset) as *mut T
    }

    fn read<T: Copy>(self, offset: u64) -> T {
        // SAFETY: `pointer` checks that the register lies inside the mapping,
        // which stays for good. Drivers only read registers of plain numbers.
        unsafe { self.pointer::<T>(offset).read_volatile() }
    }

    /// Writing can start transfers into memory. Drivers give devices only
    /// addresses of a `Buffer` they keep.
    fn write<T: Copy>(self, offset: u64, value: T) {
        // SAFETY: as in `read`.
        unsafe { self.pointer::<T>(offset).write_volatile(value) };
    }
}

/// Memory that a device can use as well. It is never freed, because a device
/// could still write to it after an error.
pub struct Buffer {
    /// Physical address.
    address: u64,
    size: usize,
}

impl Buffer {
    fn new(size: usize) -> Result<Self, Problem> {
        let address = memory::allocate_block(size).ok_or("out of memory")?;
        Ok(Self { address, size })
    }

    fn pointer<T>(&self, offset: usize) -> *mut T {
        assert!(offset + size_of::<T>() <= self.size && offset.is_multiple_of(align_of::<T>()));
        (luxe_boot_protocol::DIRECT_MAP_BASE + self.address + offset as u64) as *mut T
    }

    fn read<T: Copy>(&self, offset: usize) -> T {
        // SAFETY: `pointer` checks the range. The device may write at any time,
        // so the access is volatile. Drivers only use types of plain numbers.
        unsafe { self.pointer::<T>(offset).read_volatile() }
    }

    pub fn write<T: Copy>(&self, offset: usize, value: T) {
        // SAFETY: as in `read`.
        unsafe { self.pointer::<T>(offset).write_volatile(value) };
    }

    pub fn copy_from(&self, bytes: &[u8]) {
        self.copy_part_from(0, bytes);
    }

    fn copy_part_from(&self, start: usize, bytes: &[u8]) {
        assert!(start < self.size && bytes.len() <= self.size - start);
        // SAFETY: the range was checked. The device does not use this part of the
        // buffer, because no request for it is running.
        unsafe { self.pointer::<u8>(start).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    }

    fn copy_to(&self, bytes: &mut [u8]) {
        self.copy_part_to(0, bytes);
    }

    fn copy_part_to(&self, start: usize, bytes: &mut [u8]) {
        assert!(start < self.size && bytes.len() <= self.size - start);
        let from = self.pointer::<u8>(start);
        // SAFETY: as in `copy_part_from`.
        unsafe { from.copy_to_nonoverlapping(bytes.as_mut_ptr(), bytes.len()) };
    }
}

/// Splits a request into parts that fit into a buffer. `action` receives the
/// first sector, and start and length of the part in bytes.
fn in_parts(
    first: u64,
    length: usize,
    size: usize,
    mut action: impl FnMut(u64, usize, usize) -> Result<(), DiskError>,
) -> Result<(), DiskError> {
    for start in (0..length).step_by(size) {
        let sector = first + (start / luxe_block::SECTOR) as u64;
        action(sector, start, size.min(length - start))?;
    }
    Ok(())
}

const VECTORS: usize = interrupts::DEVICE_COUNT as usize;
/// The thread that waits for each device interrupt.
static WAITING: [SpinLock<Option<Arc<Thread>>>; VECTORS] = [const { SpinLock::new(None) }; VECTORS];
static NEXT_VECTOR: AtomicUsize = AtomicUsize::new(0);

static INTERRUPTS: AtomicUsize = AtomicUsize::new(0);

/// How many interrupts the storage devices have sent.
pub fn interrupts() -> usize {
    INTERRUPTS.load(Ordering::Relaxed)
}

pub fn on_interrupt(index: usize) {
    INTERRUPTS.fetch_add(1, Ordering::Relaxed);
    if let Some(thread) = &*WAITING[index].lock() {
        sched::wake(thread);
    }
}

/// Makes a device interrupt wake a thread, for as long as the system runs.
pub fn wake_on_interrupt(index: usize, thread: Arc<Thread>) {
    *WAITING[index].lock() = Some(thread);
}

/// The interrupt of one device.
struct Signal(Option<usize>);

impl Signal {
    /// Makes the device send interrupts, if it can and if one is left.
    fn connect(device: &Device) -> Self {
        let index = NEXT_VECTOR.fetch_add(1, Ordering::Relaxed);
        if index >= VECTORS {
            return Self(None);
        }
        // Messages are writes to an address that stands for a processor.
        let target = percpu::all().next().map_or(0, |cpu| cpu.apic_id);
        let address = 0xfee0_0000 | u64::from(target) << 12;
        let vector = u16::from(interrupts::DEVICE_FIRST) + index as u16;
        if let Some((slot, offset)) = device.enable_msi_x(&mut PciPorts) {
            let table = device.memory(&mut PciPorts, slot).map(|base| base + u64::from(offset));
            if let Some(Ok(table)) = table.map(|address| Registers::at(address, 16)) {
                table.write(0, address);
                table.write(8, u32::from(vector));
                table.write(12, 0u32); // Not masked.
                return Self(Some(index));
            }
        }
        Self(device.enable_msi(&mut PciPorts, address, vector).then_some(index))
    }

    /// The same for devices that can also use the old wires.
    fn connect_or_line(device: &Device) -> Self {
        let signal = if cfg!(feature = "lines-test") { Self(None) } else { Self::connect(device) };
        match signal {
            Self(None) => Self::connect_line(device),
            signal => signal,
        }
    }

    fn connect_line(device: &Device) -> Self {
        match lines::add(device) {
            Ok(index) => Self(Some(index)),
            Err(problem) => {
                kinfo!("{} at {} has to be asked: {problem}", device.kind(), device.address);
                Self(None)
            }
        }
    }

    /// Expects an interrupt from now on. Devices on shared lines need this before
    /// they start to work, because others would open the line again and again
    /// otherwise.
    fn begin(&self) {
        if let Some(index) = self.0 {
            *WAITING[index].lock() = Some(sched::current());
        }
    }

    fn end(&self) {
        if let Some(index) = self.0 {
            *WAITING[index].lock() = None;
        }
        lines::rearm(self.0);
    }

    /// Sleeps until `done` returns something, for five seconds at most.
    fn wait<T>(&self, mut done: impl FnMut() -> Option<T>) -> Option<T> {
        // Fast devices answer before it is worth going to sleep.
        let soon = timer::now() + 20;
        while timer::now() < soon {
            if let Some(result) = done() {
                self.end();
                return Some(result);
            }
            core::hint::spin_loop();
        }
        self.begin();
        let start = timer::now();
        let limit = start + 5_000_000;
        let result = loop {
            if let Some(result) = done() {
                break Some(result);
            }
            if timer::now() > limit {
                break None;
            }
            // Without interrupts, look often at first.
            let now = timer::now();
            let is_silent = self.0.is_none_or(lines::is_doubtful);
            let is_new = is_silent && now < start + 10_000;
            // `done` has calmed the device.
            lines::rearm(self.0);
            sched::wait(Some(now + if is_new { 60 } else { 1_000 }));
        };
        self.end();
        result
    }
}

/// Waits for a register during start-up, for one second at most.
fn wait_until(condition: impl Fn() -> bool) -> Result<(), Problem> {
    let limit = timer::now() + 1_000_000;
    while !condition() {
        if timer::now() > limit {
            return Err("it does not react");
        }
        sched::sleep(100);
    }
    Ok(())
}

fn read_config(device: &Device, offset: u8) -> u32 {
    PciPorts.read(device.address, offset)
}
