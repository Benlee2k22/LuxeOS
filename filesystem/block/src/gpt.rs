//! The GUID partition table.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::{BlockDevice, DiskError, Result, SECTOR};

const ENTRIES: usize = 128;
const ENTRY: usize = 128;
const TABLE_SECTORS: u64 = (ENTRIES * ENTRY / SECTOR) as u64;

/// Identifies what a partition is for, in the byte order used on disk.
pub type Kind = [u8; 16];

/// C12A7328-F81F-11D2-BA4B-00A0C93EC93B
pub const EFI_SYSTEM: Kind = [
    0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
];
/// EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, for files of Windows and others.
pub const BASIC_DATA: Kind = [
    0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44, 0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26, 0x99, 0xc7,
];
/// The partition with the files of the user. Luxe OS never writes to any other
/// kind, so disks of other systems are safe.
pub const LUXE_DATA: Kind = *b"LUXE-OS\x40\x80DATAVOL";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub id: [u8; 16],
    pub start: u64,
    pub sectors: u64,
    pub name: String,
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| (crc >> 1) ^ (0xedb8_8320 * (crc & 1)))
    })
}

/// Reads the partitions. Returns `None` if there is no valid table.
///
/// If the first copy is damaged, the one at the end of the disk is used.
pub fn read<D: BlockDevice>(device: &mut D) -> Result<Option<Vec<Entry>>> {
    let last = device.sectors().checked_sub(1).ok_or(DiskError::OutOfRange)?;
    for at in [1, last] {
        if let Some(entries) = read_copy(device, at)? {
            return Ok(Some(entries));
        }
    }
    Ok(None)
}

fn read_copy<D: BlockDevice>(device: &mut D, at: u64) -> Result<Option<Vec<Entry>>> {
    let mut header = [0; SECTOR];
    device.read(at, &mut header)?;
    let size = u32_at(&header, 12) as usize;
    if header[..8] != *b"EFI PART" || !(92..=SECTOR).contains(&size) {
        return Ok(None);
    }
    let expected = u32_at(&header, 16);
    header[16..20].fill(0);
    let count = u32_at(&header, 80) as usize;
    let entry_size = u32_at(&header, 84) as usize;
    // Larger tables than anyone uses are treated as damaged.
    let plausible = count <= 1024 && (ENTRY..=1024).contains(&entry_size);
    if crc32(&header[..size]) != expected || u64_at(&header, 24) != at || !plausible {
        return Ok(None);
    }
    let bytes = count * entry_size;
    let mut table = vec![0; bytes.next_multiple_of(SECTOR)];
    match device.read(u64_at(&header, 72), &mut table) {
        Err(DiskError::OutOfRange) => return Ok(None),
        other => other?,
    }
    if crc32(&table[..bytes]) != u32_at(&header, 88) {
        return Ok(None);
    }
    let sectors = device.sectors();
    let entries = table[..bytes].chunks_exact(entry_size).filter_map(|e| {
        let kind: Kind = e[..16].try_into().ok()?;
        let (start, end) = (u64_at(e, 32), u64_at(e, 40));
        if kind == [0; 16] || start > end || end >= sectors {
            return None;
        }
        let units = e[56..128].as_chunks::<2>().0.iter().map(|unit| u16::from_le_bytes(*unit));
        let name = char::decode_utf16(units.take_while(|&unit| unit != 0));
        Some(Entry {
            kind,
            id: e[16..32].try_into().ok()?,
            start,
            sectors: end - start + 1,
            name: name.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect(),
        })
    });
    Ok(Some(entries.collect()))
}

