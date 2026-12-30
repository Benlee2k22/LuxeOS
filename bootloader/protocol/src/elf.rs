//! A strict reader for the only kind of ELF file the bootloader accepts: a
//! statically linked, little-endian x86_64 executable.
//!
//! Every offset is checked against the file, so a damaged kernel is reported
//! as an error and never causes an out-of-bounds read.

use crate::PAGE_SIZE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElfError {
    TooShort,
    NotElf,
    UnsupportedFormat,
    BadSegment,
    WritableAndExecutable,
    NoSegments,
    BadEntryPoint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment<'a> {
    pub address: u64,
    pub memory_size: u64,
    pub data: &'a [u8],
    pub writable: bool,
    pub executable: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Elf<'a> {
    bytes: &'a [u8],
    pub entry: u64,
    table: usize,
    entry_size: usize,
    count: usize,
    /// Page-aligned address range covering every segment.
    pub start: u64,
    pub end: u64,
}

fn field<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], ElfError> {
    bytes
        .get(at..at.checked_add(N).ok_or(ElfError::TooShort)?)
        .and_then(|b| b.try_into().ok())
        .ok_or(ElfError::TooShort)
}
fn u16_at(b: &[u8], at: usize) -> Result<u16, ElfError> {
    field(b, at).map(u16::from_le_bytes)
}
fn u32_at(b: &[u8], at: usize) -> Result<u32, ElfError> {
    field(b, at).map(u32::from_le_bytes)
}
fn u64_at(b: &[u8], at: usize) -> Result<u64, ElfError> {
    field(b, at).map(u64::from_le_bytes)
}

impl<'a> Elf<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, ElfError> {
        const CLASS_64: u8 = 2;
        const LITTLE_ENDIAN: u8 = 1;
        const EXECUTABLE: u16 = 2;
        const X86_64: u16 = 62;

        let ident: [u8; 16] = field(bytes, 0)?;
        if ident[..4] != *b"\x7fELF" {
            return Err(ElfError::NotElf);
        }
        if ident[4] != CLASS_64
            || ident[5] != LITTLE_ENDIAN
            || u16_at(bytes, 16)? != EXECUTABLE
            || u16_at(bytes, 18)? != X86_64
        {
            return Err(ElfError::UnsupportedFormat);
        }
        let mut elf = Self {
            bytes,
            entry: u64_at(bytes, 24)?,
            table: usize::try_from(u64_at(bytes, 32)?).map_err(|_| ElfError::TooShort)?,
            entry_size: usize::from(u16_at(bytes, 54)?),
            count: usize::from(u16_at(bytes, 56)?),
            start: u64::MAX,
            end: 0,
        };
        if elf.entry_size < 56 {
            return Err(ElfError::UnsupportedFormat);
        }

        let mut entry_is_code = false;
        for index in 0..elf.count {
            let Some(segment) = elf.segment(index)? else { continue };
            let end = segment
                .address
                .checked_add(segment.memory_size)
                .and_then(|end| end.checked_next_multiple_of(PAGE_SIZE))
                .ok_or(ElfError::BadSegment)?;
            // Segments must not share a page, or their permissions would mix.
            if segment.address % PAGE_SIZE != 0 || (elf.end != 0 && segment.address < elf.end) {
                return Err(ElfError::BadSegment);
            }
            if segment.writable && segment.executable {
                return Err(ElfError::WritableAndExecutable);
            }
            if segment.executable && (segment.address..end).contains(&elf.entry) {
                entry_is_code = true;
            }
            elf.start = elf.start.min(segment.address);
            elf.end = end;
        }
        if elf.end == 0 {
            return Err(ElfError::NoSegments);
        }
        if !entry_is_code {
            return Err(ElfError::BadEntryPoint);
        }
        Ok(elf)
    }

    /// Loadable segments in address order.
    pub fn segments(&self) -> impl Iterator<Item = Segment<'a>> + '_ {
        // `parse` has already read every header successfully.
        (0..self.count).filter_map(|index| self.segment(index).ok().flatten())
    }

    fn segment(&self, index: usize) -> Result<Option<Segment<'a>>, ElfError> {
        const LOAD: u32 = 1;
        let at = index
            .checked_mul(self.entry_size)
            .and_then(|offset| offset.checked_add(self.table))
            .ok_or(ElfError::TooShort)?;
        if u32_at(self.bytes, at)? != LOAD {
            return Ok(None);
        }
        let flags = u32_at(self.bytes, at + 4)?;
        let offset = u64_at(self.bytes, at + 8)?;
        let address = u64_at(self.bytes, at + 16)?;
        let file_size = u64_at(self.bytes, at + 32)?;
        let memory_size = u64_at(self.bytes, at + 40)?;
        if memory_size == 0 {
            return Ok(None);
        }
        if file_size > memory_size {
            return Err(ElfError::BadSegment);
        }
        let start = usize::try_from(offset).map_err(|_| ElfError::BadSegment)?;
        let len = usize::try_from(file_size).map_err(|_| ElfError::BadSegment)?;
        let data = start
            .checked_add(len)
            .and_then(|end| self.bytes.get(start..end))
            .ok_or(ElfError::BadSegment)?;
        Ok(Some(Segment {
            address,
            memory_size,
            data,
            writable: flags & 2 != 0,
            executable: flags & 1 != 0,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(flags: u32, address: u64) -> Vec<u8> {
        let mut f = vec![0u8; 0x2000];
        f[..6].copy_from_slice(b"\x7fELF\x02\x01");
        f[16..18].copy_from_slice(&2u16.to_le_bytes());
        f[18..20].copy_from_slice(&62u16.to_le_bytes());
        f[24..32].copy_from_slice(&(address + 4).to_le_bytes());
        f[32..40].copy_from_slice(&64u64.to_le_bytes());
        f[54..56].copy_from_slice(&56u16.to_le_bytes());
        f[56..58].copy_from_slice(&1u16.to_le_bytes());
        f[64..68].copy_from_slice(&1u32.to_le_bytes());
        f[68..72].copy_from_slice(&flags.to_le_bytes());
        f[72..80].copy_from_slice(&0x1000u64.to_le_bytes());
        f[80..88].copy_from_slice(&address.to_le_bytes());
        f[96..104].copy_from_slice(&0x10u64.to_le_bytes());
        f[104..112].copy_from_slice(&0x1800u64.to_le_bytes());
        f
    }

    #[test]
    fn reads_a_valid_file() {
        let file = sample(5, 0xffff_ffff_8000_0000);
        let elf = Elf::parse(&file).unwrap();
        assert_eq!(elf.end - elf.start, 0x2000);
        let segment = elf.segments().next().unwrap();
        assert_eq!(segment.data.len(), 0x10);
        assert!(segment.executable && !segment.writable);
    }

    #[test]
    fn rejects_unsafe_or_damaged_files() {
        let error = |file: &[u8]| Elf::parse(file).unwrap_err();
        assert_eq!(error(&sample(7, 0x1000)), ElfError::WritableAndExecutable);
        assert_eq!(error(&sample(5, 0x1008)), ElfError::BadSegment);
        assert_eq!(error(&sample(6, 0x1000)), ElfError::BadEntryPoint);
        assert_eq!(error(&sample(5, 0x1000)[..0x1008]), ElfError::BadSegment);
        assert_eq!(error(b"MZ"), ElfError::TooShort);
        assert_eq!(error(&[0; 64]), ElfError::NotElf);
    }

    #[test]
    fn no_truncation_panics() {
        let file = sample(5, 0x1000);
        for len in 0..file.len() {
            let _ = Elf::parse(&file[..len]);
        }
    }
}
