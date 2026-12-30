use alloc::vec;

use luxe_block::BlockDevice;

use crate::{END_OF_CHAIN, Error, MAX_CLUSTERS, MIN_CLUSTERS, ROOT_CLUSTER, Result, SECTOR, names};

const RESERVED: u64 = 32;
const COPIES: u64 = 2;

pub struct FormatOptions<'a> {
    /// At most 11 characters.
    pub label: &'a str,
    pub id: u32,
    /// Sectors per cluster, a power of two up to 128.
    pub cluster: u8,
    /// Where the volume starts on its disk. Only old BIOS systems use this.
    pub start: u32,
}

/// Creates an empty volume. The old contents become unreachable.
pub fn format<D: BlockDevice>(disk: &mut D, options: &FormatOptions) -> Result<()> {
    let sectors = disk.sectors().min(u64::from(u32::MAX));
    let cluster = u64::from(options.cluster);
    if !cluster.is_power_of_two() {
        return Err(Error::NotFat32);
    }
    let mut table = 1;
    let clusters = loop {
        let data = sectors.checked_sub(RESERVED + COPIES * table).ok_or(Error::NoSpace)?;
        let clusters = data / cluster;
        let needed = ((clusters + 2) * 4).div_ceil(SECTOR);
        if needed <= table {
            break clusters;
        }
        table = needed;
    };
    if !(MIN_CLUSTERS..=MAX_CLUSTERS).contains(&clusters) {
        return Err(Error::NoSpace);
    }

    // The tables and the root folder start empty.
    let used = RESERVED + COPIES * table + cluster;
    let zeros = vec![0; 128 * SECTOR as usize];
    for first in (0..used).step_by(128) {
        let count = (used - first).min(128);
        disk.write(first, &zeros[..(count * SECTOR) as usize])?;
    }
    let mut start = vec![0; SECTOR as usize];
    for (slot, value) in
        start.as_chunks_mut::<4>().0.iter_mut().zip([END_OF_CHAIN, u32::MAX >> 4, u32::MAX >> 4])
    {
        *slot = value.to_le_bytes();
    }
    for copy in 0..COPIES {
        disk.write(RESERVED + copy * table, &start)?;
    }

    let mut label = [b' '; 11];
    for (slot, c) in label.iter_mut().zip(options.label.bytes()) {
        *slot = if names::is_short_character(c) || c == b' ' { c } else { b'_' };
    }
    let mut root = vec![0; SECTOR as usize];
    root[..11].copy_from_slice(&label);
    root[11] = 0x08; // Volume label.
    disk.write(RESERVED + COPIES * table, &root)?;

    let mut info = vec![0; SECTOR as usize];
    info[..4].copy_from_slice(b"RRaA");
    info[484..488].copy_from_slice(b"rrAa");
    info[488..492].copy_from_slice(&(clusters as u32 - 1).to_le_bytes());
    info[492..496].copy_from_slice(&(ROOT_CLUSTER + 1).to_le_bytes());
    info[510..].copy_from_slice(&[0x55, 0xaa]);

    let mut b = vec![0; SECTOR as usize];
    b[..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
    b[3..11].copy_from_slice(b"LUXEOS  ");
    b[11..13].copy_from_slice(&(SECTOR as u16).to_le_bytes());
    b[13] = options.cluster;
    b[14..16].copy_from_slice(&(RESERVED as u16).to_le_bytes());
    b[16] = COPIES as u8;
    b[21] = 0xf8; // Fixed disk.
    b[24..26].copy_from_slice(&63u16.to_le_bytes());
    b[26..28].copy_from_slice(&255u16.to_le_bytes());
    b[28..32].copy_from_slice(&options.start.to_le_bytes());
    b[32..36].copy_from_slice(&(sectors as u32).to_le_bytes());
    b[36..40].copy_from_slice(&(table as u32).to_le_bytes());
    b[44..48].copy_from_slice(&ROOT_CLUSTER.to_le_bytes());
    b[48..50].copy_from_slice(&1u16.to_le_bytes()); // Info sector.
    b[50..52].copy_from_slice(&6u16.to_le_bytes()); // Backup of the first two.
    b[64] = 0x80;
    b[66] = 0x29;
    b[67..71].copy_from_slice(&options.id.to_le_bytes());
    b[71..82].copy_from_slice(&label);
    b[82..90].copy_from_slice(b"FAT32   ");
    b[90..92].copy_from_slice(&[0xeb, 0xfe]); // Old BIOS systems stop here.
    b[510..].copy_from_slice(&[0x55, 0xaa]);
    for at in [6, 0] {
        disk.write(at + 1, &info)?;
        disk.write(at, &b)?;
    }
    disk.flush()?;
    Ok(())
}
