//! Reads the ACPI tables the Luxe Kernel needs.
//!
//! The firmware wrote these tables, so nothing in them is trusted. Lengths are
//! bounded, checksums are verified, and all memory is read through
//! [`PhysicalMemory`], which can refuse any address.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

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

/// What the MADT says about the processors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Processors {
    /// Logical processors that are ready for use.
    pub enabled: u32,
    pub io_apics: u32,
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

/// Counts processors, starting from the physical address of the RSDP.
pub fn processors<M: PhysicalMemory>(memory: &M, rsdp: u64) -> Result<Processors, AcpiError> {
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

    root[HEADER..]
        .chunks_exact(entry_size)
        .filter_map(|entry| match entry_size {
            8 => u64_at(entry, 0),
            _ => u32_at(entry, 0).map(u64::from),
        })
        .filter_map(|address| table(memory, address))
        .find(|t| t[..4] == *b"APIC")
        .map(read_madt)
        .ok_or(AcpiError::NoProcessorTable)
}

fn read_madt(madt: &[u8]) -> Processors {
    const LOCAL_APIC: u8 = 0;
    const IO_APIC: u8 = 1;
    const LOCAL_X2APIC: u8 = 9;
    const ENABLED: u32 = 1;

    let mut result = Processors::default();
    // The entries follow the interrupt controller address and flags.
    let mut rest = madt.get(HEADER + 8..).unwrap_or(&[]);
    while let [kind, len, ..] = *rest {
        let Some(entry) = rest.get(..usize::from(len)).filter(|e| e.len() >= 2) else { break };
        let flags = match kind {
            LOCAL_APIC => u32_at(entry, 4),
            LOCAL_X2APIC => u32_at(entry, 8),
            _ => None,
        };
        result.enabled += u32::from(flags.is_some_and(|f| f & ENABLED != 0));
        result.io_apics += u32::from(kind == IO_APIC);
        rest = &rest[entry.len()..];
    }
    result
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
        madt.extend([1, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        madt.extend([9, 16, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        put(0x300, make_table(b"APIC", &madt));
        Memory(memory)
    }

    #[test]
    fn counts_only_enabled_processors() {
        let found = processors(&sample(), 0x10).unwrap();
        assert_eq!(found, Processors { enabled: 2, io_apics: 1 });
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
        assert_eq!(processors(&sample(), 0), Err(AcpiError::NoRootPointer));
        assert_eq!(processors(&sample(), 0x3f8), Err(AcpiError::BadRootPointer));
        for (at, error) in [
            (0x12, AcpiError::BadRootPointer),
            (0x110, AcpiError::BadRootTable),
            (0x330, AcpiError::NoProcessorTable),
        ] {
            let mut memory = sample();
            memory.0[at] ^= 0x40;
            assert_eq!(processors(&memory, 0x10), Err(error));
        }
    }

    #[test]
    fn a_zero_length_entry_does_not_loop_forever() {
        assert_eq!(read_madt(&make_table(b"APIC", &[0; 24])), Processors::default());
    }
}
