//! Lets one program run the programs of the firmware.
//!
//! Batteries and temperatures can only be read by running code of the computer's
//! maker, which may do anything. So the kernel does not run it. It only does what
//! that program asks for, keeps it away from memory in use and from devices that
//! have a driver, and passes on what it has found out.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use luxe_abi::{self as abi, Error};
use luxe_acpi::PhysicalMemory;
use luxe_boot_protocol::{BootInfo, MemoryKind};
use luxe_pci::{Address, ConfigSpace};

use crate::arch::pci::PciPorts;
use crate::arch::{cpu, port, temperature};
use crate::memory::{self, DirectMap};
use crate::sync::SpinLock;

const PAGE: u64 = 4096;
/// Registers that were reached so far, at most.
const MOST_WINDOWS: usize = 64;

/// Ports of devices that have a driver: interrupts, timer, keyboard, clock, serial
/// port and PCI.
const PORTS_IN_USE: [Range<u16>; 8] = [
    0x20..0x22,
    0x40..0x44,
    0x60..0x61,
    0x64..0x65,
    0x70..0x72,
    0xa0..0xa2,
    0x3f8..0x400,
    0xcf8..0xd00,
];
/// The same for memory: the interrupt controllers.
const MEMORY_IN_USE: Range<u64> = 0xfec0_0000..0xff00_0000;

struct Firmware {
    root: u64,
    tables: DirectMap,
    is_taken: bool,
    /// Physical and virtual addresses of pages with registers.
    windows: Vec<(u64, u64)>,
    /// What the program has found out.
    power: String,
}

static FIRMWARE: SpinLock<Option<Firmware>> = SpinLock::new(None);

/// The right to use the firmware.
pub struct FirmwareOwner(());

pub fn init(info: &BootInfo) {
    *FIRMWARE.lock() = Some(Firmware {
        root: info.rsdp,
        tables: DirectMap::new(info),
        is_taken: false,
        windows: Vec::new(),
        power: String::new(),
    });
}

/// Gives the firmware to a program, if nobody has it.
pub fn take() -> Result<FirmwareOwner, Error> {
    let mut firmware = FIRMWARE.lock();
    let firmware = firmware.as_mut().filter(|f| f.root != 0).ok_or(Error::NotFound)?;
    if firmware.is_taken {
        return Err(Error::InUse);
    }
    firmware.is_taken = true;
    Ok(FirmwareOwner(()))
}

fn overlaps<T: Copy + Ord>(a: &Range<T>, start: T, end: T) -> bool {
    a.start < end && start < a.end
}

impl Firmware {
    /// Finds registers of a device and returns their virtual address.
    fn window(&mut self, address: u64, length: u64) -> Option<u64> {
        let end = address.checked_add(length)?;
        let is_far = end > 1 << cpu::physical_bits();
        let is_in_use = overlaps(&MEMORY_IN_USE, address, end);
        // The kernel and all programs live in the usable memory.
        let is_ours = self.tables.regions().iter().any(|region| {
            let kinds = [MemoryKind::USABLE, MemoryKind::LOADER, MemoryKind::KERNEL];
            kinds.contains(&region.kind) && overlaps(&(region.start..region.end()), address, end)
        });
        let page = address - address % PAGE;
        if is_far || is_in_use || is_ours || end > page + PAGE {
            return None;
        }
        let known = self.windows.iter().find(|(physical, _)| *physical == page);
        let start = match known {
            Some((_, start)) => *start,
            None if self.windows.len() >= MOST_WINDOWS => return None,
            None => {
                let start = memory::map_device(page, PAGE)?;
                self.windows.push((page, start));
                start
            }
        };
        Some(start + address % PAGE)
    }
}

/// Registers want to be read in one piece.
fn read_registers(start: u64, into: &mut [u8]) {
    // SAFETY: `window` has mapped all of it, and only aligned pieces are read.
    unsafe {
        match into.len() {
            2 if start.is_multiple_of(2) => {
                into.copy_from_slice(&(start as *const u16).read_volatile().to_le_bytes());
            }
            4 if start.is_multiple_of(4) => {
                into.copy_from_slice(&(start as *const u32).read_volatile().to_le_bytes());
            }
            8 if start.is_multiple_of(8) => {
                into.copy_from_slice(&(start as *const u64).read_volatile().to_le_bytes());
            }
            _ => {
                for (at, byte) in into.iter_mut().enumerate() {
                    *byte = (start as *const u8).add(at).read_volatile();
                }
            }
        }
    }
}

