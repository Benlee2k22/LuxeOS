//! Changes the size of the screen, for graphics cards that virtual machines
//! imitate: VirtualBox's own one, and the standard one of QEMU.
//!
//! Two ports show one register at a time, as Bochs has invented it. On real
//! computers, the screen keeps the size that the firmware has chosen.

use luxe_pci::Device;

use super::{PciPorts, Problem};
use crate::arch::port;
use crate::sync::SpinLock;
use crate::{kinfo, kwarn};

const SELECT: u16 = 0x1ce;
const DATA: u16 = 0x1cf;

const VERSION: u16 = 0;
const WIDTH: u16 = 1;
const HEIGHT: u16 = 2;
const DEPTH: u16 = 3;
const ENABLE: u16 = 4;
const ROW: u16 = 6;
const LEFT: u16 = 8;
const TOP: u16 = 9;
const MEMORY: u16 = 10;
const COUNT: usize = 11;

/// Common sizes. All widths can be divided by eight, as the cards want it.
const SIZES: [(u16, u16); 12] = [
    (1024, 768),
    (1280, 720),
    (1280, 800),
    (1280, 1024),
    (1440, 900),
    (1600, 900),
    (1680, 1050),
    (1920, 1080),
    (1920, 1200),
    (2560, 1440),
    (2560, 1600),
    (3840, 2160),
];

/// How the memory of the screen is arranged after a change.
#[derive(Clone, Copy)]
pub struct Arrangement {
    pub physical: u64,
    pub width: u32,
    pub height: u32,
    /// Pixels from one row to the next.
    pub stride: u32,
}

struct Card {
    memory: u64,
    bytes: u64,
    /// All registers as the firmware has left them.
    first: [u16; COUNT],
    is_changed: bool,
}

static CARD: SpinLock<Option<Card>> = SpinLock::new(None);

fn read(register: u16) -> u16 {
    // SAFETY: selecting a register changes nothing in memory.
    unsafe { port::write_16(SELECT, register) };
    port::read_16(DATA)
}

fn write(register: u16, value: u16) {
    // SAFETY: these registers only decide which part of its own memory the card
    // shows.
    unsafe {
        port::write_16(SELECT, register);
        port::write_16(DATA, value);
    }
}

/// Finds a card that can change the size.
pub fn init(devices: &[Device]) {
    let is_known = |d: &&Device| {
        matches!((d.vendor, d.id), (0x1234, 0x1111) | (0x80ee, 0xbeef)) && d.class == 0x03
    };
    let Some(device) = devices.iter().find(is_known) else { return };
    match start(device) {
        Ok(card) => {
            kinfo!("graphics: the size can change, {} MB of memory", card.bytes >> 20);
            *CARD.lock() = Some(card);
        }
        Err(problem) => kwarn!("{} at {}: {problem}", device.kind(), device.address),
    }
}

fn start(device: &Device) -> Result<Card, Problem> {
    let memory = device.memory(&mut PciPorts, 0).ok_or("it has no memory")?;
    if !(0xb0c4..=0xb0cf).contains(&read(VERSION)) {
        return Err("its size cannot change");
    }
    let bytes = if device.vendor == 0x80ee {
        // VirtualBox answers with the bytes if somebody reads all 32 bits.
        // SAFETY: as in `read`.
        unsafe { port::write_16(SELECT, VERSION) };
        u64::from(port::read_32(DATA))
    } else {
        u64::from(read(MEMORY)) << 16
    };
    if !(1 << 20..=1 << 30).contains(&bytes) {
        return Err("it does not say how much memory it has");
    }
    let mut first = [0; COUNT];
    for (register, value) in first.iter_mut().enumerate() {
        *value = read(register as u16);
    }
    Ok(Card { memory, bytes, first, is_changed: false })
}

impl Card {
    fn fits(&self, (width, height): (u16, u16)) -> bool {
        u64::from(width) * u64::from(height) * 4 <= self.bytes
    }

    fn set(&mut self, width: u16, height: u16) -> Option<Arrangement> {
        const OFF: u16 = 0;
        /// On, with all memory in one piece.
        const ON: u16 = 1 | 1 << 6;
        self.is_changed = true;
        write(ENABLE, OFF);
        for (register, value) in [(WIDTH, width), (HEIGHT, height), (DEPTH, 32)] {
            write(register, value);
        }
        write(ENABLE, ON);
        for (register, value) in [(ROW, width), (LEFT, 0), (TOP, 0)] {
            write(register, value);
        }
        let stride = read(ROW);
        let is_right = (read(WIDTH), read(HEIGHT), read(DEPTH)) == (width, height, 32)
            && stride >= width
            && u64::from(stride) * u64::from(height) * 4 <= self.bytes;
        is_right.then_some(Arrangement {
            physical: self.memory,
            width: width.into(),
            height: height.into(),
            stride: stride.into(),
        })
    }

    fn restore(&mut self) {
        if !core::mem::take(&mut self.is_changed) {
            return;
        }
        write(ENABLE, 0);
        for register in [WIDTH, HEIGHT, DEPTH] {
            write(register, self.first[usize::from(register)]);
        }
        write(ENABLE, self.first[usize::from(ENABLE)]);
        for register in [ROW, LEFT, TOP] {
            write(register, self.first[usize::from(register)]);
        }
    }
}

/// The sizes that are possible.
pub fn size(index: usize) -> Option<(u16, u16)> {
    let guard = CARD.lock();
    let card = guard.as_ref()?;
    SIZES.into_iter().filter(|&size| card.fits(size)).nth(index)
}

/// Changes the size to one of those from `size`. If it does not work, the first
/// one comes back.
pub fn set(size: (u16, u16)) -> Option<Arrangement> {
    let mut guard = CARD.lock();
    let card = guard.as_mut().filter(|card| SIZES.contains(&size) && card.fits(size))?;
    let new = card.set(size.0, size.1);
    if new.is_none() {
        card.restore();
    }
    new
}

/// Goes back to the size from the start, which the kernel's own screens use.
pub fn restore() {
    if let Some(card) = &mut *CARD.lock() {
        card.restore();
    }
}

/// The same after a fatal error, when nobody else runs any more.
///
/// # Safety
///
/// All other processors must have stopped, and the interrupted code must not go
/// on.
pub unsafe fn restore_after_error() {
    // SAFETY: guaranteed by the caller.
    unsafe { CARD.force_unlock() };
    restore();
}
