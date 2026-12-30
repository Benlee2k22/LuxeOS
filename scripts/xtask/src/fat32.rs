//! Writes a new FAT32 volume that holds a fixed set of files.
//!
//! This is all the disk image needs: short names, no later changes, every
//! file in one piece. The volume passes `fsck.fat` without remarks.

use crate::Result;

const SECTOR: usize = 512;
const RESERVED_SECTORS: usize = 32;
const FAT_COPIES: usize = 2;
const ENTRY: usize = 32;
const ROOT: u32 = 2;
const END_OF_CHAIN: u32 = 0x0fff_ffff;
/// Volumes with fewer clusters are FAT16 by definition.
const MIN_CLUSTERS: usize = 65525;
const DIRECTORY: u8 = 0x10;
const ARCHIVE: u8 = 0x20;
const VOLUME_LABEL: u8 = 0x08;
/// 1 January 2026. A fixed date keeps images reproducible.
const DATE: u16 = (2026 - 1980) << 9 | 1 << 5 | 1;

pub enum Node<'a> {
    File(&'a str, &'a [u8]),
    Folder(&'a str, &'a [Node<'a>]),
}

struct Volume<'a> {
    bytes: &'a mut [u8],
    fat: Vec<u32>,
    data_start: usize,
    clusters: usize,
}

/// Formats `bytes` with one sector per cluster and writes `tree` to it.
pub fn write(bytes: &mut [u8], label: &str, first_sector: u32, tree: &[Node]) -> Result<()> {
    let sectors = bytes.len() / SECTOR;
    let mut fat_sectors = 1;
    let clusters = loop {
        let clusters = sectors
            .checked_sub(RESERVED_SECTORS + FAT_COPIES * fat_sectors)
            .filter(|&n| n >= MIN_CLUSTERS)
            .ok_or("the partition is too small for FAT32")?;
        let needed = ((clusters + 2) * 4).div_ceil(SECTOR);
        if needed <= fat_sectors {
            break clusters;
        }
        fat_sectors = needed;
    };

    bytes.fill(0);
    let data_start = (RESERVED_SECTORS + FAT_COPIES * fat_sectors) * SECTOR;
    let mut volume = Volume { bytes, fat: vec![0x0fff_fff8, END_OF_CHAIN], data_start, clusters };
    let root = volume.allocate(folder_size(tree.len() + 1))?;
    debug_assert_eq!(root, ROOT);
    let label = short_name(label, "")?;
    volume.write_folder(root, tree, vec![entry(label, VOLUME_LABEL, 0, 0)])?;

    let fat: Vec<u8> = volume.fat.iter().flat_map(|value| value.to_le_bytes()).collect();
    for copy in 0..FAT_COPIES {
        let at = (RESERVED_SECTORS + copy * fat_sectors) * SECTOR;
        volume.bytes[at..at + fat.len()].copy_from_slice(&fat);
    }

    let next_free = volume.fat.len();
    let free = clusters + 2 - next_free;
    let boot = boot_sector(sectors as u32, fat_sectors as u32, first_sector, label);
    let info = info_sector(free as u32, next_free as u32);
    // The specification asks for a backup of both at sector 6.
    for at in [0, 6] {
        volume.bytes[at * SECTOR..][..SECTOR].copy_from_slice(&boot);
        volume.bytes[(at + 1) * SECTOR..][..SECTOR].copy_from_slice(&info);
    }
    Ok(())
}

fn folder_size(entries: usize) -> usize {
    entries * ENTRY
}

impl Volume<'_> {
    /// Reserves clusters in one piece and returns the first.
    fn allocate(&mut self, size: usize) -> Result<u32> {
        let count = size.div_ceil(SECTOR).max(1);
        let first = self.fat.len();
        if first + count > self.clusters + 2 {
            return Err("the files do not fit on the disk image".into());
        }
        self.fat.extend((first + 1..first + count).map(|next| next as u32));
        self.fat.push(END_OF_CHAIN);
        Ok(first as u32)
    }

    fn store(&mut self, cluster: u32, data: &[u8]) {
        let at = self.data_start + (cluster as usize - 2) * SECTOR;
        self.bytes[at..at + data.len()].copy_from_slice(data);
    }

    fn write_folder(
        &mut self,
        cluster: u32,
        nodes: &[Node],
        mut entries: Vec<[u8; ENTRY]>,
    ) -> Result<()> {
        // The parent of a first-level folder is written as 0, not as ROOT.
        let own = if cluster == ROOT { 0 } else { cluster };
        for node in nodes {
            match *node {
                Node::File(name, data) => {
                    // An empty file has no clusters.
                    let first = if data.is_empty() { 0 } else { self.allocate(data.len())? };
                    if first != 0 {
                        self.store(first, data);
                    }
                    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
                    let size = u32::try_from(data.len())?;
                    entries.push(entry(short_name(stem, extension)?, ARCHIVE, first, size));
                }
                Node::Folder(name, children) => {
                    let first = self.allocate(folder_size(children.len() + 2))?;
                    let links = vec![
                        entry(*b".          ", DIRECTORY, first, 0),
                        entry(*b"..         ", DIRECTORY, own, 0),
                    ];
                    self.write_folder(first, children, links)?;
                    entries.push(entry(short_name(name, "")?, DIRECTORY, first, 0));
                }
            }
        }
        self.store(cluster, entries.as_flattened());
        Ok(())
    }
}

