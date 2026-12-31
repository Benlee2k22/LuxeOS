//! Creates the disk of Luxe OS: a GPT with a boot partition and one for files.

use std::collections::BTreeSet;
use std::path::Path;

use luxe_block::{BlockDevice, Partition, SECTOR, gpt};
use luxe_boot_protocol::choice::{self, Choice};
use luxe_fat32::{FormatOptions, Volume};

use luxe_package::INFO;

use crate::Result;
use crate::packages;
use crate::sparse::SparseDisk;

const MB: u64 = 1024 * 1024 / SECTOR as u64;
/// Partitions start on a 1 MB boundary.
const BOOT_START: u64 = MB;
const BOOT_SECTORS: u64 = 64 * MB;
const DATA_START: u64 = BOOT_START + BOOT_SECTORS;
const DATA_SECTORS: u64 = 512 * MB;
const DISK_SECTORS: u64 = DATA_START + DATA_SECTORS + MB;

// Fixed identifiers, so that the same source always gives the same image. The
// installer must create random ones.
const DISK_ID: [u8; 16] = *b"LUXE-OS\x40\x80DEVDISK";
const BOOT_ID: [u8; 16] = *b"LUXE-OS\x40\x80DEVBOOT";
const DATA_ID: [u8; 16] = *b"LUXE-OS\x40\x80DEVDATA";

/// Everything that goes on the boot partition.
pub struct Contents {
    /// Starts one of the two copies of the system.
    pub chooser: Vec<u8>,
    /// One copy of the system: paths and contents.
    pub files: Vec<(String, Vec<u8>)>,
}

impl Contents {
    /// Puts something else in the place of a file.
    pub fn replace(&mut self, path: &str, new: Vec<u8>) {
        self.files.retain(|(name, _)| name != path);
        self.files.push((path.into(), new));
    }
}

/// The folders above some files, each before those inside it.
fn folders(files: &[(String, Vec<u8>)]) -> BTreeSet<&str> {
    let parts =
        files.iter().flat_map(|(path, _)| path.match_indices('/').map(|(at, _)| &path[..at]));
    parts.collect()
}

pub fn create(contents: &Contents) -> Result<SparseDisk> {
    let mut disk = SparseDisk::new(DISK_SECTORS * SECTOR as u64);
    let entry = |kind, id, start, sectors, name: &str| gpt::Entry {
        kind,
        id,
        start,
        sectors,
        name: name.into(),
    };
    let entries = [
        entry(gpt::EFI_SYSTEM, BOOT_ID, BOOT_START, BOOT_SECTORS, "Luxe OS boot"),
        entry(gpt::LUXE_DATA, DATA_ID, DATA_START, DATA_SECTORS, "Luxe OS files"),
    ];
    gpt::write(&mut disk, DISK_ID, &entries).map_err(|e| format!("partition table: {e:?}"))?;

    let mut boot = format(&mut disk, &entries[0], "LUXE BOOT", 1)?;
    // The second copy is empty until the first update.
    let copy = choice::FOLDERS[0];
    let inside = folders(&contents.files).into_iter().map(|folder| format!("{copy}/{folder}"));
    for folder in ["EFI", "EFI/BOOT", "luxe"]
        .iter()
        .chain(&choice::FOLDERS)
        .map(|f| f.to_string())
        .chain(inside)
    {
        boot.create_folder(&folder).map_err(|e| format!("{folder}: {e:?}"))?;
    }
    write(&mut boot, "EFI/BOOT/BOOTX64.EFI", &contents.chooser)?;
    for (place, number) in choice::FILES.into_iter().zip([1, 0]) {
        write(&mut boot, place, &Choice { number, ..Choice::default() }.write())?;
    }
    for (path, file) in &contents.files {
        write(&mut boot, &format!("{copy}/{path}"), file)?;
    }
    let description = packages::describe_system(&contents.files)?;
    write(&mut boot, &format!("{copy}/{INFO}"), description.as_bytes())?;
    boot.flush().map_err(|e| format!("boot partition: {e:?}"))?;
    format(&mut disk, &entries[1], "LUXE FILES", 8)?;
    Ok(disk)
}

type OnDisk<'a> = Volume<Partition<&'a mut SparseDisk>>;

