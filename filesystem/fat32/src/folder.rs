//! Entries in folders.

use alloc::string::String;
use alloc::vec::Vec;
use core::ops::ControlFlow;

use luxe_block::BlockDevice;

use crate::names::{self, LongName, same_name};
use crate::volume::Volume;
use crate::{ENTRY, Error, ROOT_CLUSTER, Result, Timestamp, u16_at, u32_at};

const FOLDER: u8 = 0x10;
const LABEL: u8 = 0x08;
const LONG_NAME: u8 = 0x0f;
const ARCHIVE: u8 = 0x20;
const DELETED: u8 = 0xe5;

/// A file or folder as its folder describes it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    short: [u8; 11],
    pub folder: bool,
    /// First cluster, or 0 for an empty file.
    pub first: u32,
    pub size: u32,
    pub modified: Timestamp,
    /// Position of the short entry on the volume, in bytes.
    pub at: u64,
    /// Positions of the entries that hold the long name.
    long_at: Vec<u64>,
}

/// What a new entry says besides its name.
pub struct Contents {
    pub folder: bool,
    pub first: u32,
    pub size: u32,
}

fn short_entry(short: [u8; 11], contents: &Contents, now: Timestamp) -> [u8; ENTRY] {
    let mut e = [0; ENTRY];
    e[..11].copy_from_slice(&short);
    e[11] = if contents.folder { FOLDER } else { ARCHIVE };
    e[14..16].copy_from_slice(&now.time.to_le_bytes()); // Created.
    e[16..18].copy_from_slice(&now.date.to_le_bytes());
    e[18..20].copy_from_slice(&now.date.to_le_bytes()); // Last opened.
    e[22..24].copy_from_slice(&now.time.to_le_bytes()); // Last changed.
    e[24..26].copy_from_slice(&now.date.to_le_bytes());
    let [low0, low1, high0, high1] = contents.first.to_le_bytes();
    e[20..22].copy_from_slice(&[high0, high1]);
    e[26..28].copy_from_slice(&[low0, low1]);
    e[28..32].copy_from_slice(&contents.size.to_le_bytes());
    e
}

impl<D: BlockDevice> Volume<D> {
    /// Calls `visit` with each slot of a folder and its position, up to the end
    /// mark. Returns early if `visit` says so.
    fn for_slots<R>(
        &mut self,
        folder: u32,
        mut visit: impl FnMut(&[u8; ENTRY], u64) -> ControlFlow<R>,
    ) -> Result<Option<R>> {
        let mut cluster = Some(folder);
        let mut data = alloc::vec![0; self.cluster_bytes() as usize];
        let mut steps = 0;
        while let Some(number) = cluster {
            let start = self.position(number)?;
            self.read_bytes(start, &mut data)?;
            for (index, slot) in data.as_chunks::<ENTRY>().0.iter().enumerate() {
                if let ControlFlow::Break(result) = visit(slot, start + (index * ENTRY) as u64) {
                    return Ok(Some(result));
                }
            }
            cluster = self.next_cluster(number)?;
            // A folder has at most 65,536 entries. More means a loop.
            steps += 1;
            if steps * self.cluster_bytes() > 65_536 * ENTRY as u64 {
                return Err(Error::Damaged);
            }
        }
        Ok(None)
    }

    /// Calls `visit` with each file and folder in a folder.
    pub(crate) fn for_entries<R>(
        &mut self,
        folder: u32,
        mut visit: impl FnMut(Entry) -> ControlFlow<R>,
    ) -> Result<Option<R>> {
        let mut long = LongName::default();
        let mut long_at = Vec::new();
        let found = self.for_slots(folder, |slot, at| {
            match slot[0] {
                0 => return ControlFlow::Break(None),
                DELETED => {
                    long = LongName::default();
                    long_at.clear();
                    return ControlFlow::Continue(());
                }
                _ => {}
            }
            if slot[11] & 0x3f == LONG_NAME {
                if slot[0] & 0x40 != 0 {
                    long_at.clear();
                }
                long.push(slot);
                long_at.push(at);
                return ControlFlow::Continue(());
            }
            let mut short = [0; 11];
            short.copy_from_slice(&slot[..11]);
            let name = long.take(&short);
            let long_at = core::mem::take(&mut long_at);
            if slot[11] & LABEL != 0 || slot[0] == b'.' {
                return ControlFlow::Continue(());
            }
            let entry = Entry {
                long_at: if name.is_some() { long_at } else { Vec::new() },
                name: name.unwrap_or_else(|| names::show_short(&short, slot[12])),
                short,
                folder: slot[11] & FOLDER != 0,
                first: u32::from(u16_at(slot, 20)) << 16 | u32::from(u16_at(slot, 26)),
                size: u32_at(slot, 28),
                modified: Timestamp { time: u16_at(slot, 22), date: u16_at(slot, 24) },
                at,
            };
            visit(entry).map_break(Some)
        })?;
        Ok(found.flatten())
    }

