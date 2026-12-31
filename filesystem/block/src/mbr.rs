//! The old partition table, which most USB sticks have.

use alloc::vec::Vec;

use crate::{BlockDevice, Result, SECTOR};

/// Reads the partitions with FAT32: first sector and number of sectors. Empty if
/// there is no table.
pub fn fat32_partitions<D: BlockDevice>(device: &mut D) -> Result<Vec<(u64, u64)>> {
    const FAT32: [u8; 2] = [0x0b, 0x0c];
    let mut sector = [0; SECTOR];
    device.read(0, &mut sector)?;
    if sector[510..] != [0x55, 0xaa] {
        return Ok(Vec::new());
    }
    let number = |b: &[u8]| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let all = device.sectors();
    let entries = sector[446..510].as_chunks::<16>().0.iter();
    Ok(entries
        // Anything else in the first byte means that this is no table.
        .filter(|entry| matches!(entry[0], 0 | 0x80) && FAT32.contains(&entry[4]))
        .map(|entry| (number(&entry[8..12]), number(&entry[12..16])))
        .filter(|&(start, sectors)| start > 0 && sectors > 0 && start + sectors <= all)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_good_entries_count() {
        let mut disk = vec![0; 100 * SECTOR];
        assert_eq!(fat32_partitions(&mut disk), Ok(vec![]));
        disk[510..512].copy_from_slice(&[0x55, 0xaa]);
        let mut entry = |index: usize, kind: u8, start: u32, sectors: u32| {
            let at = 446 + index * 16;
            disk[at + 4] = kind;
            disk[at + 8..at + 12].copy_from_slice(&start.to_le_bytes());
            disk[at + 12..at + 16].copy_from_slice(&sectors.to_le_bytes());
        };
        entry(0, 0x0c, 10, 50);
        entry(1, 0x07, 60, 10);
        entry(2, 0x0b, 70, 31);
        entry(3, 0x0b, 70, 30);
        assert_eq!(fat32_partitions(&mut disk), Ok(vec![(10, 50), (70, 30)]));
    }
}