fn format<'a>(
    disk: &'a mut SparseDisk,
    entry: &gpt::Entry,
    label: &str,
    cluster: u8,
) -> Result<OnDisk<'a>> {
    let mut partition =
        Partition::new(disk, entry.start, entry.sectors).ok_or("a partition does not fit")?;
    let id = u32::from_le_bytes(*entry.id.last_chunk().expect("16 bytes"));
    let options = FormatOptions { label, id, cluster, start: entry.start as u32 };
    luxe_fat32::format(&mut partition, &options).map_err(|e| format!("{label}: {e:?}"))?;
    Ok(Volume::mount(partition).map_err(|e| format!("{label}: {e:?}"))?)
}

fn write<D: BlockDevice>(volume: &mut Volume<D>, path: &str, data: &[u8]) -> Result<()> {
    let node = volume.open(path, true).map_err(|e| format!("{path}: {e:?}"))?;
    let result = volume.write(node, 0, data);
    volume.close(node);
    Ok(result.map_err(|e| format!("{path}: {e:?}"))?)
}

pub fn partitions(disk: &mut SparseDisk) -> Result<Vec<gpt::Entry>> {
    let entries = gpt::read(disk).map_err(|e| format!("partition table: {e:?}"))?;
    Ok(entries.unwrap_or_default())
}

/// Finds the partition with the files of the user.
fn data_partition(disk: &mut SparseDisk) -> Result<Option<gpt::Entry>> {
    Ok(partitions(disk)?.into_iter().find(|entry| entry.kind == gpt::LUXE_DATA))
}

pub fn partition_contents(disk: &mut SparseDisk, entry: &gpt::Entry) -> Result<Vec<u8>> {
    let mut bytes = vec![0; entry.sectors as usize * SECTOR];
    disk.read(entry.start, &mut bytes).map_err(|e| format!("{}: {e:?}", entry.name))?;
    Ok(bytes)
}

/// Copies the files of the user from an older disk. Returns whether there were
/// any. Changes nothing if they do not fit exactly.
pub fn keep_files(new: &mut SparseDisk, old: &mut SparseDisk) -> Result<bool> {
    let Some(from) = data_partition(old)? else { return Ok(false) };
    let to = data_partition(new)?.ok_or("the new disk has no partition for files")?;
    if from.sectors != to.sectors {
        return Err("the partition for files has another size now".into());
    }
    let mut buffer = vec![0; MB as usize * SECTOR];
    for offset in (0..from.sectors).step_by(MB as usize) {
        let piece = &mut buffer[..(from.sectors - offset).min(MB) as usize * SECTOR];
        old.read(from.start + offset, piece).map_err(|e| format!("old disk: {e:?}"))?;
        new.write(to.start + offset, piece).map_err(|e| format!("new disk: {e:?}"))?;
    }
    Ok(true)
}

/// Reads a file of the user from a disk.
pub fn read_file(disk: &mut SparseDisk, path: &str) -> Result<Vec<u8>> {
    let entry = data_partition(disk)?.ok_or("there is no partition for files")?;
    let partition =
        Partition::new(disk, entry.start, entry.sectors).ok_or("a partition does not fit")?;
    let explain = |e| format!("{path}: {e:?}");
    let mut volume = Volume::mount(partition).map_err(explain)?;
    let node = volume.open(path, false).map_err(explain)?;
    let size = volume.info(node).map_err(explain)?.size;
    let mut data = vec![0; size as usize];
    volume.read(node, 0, &mut data).map_err(explain)?;
    Ok(data)
}

pub fn save(disk: &SparseDisk, path: &Path) -> Result<()> {
    disk.write_raw(path).map_err(|e| {
        format!("cannot write {}: {e}. Is the virtual machine still running?", path.display())
            .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_move_to_a_new_disk() {
        let contents = Contents {
            chooser: vec![1; 700],
            files: vec![("kernel.elf".into(), vec![2; 9000]), ("a/b/c".into(), vec![3; 10])],
        };
        let mut old = create(&contents).unwrap();
        let entry = data_partition(&mut old).unwrap().unwrap();
        let partition = Partition::new(&mut old, entry.start, entry.sectors).unwrap();
        let mut volume = Volume::mount(partition).unwrap();
        write(&mut volume, "My note.txt", b"keep me").unwrap();
        let mut new = create(&contents).unwrap();
        assert!(read_file(&mut new, "My note.txt").is_err());
        assert!(keep_files(&mut new, &mut old).unwrap());
        assert_eq!(read_file(&mut new, "My note.txt").unwrap(), b"keep me");
        // Disks from before version 0.0.4 have no such partition.
        assert!(!keep_files(&mut new, &mut SparseDisk::new(1 << 26)).unwrap());
    }
}