    pub(crate) fn find_in(&mut self, folder: u32, name: &str) -> Result<Option<Entry>> {
        self.for_entries(folder, |entry| {
            let matches = same_name(&entry.name, name)
                || same_name(&names::show_short(&entry.short, 0), name);
            if matches { ControlFlow::Break(entry) } else { ControlFlow::Continue(()) }
        })
    }

    pub(crate) fn is_folder_empty(&mut self, folder: u32) -> Result<bool> {
        Ok(self.for_entries(folder, |_| ControlFlow::Break(()))?.is_none())
    }

    /// Adds an entry. The caller has checked that the name is valid and free.
    /// Returns the position of the short entry.
    pub(crate) fn add_entry(
        &mut self,
        folder: u32,
        name: &str,
        contents: &Contents,
    ) -> Result<u64> {
        let mut used = Vec::new();
        self.for_entries(folder, |entry| {
            used.push(entry.short);
            ControlFlow::<()>::Continue(())
        })?;
        let mut new = Vec::new();
        let short = match names::exact_short(name) {
            Some(short) if !used.contains(&short) => short,
            _ => {
                let short = names::make_short(name, |s| used.contains(s)).ok_or(Error::NoSpace)?;
                new = names::long_entries(name, &short);
                short
            }
        };
        new.push(short_entry(short, contents, self.now));

        let (places, after) = self.find_free_slots(folder, new.len())?;
        // Move the end mark first, in case the next slot holds old data.
        if let Some(after) = after {
            self.write_bytes(after, &[0; ENTRY])?;
        }
        for (entry, &at) in new.iter().zip(&places) {
            self.write_bytes(at, entry)?;
        }
        places.last().copied().ok_or(Error::Damaged)
    }

    /// Finds neighbouring free slots and makes the folder longer if needed. If
    /// they reach past the end mark, also returns where it has to go.
    fn find_free_slots(&mut self, folder: u32, count: usize) -> Result<(Vec<u64>, Option<u64>)> {
        let mut places = Vec::new();
        let mut ended = false;
        let after = self.for_slots(folder, |slot, at| {
            if places.len() == count {
                return ControlFlow::Break(ended.then_some(at));
            }
            ended |= slot[0] == 0;
            if ended || slot[0] == DELETED {
                places.push(at);
            } else {
                places.clear();
            }
            ControlFlow::Continue(())
        })?;
        if places.len() == count {
            return Ok((places, after.flatten()));
        }
        // New clusters are filled with zeros, which are end marks.
        let last = self.last_cluster(folder)?;
        let mut previous = last;
        while places.len() < count {
            previous = self.allocate_zeroed(previous)?;
            let start = self.position(previous)?;
            let slots = self.cluster_bytes() / ENTRY as u64;
            places.extend((0..slots).map(|slot| start + slot * ENTRY as u64));
        }
        places.truncate(count);
        Ok((places, None))
    }

    /// Removes the entry, but not the contents.
    pub(crate) fn remove_entry(&mut self, entry: &Entry) -> Result<()> {
        // Without its short entry, the rest of the name means nothing.
        for &at in [entry.at].iter().chain(&entry.long_at) {
            self.write_bytes(at, &[DELETED])?;
        }
        Ok(())
    }

    /// Changes size, first cluster and date of a file.
    pub(crate) fn update_entry(&mut self, at: u64, first: u32, size: u32) -> Result<()> {
        let mut e = [0; ENTRY];
        self.read_bytes(at, &mut e)?;
        let [low0, low1, high0, high1] = first.to_le_bytes();
        e[20..22].copy_from_slice(&[high0, high1]);
        e[26..28].copy_from_slice(&[low0, low1]);
        e[28..32].copy_from_slice(&size.to_le_bytes());
        let now = self.now;
        e[18..20].copy_from_slice(&now.date.to_le_bytes());
        e[22..24].copy_from_slice(&now.time.to_le_bytes());
        e[24..26].copy_from_slice(&now.date.to_le_bytes());
        self.write_bytes(at, &e)
    }

    /// Writes the links to itself and its parent into a new folder.
    pub(crate) fn write_links(&mut self, folder: u32, parent: u32) -> Result<()> {
        let link = |name: &[u8], first: u32| {
            let mut short = [b' '; 11];
            short[..name.len()].copy_from_slice(name);
            short_entry(short, &Contents { folder: true, first, size: 0 }, self.now)
        };
        // The root is written as 0, not with its real number.
        let parent = if parent == ROOT_CLUSTER { 0 } else { parent };
        let links = [link(b".", folder), link(b"..", parent)];
        let start = self.position(folder)?;
        self.write_bytes(start, links.as_flattened())
    }
}
