//! Creates a bootable GPT disk image with one FAT32 EFI system partition.

use std::path::Path;

use crate::Result;
use crate::fat32::{self, Node};

const SECTOR: usize = 512;
const DISK_SECTORS: u64 = 64 * 1024 * 1024 / SECTOR as u64;
/// Partitions start on a 1 MiB boundary.
const PARTITION_START: u64 = 2048;
const PARTITION_END: u64 = DISK_SECTORS - 2048 - 1;
const ENTRY_COUNT: usize = 128;
const ENTRY_SIZE: usize = 128;
const TABLE_SECTORS: u64 = (ENTRY_COUNT * ENTRY_SIZE / SECTOR) as u64;

/// C12A7328-F81F-11D2-BA4B-00A0C93EC93B, stored in GPT byte order.
const EFI_SYSTEM_PARTITION: [u8; 16] = [
    0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
];
// Fixed identifiers, so that the same source always gives the same image. The
// installer must create random ones.
const DISK_ID: [u8; 16] = *b"LUXE-OS\x40\x80DEVDISK";
const PARTITION_ID: [u8; 16] = *b"LUXE-OS\x40\x80DEVBOOT";

pub fn create(path: &Path, bootloader: &[u8], kernel: &[u8], programs: &[u8]) -> Result<()> {
    let mut disk = vec![0; DISK_SECTORS as usize * SECTOR];
    write_partition_table(&mut disk);
    let start = PARTITION_START as usize * SECTOR;
    let end = (PARTITION_END as usize + 1) * SECTOR;
    let tree = [
        Node::Folder("EFI", &[Node::Folder("BOOT", &[Node::File("BOOTX64.EFI", bootloader)])]),
        Node::Folder(
            "LUXE",
            &[Node::File("KERNEL.ELF", kernel), Node::File("PROGRAMS.LXA", programs)],
        ),
    ];
    fat32::write(&mut disk[start..end], "LUXE OS", PARTITION_START as u32, &tree)?;
    std::fs::write(path, disk).map_err(|e| {
        format!("cannot write {}: {e}. Is the virtual machine still running?", path.display())
    })?;
    Ok(())
}

/// Packs programs for the bootloader. `bootloader/protocol/src/archive.rs`
/// describes the format.
pub fn archive(files: &[(&str, Vec<u8>)]) -> Result<Vec<u8>> {
    const ENTRY: usize = 40;
    let mut out = b"LXA1".to_vec();
    out.extend(u32::try_from(files.len())?.to_le_bytes());
    let mut offset = out.len() + files.len() * ENTRY;
    for (name, contents) in files {
        let mut padded = [0; 32];
        padded
            .get_mut(..name.len())
            .ok_or("a program name is too long")?
            .copy_from_slice(name.as_bytes());
        out.extend(padded);
        out.extend(u32::try_from(offset)?.to_le_bytes());
        out.extend(u32::try_from(contents.len())?.to_le_bytes());
        offset += contents.len();
    }
    files.iter().for_each(|(_, contents)| out.extend(contents));
    Ok(out)
}

fn write_partition_table(disk: &mut [u8]) {
    // Protective MBR: tells old tools that the disk is in use.
    disk[446..462].copy_from_slice(&[0, 0, 2, 0, 0xee, 0xff, 0xff, 0xff, 1, 0, 0, 0, 0, 0, 0, 0]);
    disk[458..462].copy_from_slice(&((DISK_SECTORS - 1) as u32).to_le_bytes());
    disk[510..512].copy_from_slice(&[0x55, 0xaa]);

    let mut table = vec![0; ENTRY_COUNT * ENTRY_SIZE];
    table[..16].copy_from_slice(&EFI_SYSTEM_PARTITION);
    table[16..32].copy_from_slice(&PARTITION_ID);
    table[32..40].copy_from_slice(&PARTITION_START.to_le_bytes());
    table[40..48].copy_from_slice(&PARTITION_END.to_le_bytes());
    for (slot, unit) in
        table[56..128].as_chunks_mut::<2>().0.iter_mut().zip("Luxe OS boot".encode_utf16())
    {
        slot.copy_from_slice(&unit.to_le_bytes());
    }

    let last = DISK_SECTORS - 1;
    for (own, other, table_at) in [(1, last, 2), (last, 1, last - TABLE_SECTORS)] {
        let at = table_at as usize * SECTOR;
        disk[at..at + table.len()].copy_from_slice(&table);
        let at = own as usize * SECTOR;
        disk[at..at + 92].copy_from_slice(&header(own, other, table_at, crc32(&table)));
    }
}

fn header(own: u64, other: u64, table_at: u64, table_crc: u32) -> [u8; 92] {
    let mut h = [0; 92];
    h[..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&92u32.to_le_bytes());
    h[24..32].copy_from_slice(&own.to_le_bytes());
    h[32..40].copy_from_slice(&other.to_le_bytes());
    h[40..48].copy_from_slice(&(2 + TABLE_SECTORS).to_le_bytes());
    h[48..56].copy_from_slice(&(DISK_SECTORS - 2 - TABLE_SECTORS).to_le_bytes());
    h[56..72].copy_from_slice(&DISK_ID);
    h[72..80].copy_from_slice(&table_at.to_le_bytes());
    h[80..84].copy_from_slice(&(ENTRY_COUNT as u32).to_le_bytes());
    h[84..88].copy_from_slice(&(ENTRY_SIZE as u32).to_le_bytes());
    h[88..92].copy_from_slice(&table_crc.to_le_bytes());
    let crc = crc32(&h);
    h[16..20].copy_from_slice(&crc.to_le_bytes());
    h
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| (crc >> 1) ^ (0xedb8_8320 * (crc & 1)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }
}