fn short_name(stem: &str, extension: &str) -> Result<[u8; 11]> {
    let allowed = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || " -_".contains(c);
    let valid = !stem.is_empty() && stem.chars().chain(extension.chars()).all(allowed);
    // A volume label may use all 11 characters.
    let stem_limit = if extension.is_empty() { 11 } else { 8 };
    if !valid || stem.len() > stem_limit || extension.len() > 3 {
        return Err(format!("'{stem}.{extension}' is not a valid short file name").into());
    }
    let mut name = [b' '; 11];
    name[..stem.len()].copy_from_slice(stem.as_bytes());
    name[8..8 + extension.len()].copy_from_slice(extension.as_bytes());
    Ok(name)
}

fn entry(name: [u8; 11], attributes: u8, cluster: u32, size: u32) -> [u8; ENTRY] {
    let mut e = [0; ENTRY];
    let [low0, low1, high0, high1] = cluster.to_le_bytes();
    e[..11].copy_from_slice(&name);
    e[11] = attributes;
    e[16..18].copy_from_slice(&DATE.to_le_bytes()); // Created.
    e[18..20].copy_from_slice(&DATE.to_le_bytes()); // Last opened.
    e[20..22].copy_from_slice(&[high0, high1]);
    e[24..26].copy_from_slice(&DATE.to_le_bytes()); // Last changed.
    e[26..28].copy_from_slice(&[low0, low1]);
    e[28..32].copy_from_slice(&size.to_le_bytes());
    e
}

fn boot_sector(sectors: u32, fat_sectors: u32, first_sector: u32, label: [u8; 11]) -> [u8; SECTOR] {
    let mut b = [0; SECTOR];
    b[..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
    b[3..11].copy_from_slice(b"LUXEOS  ");
    b[11..13].copy_from_slice(&(SECTOR as u16).to_le_bytes());
    b[13] = 1; // Sectors per cluster.
    b[14..16].copy_from_slice(&(RESERVED_SECTORS as u16).to_le_bytes());
    b[16] = FAT_COPIES as u8;
    b[21] = 0xf8; // Fixed disk.
    b[24..26].copy_from_slice(&63u16.to_le_bytes());
    b[26..28].copy_from_slice(&255u16.to_le_bytes());
    b[28..32].copy_from_slice(&first_sector.to_le_bytes());
    b[32..36].copy_from_slice(&sectors.to_le_bytes());
    b[36..40].copy_from_slice(&fat_sectors.to_le_bytes());
    b[44..48].copy_from_slice(&ROOT.to_le_bytes());
    b[48..50].copy_from_slice(&1u16.to_le_bytes()); // Info sector.
    b[50..52].copy_from_slice(&6u16.to_le_bytes()); // Backup boot sector.
    b[64] = 0x80;
    b[66] = 0x29;
    b[67..71].copy_from_slice(b"EXUL");
    b[71..82].copy_from_slice(&label);
    b[82..90].copy_from_slice(b"FAT32   ");
    b[90..92].copy_from_slice(&[0xeb, 0xfe]); // Old BIOS systems stop here.
    b[510..].copy_from_slice(&[0x55, 0xaa]);
    b
}

fn info_sector(free: u32, next_free: u32) -> [u8; SECTOR] {
    let mut s = [0; SECTOR];
    s[..4].copy_from_slice(b"RRaA");
    s[484..488].copy_from_slice(b"rrAa");
    s[488..492].copy_from_slice(&free.to_le_bytes());
    s[492..496].copy_from_slice(&next_free.to_le_bytes());
    s[510..].copy_from_slice(&[0x55, 0xaa]);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    /// Follows the allocation table, independent of how files were stored.
    fn read_chain(volume: &[u8], first: u32) -> Vec<u8> {
        let fat = RESERVED_SECTORS * SECTOR;
        let data = fat + FAT_COPIES * u32_at(volume, 36) as usize * SECTOR;
        let (mut cluster, mut out) = (first, Vec::new());
        while cluster < 0x0fff_fff8 {
            out.extend(&volume[data + (cluster as usize - 2) * SECTOR..][..SECTOR]);
            cluster = u32_at(volume, fat + cluster as usize * 4);
        }
        out
    }

    fn find(folder: &[u8], name: &[u8; 11]) -> (u32, usize) {
        let e = folder.as_chunks::<ENTRY>().0.iter().find(|e| e[..11] == *name).unwrap();
        let cluster = u32::from(e[20]) << 16 | u32::from(e[21]) << 24;
        (cluster | u32::from(e[26]) | u32::from(e[27]) << 8, u32_at(e, 28) as usize)
    }

    #[test]
    fn files_can_be_read_back() {
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let mut bytes = vec![0xff; 40 * 1024 * 1024];
        let tree = [
            Node::Folder("A", &[Node::Folder("B", &[Node::File("C.BIN", &data)])]),
            Node::File("EMPTY", b""),
        ];
        write(&mut bytes, "TEST", 2048, &tree).unwrap();

        let root = read_chain(&bytes, ROOT);
        assert_eq!(find(&root, b"EMPTY      "), (0, 0));
        let (a, _) = find(&root, b"A          ");
        let a_entries = read_chain(&bytes, a);
        assert_eq!(find(&a_entries, b"..         ").0, 0);
        let (b, _) = find(&a_entries, b"B          ");
        let b_entries = read_chain(&bytes, b);
        assert_eq!(find(&b_entries, b"..         ").0, a);
        let (file, size) = find(&b_entries, b"C       BIN");
        assert_eq!(read_chain(&bytes, file)[..size], data);
    }

    #[test]
    fn impossible_requests_are_errors() {
        assert!(write(&mut vec![0; 1024 * 1024], "X", 0, &[]).is_err());
        let mut bytes = vec![0; 40 * 1024 * 1024];
        let big = vec![0; 41 * 1024 * 1024];
        assert!(write(&mut bytes, "X", 0, &[Node::File("BIG", &big)]).is_err());
        assert!(write(&mut bytes, "X", 0, &[Node::File("lower.txt", b"")]).is_err());
    }
}