/// Writes a new table, which makes everything on the disk unreachable.
pub fn write<D: BlockDevice>(device: &mut D, disk_id: [u8; 16], entries: &[Entry]) -> Result<()> {
    let sectors = device.sectors();
    let first_usable = 2 + TABLE_SECTORS;
    let last_usable = sectors.checked_sub(2 + TABLE_SECTORS).ok_or(DiskError::OutOfRange)?;
    let mut table = vec![0; ENTRIES * ENTRY];
    if entries.len() > ENTRIES {
        return Err(DiskError::OutOfRange);
    }
    for (slot, entry) in table.as_chunks_mut::<ENTRY>().0.iter_mut().zip(entries) {
        let end = entry.start.checked_add(entry.sectors).ok_or(DiskError::OutOfRange)?;
        if entry.start < first_usable || entry.sectors == 0 || end - 1 > last_usable {
            return Err(DiskError::OutOfRange);
        }
        slot[..16].copy_from_slice(&entry.kind);
        slot[16..32].copy_from_slice(&entry.id);
        slot[32..40].copy_from_slice(&entry.start.to_le_bytes());
        slot[40..48].copy_from_slice(&(end - 1).to_le_bytes());
        for (place, unit) in
            slot[56..128].as_chunks_mut::<2>().0.iter_mut().zip(entry.name.encode_utf16())
        {
            *place = unit.to_le_bytes();
        }
    }

    // Protective MBR: tells old tools that the disk is in use.
    let mut mbr = [0; SECTOR];
    mbr[446..462].copy_from_slice(&[0, 0, 2, 0, 0xee, 0xff, 0xff, 0xff, 1, 0, 0, 0, 0, 0, 0, 0]);
    let covered = u32::try_from(sectors - 1).unwrap_or(u32::MAX);
    mbr[458..462].copy_from_slice(&covered.to_le_bytes());
    mbr[510..].copy_from_slice(&[0x55, 0xaa]);
    device.write(0, &mbr)?;

    let last = sectors - 1;
    for (own, other, table_at) in [(last, 1, last - TABLE_SECTORS), (1, last, 2)] {
        device.write(table_at, &table)?;
        let mut h = [0; SECTOR];
        h[..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&own.to_le_bytes());
        h[32..40].copy_from_slice(&other.to_le_bytes());
        h[40..48].copy_from_slice(&first_usable.to_le_bytes());
        h[48..56].copy_from_slice(&last_usable.to_le_bytes());
        h[56..72].copy_from_slice(&disk_id);
        h[72..80].copy_from_slice(&table_at.to_le_bytes());
        h[80..84].copy_from_slice(&(ENTRIES as u32).to_le_bytes());
        h[84..88].copy_from_slice(&(ENTRY as u32).to_le_bytes());
        h[88..92].copy_from_slice(&crc32(&table).to_le_bytes());
        let crc = crc32(&h[..92]);
        h[16..20].copy_from_slice(&crc.to_le_bytes());
        device.write(own, &h)?;
    }
    device.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Vec<u8>, Vec<Entry>) {
        let mut disk = vec![0; 200 * SECTOR];
        let entries = vec![
            Entry { kind: EFI_SYSTEM, id: [1; 16], start: 40, sectors: 20, name: "Start".into() },
            Entry { kind: LUXE_DATA, id: [2; 16], start: 60, sectors: 1, name: "Daten ü".into() },
        ];
        write(&mut disk, [9; 16], &entries).unwrap();
        (disk, entries)
    }

    #[test]
    fn crc_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn tables_can_be_read_back_from_either_copy() {
        let (mut disk, entries) = sample();
        assert_eq!(read(&mut disk).unwrap().unwrap(), entries);
        disk[2 * SECTOR + 33] ^= 1;
        assert_eq!(read(&mut disk).unwrap().unwrap(), entries);
        disk[199 * SECTOR + 50] ^= 1;
        assert_eq!(read(&mut disk).unwrap(), None);
    }

    #[test]
    fn partitions_must_fit() {
        let mut disk = vec![0; 200 * SECTOR];
        let mut entry =
            Entry { kind: LUXE_DATA, id: [0; 16], start: 33, sectors: 1, name: String::new() };
        assert!(write(&mut disk, [0; 16], &[entry.clone()]).is_err());
        entry.start = 160;
        entry.sectors = 7;
        assert!(write(&mut disk, [0; 16], &[entry.clone()]).is_ok());
        entry.sectors = 8;
        assert!(write(&mut disk, [0; 16], &[entry]).is_err());
        assert!(write(&mut vec![0; 20 * SECTOR], [0; 16], &[]).is_err());
        assert_eq!(read(&mut vec![0; 3 * SECTOR]).unwrap(), None);
    }
}
