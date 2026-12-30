//! Reads the ACPI tables the Luxe Kernel needs.
//!
//! The firmware wrote these tables, so nothing in them is trusted. Lengths are
//! bounded, checksums are verified, and all memory is read through
//! [`PhysicalMemory`], which can refuse any address.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod power;

pub use power::{Power, PowerOff, power};

/// Larger tables than this are treated as damaged.
const MAX_TABLE: usize = 1024 * 1024;
const HEADER: usize = 36;

pub trait PhysicalMemory {
    /// Returns `len` bytes at a physical address, or `None` if any of them
    /// cannot be read.
    fn read(&self, address: u64, len: usize) -> Option<&[u8]>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpiError {
    NoRootPointer,
    BadRootPointer,
    BadRootTable,
    NoProcessorTable,
}

pub const MAX_IO_APICS: usize = 8;
pub const MAX_PROCESSORS: usize = 64;
/// The old PC interrupt lines.
pub const LEGACY_LINES: usize = 16;

/// What the MADT says about processors and interrupts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterruptModel {
    /// Logical processors that are ready for use.
    pub processors: u32,
    /// The APIC numbers of the first of them.
    pub apic_ids: [u32; MAX_PROCESSORS],
    /// Physical address of the registers of each processor's local APIC.
    pub local_apic: u64,
    pub io_apics: [Option<IoApic>; MAX_IO_APICS],
    /// Where each legacy line is connected.
    pub legacy: [Line; LEGACY_LINES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoApic {
    pub address: u64,
    /// Number of its first input.
    pub first_input: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub input: u32,
    pub active_low: bool,
    pub level_triggered: bool,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}
fn checksum_ok(bytes: &[u8]) -> bool {
    bytes.iter().fold(0u8, |sum, &b| sum.wrapping_add(b)) == 0
}

fn table<M: PhysicalMemory>(memory: &M, address: u64) -> Option<&[u8]> {
    let len = u32_at(memory.read(address, HEADER)?, 4)? as usize;
    if !(HEADER..=MAX_TABLE).contains(&len) {
        return None;
    }
    memory.read(address, len).filter(|bytes| checksum_ok(bytes))
}

/// The six characters that name the maker of the firmware tables.
pub fn maker<M: PhysicalMemory>(memory: &M, rsdp: u64) -> Option<[u8; 6]> {
    let root = memory.read(rsdp, 20).filter(|r| r[..8] == *b"RSD PTR " && checksum_ok(r))?;
    root[9..15].try_into().ok()
}

/// Goes through all valid tables, starting from the physical address of the RSDP.
fn tables<M: PhysicalMemory>(
    memory: &M,
    rsdp: u64,
) -> Result<impl Iterator<Item = &[u8]>, AcpiError> {
    if rsdp == 0 {
        return Err(AcpiError::NoRootPointer);
    }
    let v1 = memory.read(rsdp, 20).ok_or(AcpiError::BadRootPointer)?;
    if v1[..8] != *b"RSD PTR " || !checksum_ok(v1) {
        return Err(AcpiError::BadRootPointer);
    }
    // Revision 2 and later add a 64-bit address and a second checksum.
    let xsdt = if v1[15] >= 2 {
        memory
            .read(rsdp, 36)
            .filter(|v2| checksum_ok(v2))
            .and_then(|v2| u64_at(v2, 24))
            .ok_or(AcpiError::BadRootPointer)?
    } else {
        0
    };
    let (root, entry_size) =
        if xsdt != 0 { (xsdt, 8) } else { (u64::from(u32_at(v1, 16).unwrap_or(0)), 4) };
    let root = table(memory, root)
        .filter(|t| t[..4] == if entry_size == 8 { *b"XSDT" } else { *b"RSDT" })
        .ok_or(AcpiError::BadRootTable)?;

    Ok(root[HEADER..]
        .chunks_exact(entry_size)
        .filter_map(move |entry| match entry_size {
            8 => u64_at(entry, 0),
            _ => u32_at(entry, 0).map(u64::from),
        })
        .filter_map(|address| table(memory, address)))
}

/// Reads the interrupt hardware, starting from the physical address of the RSDP.
pub fn interrupt_model<M: PhysicalMemory>(
    memory: &M,
    rsdp: u64,
) -> Result<InterruptModel, AcpiError> {
    tables(memory, rsdp)?
        .find(|t| t[..4] == *b"APIC")
        .map(read_madt)
        .ok_or(AcpiError::NoProcessorTable)
}

fn read_madt(madt: &[u8]) -> InterruptModel {
    const LOCAL_APIC: u8 = 0;
    const IO_APIC: u8 = 1;
    const SOURCE_OVERRIDE: u8 = 2;
    const LOCAL_APIC_ADDRESS: u8 = 5;
    const LOCAL_X2APIC: u8 = 9;
    const ENABLED: u32 = 1;

    let mut model = InterruptModel {
        processors: 0,
        apic_ids: [0; MAX_PROCESSORS],
        local_apic: u32_at(madt, HEADER).map_or(0, u64::from),
        io_apics: [None; MAX_IO_APICS],
        // Unless the table says otherwise, a line goes to the input with its
        // own number and works like it did on the first PCs.
        legacy: core::array::from_fn(|line| Line {
            input: line as u32,
            active_low: false,
            level_triggered: false,
        }),
    };
    // The entries follow the interrupt controller address and flags.
    let mut rest = madt.get(HEADER + 8..).unwrap_or(&[]);
    while let [kind, len, ..] = *rest {
        let Some(entry) = rest.get(..usize::from(len)).filter(|e| e.len() >= 2) else { break };
        // A short entry gives `None` somewhere and is skipped.
        let _ = read_entry(&mut model, kind, entry);
        rest = &rest[entry.len()..];
    }
    return model;

    fn add_processor(model: &mut InterruptModel, id: u32) {
        if let Some(slot) = model.apic_ids.get_mut(model.processors as usize) {
            *slot = id;
        }
        model.processors += 1;
    }

    fn read_entry(model: &mut InterruptModel, kind: u8, entry: &[u8]) -> Option<()> {
        match kind {
            LOCAL_APIC if u32_at(entry, 4)? & ENABLED != 0 => {
                add_processor(model, u32::from(*entry.get(3)?));
            }
            LOCAL_X2APIC if u32_at(entry, 8)? & ENABLED != 0 => {
                add_processor(model, u32_at(entry, 4)?);
            }
            LOCAL_APIC_ADDRESS => model.local_apic = u64_at(entry, 4)?,
            IO_APIC => {
                let slot = model.io_apics.iter_mut().find(|slot| slot.is_none())?;
                let address = u64::from(u32_at(entry, 4)?);
                *slot = Some(IoApic { address, first_input: u32_at(entry, 8)? });
            }
            SOURCE_OVERRIDE => {
                let line = usize::from(*entry.get(3)?);
                let input = u32_at(entry, 4)?;
                let flags = u16_at(entry, 8)?;
                *model.legacy.get_mut(line)? = Line {
                    input,
                    active_low: flags & 0b11 == 0b11,
                    level_triggered: (flags >> 2) & 0b11 == 0b11,
                };
            }
            _ => {}
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Memory(Vec<u8>);
    impl PhysicalMemory for Memory {
        fn read(&self, address: u64, len: usize) -> Option<&[u8]> {
            let start = address as usize;
            self.0.get(start..start.checked_add(len)?)
        }
    }

    fn seal(bytes: &mut [u8], at: usize) {
        bytes[at] = 0;
        bytes[at] = bytes.iter().fold(0u8, |s, &b| s.wrapping_add(b)).wrapping_neg();
    }

    fn make_table(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut t = vec![0; HEADER];
        t[..4].copy_from_slice(name);
        t.extend(body);
        let len = t.len() as u32;
        t[4..8].copy_from_slice(&len.to_le_bytes());
        seal(&mut t, 9);
        t
    }

    fn sample() -> Memory {
        let mut memory = vec![0; 0x400];
        let mut rsdp = vec![0; 36];
        rsdp[..8].copy_from_slice(b"RSD PTR ");
        rsdp[15] = 2;
        rsdp[24..32].copy_from_slice(&0x100u64.to_le_bytes());
        seal(&mut rsdp[..20], 8);
        seal(&mut rsdp, 32);
        memory[0x10..0x34].copy_from_slice(&rsdp);
        let mut put = |at: usize, t: Vec<u8>| memory[at..at + t.len()].copy_from_slice(&t);
        put(0x100, make_table(b"XSDT", &[0x200u64.to_le_bytes(), 0x300u64.to_le_bytes()].concat()));
        put(0x200, make_table(b"FACP", &[1, 2, 3]));
        let mut madt = vec![0; 8];
        madt.extend([0, 8, 0, 0, 1, 0, 0, 0]);
        madt.extend([0, 8, 1, 1, 0, 0, 0, 0]);
        madt.extend([1, 12, 0, 0, 0, 0, 0xc0, 0xfe, 24, 0, 0, 0]);
        madt.extend([2, 10, 0, 9, 21, 0, 0, 0, 15, 0]);
        madt.extend([9, 16, 0, 0, 5, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        put(0x300, make_table(b"APIC", &madt));
        Memory(memory)
    }

    #[test]
    fn reads_processors_and_interrupt_lines() {
        let found = interrupt_model(&sample(), 0x10).unwrap();
        assert_eq!(found.processors, 2);
        assert_eq!(found.apic_ids[..3], [0, 5, 0]);
        assert_eq!(found.io_apics[0], Some(IoApic { address: 0xfec0_0000, first_input: 24 }));
        assert_eq!(found.io_apics[1], None);
        assert_eq!(found.legacy[1], Line { input: 1, active_low: false, level_triggered: false });
        assert_eq!(found.legacy[9], Line { input: 21, active_low: true, level_triggered: true });
    }

    #[test]
    fn reads_the_maker() {
        let mut memory = sample();
        assert_eq!(maker(&memory, 0x10), Some([0; 6]));
        memory.0[0x19] = b'V';
        assert_eq!(maker(&memory, 0x10), None, "the checksum no longer matches");
        assert_eq!(maker(&memory, 0), None);
    }

    #[test]
    fn missing_or_damaged_tables_are_errors() {
        assert_eq!(interrupt_model(&sample(), 0), Err(AcpiError::NoRootPointer));
        assert_eq!(interrupt_model(&sample(), 0x3f8), Err(AcpiError::BadRootPointer));
        for (at, error) in [
            (0x12, AcpiError::BadRootPointer),
            (0x110, AcpiError::BadRootTable),
            (0x330, AcpiError::NoProcessorTable),
        ] {
            let mut memory = sample();
            memory.0[at] ^= 0x40;
            assert_eq!(interrupt_model(&memory, 0x10), Err(error));
        }
    }

    #[test]
    fn strange_entries_are_harmless() {
        assert_eq!(read_madt(&make_table(b"APIC", &[0; 24])).processors, 0);
        // Entries of every type and length, full of ones.
        for kind in 0..=255 {
            for len in 0..20 {
                let mut body = vec![0xff; 40];
                (body[8], body[9]) = (kind, len);
                read_madt(&make_table(b"APIC", &body));
            }
        }
    }
}