fn write_registers(start: u64, from: &[u8]) {
    // SAFETY: as in `read_registers`. No memory of the kernel or of a program is
    // there.
    unsafe {
        match *from {
            [a, b] if start.is_multiple_of(2) => {
                (start as *mut u16).write_volatile(u16::from_le_bytes([a, b]));
            }
            [a, b, c, d] if start.is_multiple_of(4) => {
                (start as *mut u32).write_volatile(u32::from_le_bytes([a, b, c, d]));
            }
            _ => {
                for (at, &byte) in from.iter().enumerate() {
                    (start as *mut u8).add(at).write_volatile(byte);
                }
            }
        }
    }
}

fn is_port_free(port: u16, width: u64) -> bool {
    let end = u64::from(port) + width;
    end <= 1 << 16
        && !PORTS_IN_USE.iter().any(|range| {
            overlaps(&(u64::from(range.start)..u64::from(range.end)), port.into(), end)
        })
}

impl FirmwareOwner {
    /// Address of the first table.
    pub fn root(&self) -> u64 {
        FIRMWARE.lock().as_ref().map_or(0, |firmware| firmware.root)
    }

    pub fn read_memory(&self, address: u64, into: &mut [u8]) -> Result<(), Error> {
        let mut firmware = FIRMWARE.lock();
        let firmware = firmware.as_mut().ok_or(Error::NotFound)?;
        if let Some(bytes) = firmware.tables.read(address, into.len()) {
            into.copy_from_slice(bytes);
            return Ok(());
        }
        let start = firmware.window(address, into.len() as u64).ok_or(Error::NotAllowed)?;
        read_registers(start, into);
        Ok(())
    }

    pub fn write_memory(&self, address: u64, from: &[u8]) -> Result<(), Error> {
        let mut firmware = FIRMWARE.lock();
        let firmware = firmware.as_mut().ok_or(Error::NotFound)?;
        let start = firmware.window(address, from.len() as u64).ok_or(Error::NotAllowed)?;
        write_registers(start, from);
        Ok(())
    }

    /// `width` is 1, 2 or 4 bytes.
    pub fn read_port(&self, port: u16, width: u64) -> Result<u32, Error> {
        if !is_port_free(port, width) {
            return Err(Error::NotAllowed);
        }
        Ok(match width {
            // SAFETY: no driver uses the port.
            1 => unsafe { port::Port::new(port) }.read().into(),
            2 => port::read_16(port).into(),
            4 => port::read_32(port),
            _ => return Err(Error::BadValue),
        })
    }

    pub fn write_port(&self, port: u16, width: u64, value: u32) -> Result<(), Error> {
        if !is_port_free(port, width) {
            return Err(Error::NotAllowed);
        }
        // SAFETY: no driver uses the port. What is behind it belongs to the firmware,
        // which could reach it without asking.
        unsafe {
            match width {
                1 => port::Port::new(port).write(value as u8),
                2 => port::write_16(port, value as u16),
                4 => port::write_32(port, value),
                _ => return Err(Error::BadValue),
            }
        }
        Ok(())
    }

    /// Reads four bytes from the settings of a device. `place` has the bus, the
    /// device and the function in one byte each, and then the register.
    pub fn read_pci(&self, place: u64) -> u32 {
        let [register, function, device, bus, ..] = place.to_le_bytes();
        PciPorts.read(Address { bus, device, function }, register)
    }

    /// Keeps what the program has found out.
    pub fn report(&self, text: String) {
        if let Some(firmware) = &mut *FIRMWARE.lock() {
            firmware.power = text;
        }
    }
}

impl Drop for FirmwareOwner {
    fn drop(&mut self) {
        if let Some(firmware) = &mut *FIRMWARE.lock() {
            firmware.is_taken = false;
            // Nobody knows it any more.
            firmware.power = String::new();
        }
    }
}

/// The text of `abi::REPORT_POWER`.
pub fn power() -> String {
    let mut text = FIRMWARE.lock().as_ref().map_or(String::new(), |f| f.power.clone());
    if let Some(degrees) = temperature::read() {
        text += &format!("temperature\t{}\t{}\n", abi::PROCESSOR, degrees * 10);
    }
    text
}
