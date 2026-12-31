use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::ControlFlow;

use luxe_block::BlockDevice;

use crate::folder::{Contents, Entry};
use crate::{
    END_OF_CHAIN, Error, MAX_CLUSTERS, MIN_CLUSTERS, ROOT_CLUSTER, Result, SECTOR, Timestamp,
    is_valid_name, u16_at, u32_at,
};

/// An open file or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeId(u64);

const ROOT: NodeId = NodeId(0);

/// State that all users of an open file share.
struct Node {
    first: u32,
    size: u32,
    folder: bool,
    modified: Timestamp,
    users: usize,
    /// Place of a cluster in the file and its number, to continue from there.
    recent: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub size: u64,
    pub folder: bool,
    pub modified: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub info: Info,
}

/// One sector of the allocation table in memory.
struct TablePart {
    sector: Option<u64>,
    data: [u8; SECTOR as usize],
    changed: bool,
}

impl TablePart {
    fn new() -> Self {
        Self { sector: None, data: [0; SECTOR as usize], changed: false }
    }
}

pub struct Volume<D> {
    disk: D,
    cluster_sectors: u64,
    /// First sector of the allocation table, sectors per copy, and copies.
    table: u64,
    table_sectors: u64,
    copies: u64,
    /// First sector of cluster 2.
    data: u64,
    clusters: u32,
    free: u32,
    /// Where the search for a free cluster starts.
    next_free: u32,
    open: BTreeMap<NodeId, Node>,
    pub(crate) now: Timestamp,
}

impl<D: BlockDevice> Volume<D> {
    pub fn mount(mut disk: D) -> Result<Self> {
        let mut b = [0; SECTOR as usize];
        disk.read(0, &mut b)?;
        let cluster_sectors = u64::from(b[13]);
        let reserved = u64::from(u16_at(&b, 14));
        let copies = u64::from(b[16]);
        let table_sectors = u64::from(u32_at(&b, 36));
        let sectors = u64::from(u32_at(&b, 32));
        let valid = b[510..] == [0x55, 0xaa]
            && u64::from(u16_at(&b, 11)) == SECTOR
            && cluster_sectors.is_power_of_two()
            && reserved > 0
            && (1..=4).contains(&copies)
            // Only FAT32 has zeros here.
            && u16_at(&b, 17) == 0
            && u16_at(&b, 22) == 0
            && u16_at(&b, 42) == 0
            && u32_at(&b, 44) == ROOT_CLUSTER
            && sectors <= disk.sectors();
        if !valid {
            return Err(Error::NotFat32);
        }
        let data = reserved + copies * table_sectors;
        let clusters = sectors.checked_sub(data).ok_or(Error::NotFat32)? / cluster_sectors;
        let covered = (table_sectors * SECTOR / 4).saturating_sub(2);
        if !(MIN_CLUSTERS..=MAX_CLUSTERS).contains(&clusters) || covered < clusters {
            return Err(Error::NotFat32);
        }
        let mut volume = Self {
            disk,
            cluster_sectors,
            table: reserved,
            table_sectors,
            copies,
            data,
            clusters: clusters as u32,
            free: 0,
            next_free: ROOT_CLUSTER,
            open: BTreeMap::new(),
            now: Timestamp::new(2026, 1, 1, 0, 0, 0),
        };
        volume.count_free()?;
        Ok(volume)
    }

    /// Sets the date and time for changes from now on.
    pub fn set_time(&mut self, now: Timestamp) {
        self.now = now;
    }

    pub fn into_inner(self) -> D {
        self.disk
    }

    pub fn total_bytes(&self) -> u64 {
        u64::from(self.clusters) * self.cluster_bytes()
    }

    pub fn free_bytes(&self) -> u64 {
        u64::from(self.free) * self.cluster_bytes()
    }

    pub fn flush(&mut self) -> Result<()> {
        // These two numbers are only hints for other systems.
        let mut info = [0; SECTOR as usize];
        self.disk.read(1, &mut info)?;
        if info[..4] == *b"RRaA" && info[484..488] == *b"rrAa" {
            let (free, next) = (self.free.to_le_bytes(), self.next_free.to_le_bytes());
            if info[488..492] != free || info[492..496] != next {
                info[488..492].copy_from_slice(&free);
                info[492..496].copy_from_slice(&next);
                self.disk.write(1, &info)?;
            }
        }
        Ok(self.disk.flush()?)
    }

    // Clusters and the allocation table.

    pub(crate) fn cluster_bytes(&self) -> u64 {
        self.cluster_sectors * SECTOR
    }

    fn is_cluster(&self, number: u32) -> bool {
        (ROOT_CLUSTER..ROOT_CLUSTER + self.clusters).contains(&number)
    }

    /// Position of a cluster on the volume, in bytes.
    pub(crate) fn position(&self, cluster: u32) -> Result<u64> {
        if !self.is_cluster(cluster) {
            return Err(Error::Damaged);
        }
        Ok((self.data + u64::from(cluster - ROOT_CLUSTER) * self.cluster_sectors) * SECTOR)
    }

    pub(crate) fn read_bytes(&mut self, at: u64, into: &mut [u8]) -> Result<()> {
        let mut done = 0;
        while done < into.len() {
            let sector = (at + done as u64) / SECTOR;
            let offset = ((at + done as u64) % SECTOR) as usize;
            let left = into.len() - done;
            let whole = left / SECTOR as usize * SECTOR as usize;
            if offset == 0 && whole > 0 {
                self.disk.read(sector, &mut into[done..done + whole])?;
                done += whole;
            } else {
                let mut data = [0; SECTOR as usize];
                self.disk.read(sector, &mut data)?;
                let size = left.min(SECTOR as usize - offset);
                into[done..done + size].copy_from_slice(&data[offset..offset + size]);
                done += size;
            }
        }
        Ok(())
    }

    pub(crate) fn write_bytes(&mut self, at: u64, from: &[u8]) -> Result<()> {
        let mut done = 0;
        while done < from.len() {
            let sector = (at + done as u64) / SECTOR;
            let offset = ((at + done as u64) % SECTOR) as usize;
            let left = from.len() - done;
            let whole = left / SECTOR as usize * SECTOR as usize;
            if offset == 0 && whole > 0 {
                self.disk.write(sector, &from[done..done + whole])?;
                done += whole;
            } else {
                let mut data = [0; SECTOR as usize];
                self.disk.read(sector, &mut data)?;
                let size = left.min(SECTOR as usize - offset);
                data[offset..offset + size].copy_from_slice(&from[done..done + size]);
                self.disk.write(sector, &data)?;
                done += size;
            }
        }
        Ok(())
    }

    fn count_free(&mut self) -> Result<()> {
        const PIECE: u64 = 128;
        let mut buffer = vec![0; (PIECE * SECTOR) as usize];
        let end = (u64::from(self.clusters) + 2) * 4;
        let mut free = 0;
        let mut first_free = None;
        let mut number = 0;
        for start in (0..self.table_sectors).step_by(PIECE as usize) {
            let sectors = PIECE.min(self.table_sectors - start);
            if start * SECTOR >= end {
                break;
            }
            let piece = &mut buffer[..(sectors * SECTOR) as usize];
            self.disk.read(self.table + start, piece)?;
            for value in piece.as_chunks::<4>().0 {
                if u32::from_le_bytes(*value) << 4 == 0 && self.is_cluster(number) {
                    free += 1;
                    first_free.get_or_insert(number);
                }
                number += 1;
            }
        }
        self.free = free;
        self.next_free = first_free.unwrap_or(ROOT_CLUSTER);
        Ok(())
    }

    /// Frees clusters that belong to no file, which a power cut can leave
    /// behind. Returns how many there were. Changes nothing if the volume has
    /// other damage.
    pub fn free_lost(&mut self) -> Result<u32> {
        let mut used = vec![false; (ROOT_CLUSTER + self.clusters) as usize];
        // An open file may have clusters that its folder does not know yet.
        let mut chains: Vec<u32> = self.open.values().map(|node| node.first).collect();
        let mut folders = vec![ROOT_CLUSTER];
        let mut part = TablePart::new();
        while let Some(folder) = folders.pop() {
            chains.push(folder);
            self.for_entries(folder, |entry| {
                if entry.folder { &mut folders } else { &mut chains }.push(entry.first);
                ControlFlow::<()>::Continue(())
            })?;
            for first in chains.drain(..).filter(|&first| first != 0) {
                let mut next = Some(first);
                while let Some(cluster) = next.filter(|&cluster| !used[cluster as usize]) {
                    next = self.next_in(&mut part, cluster)?;
                    used[cluster as usize] = true;
                }
            }
            // A folder that contains itself would never end.
            folders.retain(|&folder| self.is_cluster(folder) && !used[folder as usize]);
        }
        let mut lost = 0;
        for cluster in ROOT_CLUSTER..ROOT_CLUSTER + self.clusters {
            if !used[cluster as usize] && self.table_entry(&mut part, cluster)? != 0 {
                self.set_table_entry(&mut part, cluster, 0)?;
                lost += 1;
            }
        }
        self.store_part(&mut part)?;
        self.free += lost;
        Ok(lost)
    }

    /// Returns an entry of the table.
    fn table_entry(&mut self, part: &mut TablePart, cluster: u32) -> Result<u32> {
        let at = self.load_part(part, cluster)?;
        Ok(u32_at(&part.data, at) & 0x0fff_ffff)
    }

    /// Changes an entry in memory. `store_part` must follow at the end.
    fn set_table_entry(&mut self, part: &mut TablePart, cluster: u32, value: u32) -> Result<()> {
        let at = self.load_part(part, cluster)?;
        // The top four bits are reserved and must stay as they are.
        let new = u32_at(&part.data, at) & 0xf000_0000 | value & 0x0fff_ffff;
        part.data[at..at + 4].copy_from_slice(&new.to_le_bytes());
        part.changed = true;
        Ok(())
    }

    /// Makes `part` the sector with this cluster. Returns its place in there.
    fn load_part(&mut self, part: &mut TablePart, cluster: u32) -> Result<usize> {
        if !self.is_cluster(cluster) {
            return Err(Error::Damaged);
        }
        let offset = u64::from(cluster) * 4;
        if part.sector != Some(offset / SECTOR) {
            self.store_part(part)?;
            part.sector = None;
            self.disk.read(self.table + offset / SECTOR, &mut part.data)?;
            part.sector = Some(offset / SECTOR);
        }
        Ok((offset % SECTOR) as usize)
    }

    fn store_part(&mut self, part: &mut TablePart) -> Result<()> {
        if let (true, Some(sector)) = (part.changed, part.sector) {
            for copy in 0..self.copies {
                self.disk.write(self.table + copy * self.table_sectors + sector, &part.data)?;
            }
            part.changed = false;
        }
        Ok(())
    }

    pub(crate) fn next_cluster(&mut self, cluster: u32) -> Result<Option<u32>> {
        self.next_in(&mut TablePart::new(), cluster)
    }

    fn next_in(&mut self, part: &mut TablePart, cluster: u32) -> Result<Option<u32>> {
        match self.table_entry(part, cluster)? {
            END_OF_CHAIN.. => Ok(None),
            next if self.is_cluster(next) => Ok(Some(next)),
            _ => Err(Error::Damaged),
        }
    }

    /// Makes `next` follow `cluster`, or ends the chain there if it is `None`.
    fn link(&mut self, cluster: u32, next: Option<u32>) -> Result<()> {
        let mut part = TablePart::new();
        self.set_table_entry(&mut part, cluster, next.unwrap_or(u32::MAX))?;
        self.store_part(&mut part)
    }

    pub(crate) fn last_cluster(&mut self, mut cluster: u32) -> Result<u32> {
        for _ in 0..=self.clusters {
            match self.next_cluster(cluster)? {
                Some(next) => cluster = next,
                None => return Ok(cluster),
            }
        }
        Err(Error::Damaged)
    }

    /// Takes a free cluster, fills it with zeros and appends it to the chain
    /// that ends with `previous`, or starts a new chain if that is 0.
    pub(crate) fn allocate_zeroed(&mut self, previous: u32) -> Result<u32> {
        let number = self.allocate(1)?;
        let start = self.position(number)?;
        self.write_bytes(start, &vec![0; self.cluster_bytes() as usize])?;
        if previous != 0 {
            self.link(previous, Some(number))?;
        }
        Ok(number)
    }

    /// Makes a chain of `count` free clusters and returns the first. Nothing
    /// leads to the chain yet.
    fn allocate(&mut self, count: u32) -> Result<u32> {
        if count == 0 || count > self.free {
            return Err(Error::NoSpace);
        }
        let mut part = TablePart::new();
        let mut chain = Vec::new();
        let mut number = self.next_free;
        for _ in 0..self.clusters {
            if !self.is_cluster(number) {
                number = ROOT_CLUSTER;
            }
            if self.table_entry(&mut part, number)? == 0 {
                chain.push(number);
                if chain.len() == count as usize {
                    break;
                }
            }
            number += 1;
        }
        if chain.len() < count as usize {
            return Err(Error::Damaged);
        }
        for (index, &number) in chain.iter().enumerate() {
            let next = chain.get(index + 1).copied().unwrap_or(u32::MAX);
            self.set_table_entry(&mut part, number, next)?;
        }
        self.store_part(&mut part)?;
        self.free -= count;
        self.next_free = number + 1;
        Ok(chain[0])
    }

    #[cfg(test)]
    pub(crate) fn allocate_for_test(&mut self, count: u32) -> u32 {
        self.allocate(count).unwrap()
    }

    /// Frees a chain, starting with `cluster`. 0 means an empty chain.
    fn free_chain(&mut self, cluster: u32) -> Result<()> {
        let mut part = TablePart::new();
        let mut current = (cluster != 0).then_some(cluster);
        while let Some(number) = current {
            let next = self.next_in(&mut part, number);
            if next.is_ok() {
                self.set_table_entry(&mut part, number, 0)?;
                self.free += 1;
                self.next_free = self.next_free.min(number);
            } else {
                self.store_part(&mut part)?;
            }
            current = next?;
        }
        self.store_part(&mut part)
    }

    // Paths.

    /// Finds the folder that holds the last part of a path. Returns its first
    /// cluster and the last part, or `None` for the root itself.
    fn find_parent<'a>(&mut self, path: &'a str) -> Result<Option<(u32, &'a str)>> {
        let mut parts = path.split('/').filter(|part| !part.is_empty()).peekable();
        let mut folder = ROOT_CLUSTER;
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                return Ok(Some((folder, part)));
            }
            let entry = self.find_in(folder, part)?.ok_or(Error::NotFound)?;
            if !entry.folder {
                return Err(Error::NotAFolder);
            }
            folder = entry.first;
        }
        Ok(None)
    }

    fn find(&mut self, path: &str) -> Result<Option<Entry>> {
        let Some((folder, name)) = self.find_parent(path)? else { return Ok(None) };
        self.find_in(folder, name)?.ok_or(Error::NotFound).map(Some)
    }

    // Files.

    /// Opens a file or folder. With `create`, a missing file is created.
    pub fn open(&mut self, path: &str, create: bool) -> Result<NodeId> {
        let Some((folder, name)) = self.find_parent(path)? else {
            self.use_node(ROOT, || Node {
                first: ROOT_CLUSTER,
                size: 0,
                folder: true,
                modified: Timestamp::default(),
                users: 0,
                recent: None,
            });
            return Ok(ROOT);
        };
        let entry = match self.find_in(folder, name)? {
            Some(entry) => entry,
            None if create => {
                if !is_valid_name(name) {
                    return Err(Error::BadName);
                }
                self.add_entry(folder, name, &Contents { folder: false, first: 0, size: 0 })?;
                self.find_in(folder, name)?.ok_or(Error::Damaged)?
            }
            None => return Err(Error::NotFound),
        };
        let id = NodeId(entry.at);
        self.use_node(id, || Node {
            first: entry.first,
            size: entry.size,
            folder: entry.folder,
            modified: entry.modified,
            users: 0,
            recent: None,
        });
        Ok(id)
    }

    fn use_node(&mut self, id: NodeId, new: impl FnOnce() -> Node) {
        self.open.entry(id).or_insert_with(new).users += 1;
    }

    /// Ends one use of an open file.
    pub fn close(&mut self, id: NodeId) {
        if let Some(node) = self.open.get_mut(&id) {
            node.users -= 1;
            if node.users == 0 {
                self.open.remove(&id);
            }
        }
    }

    fn node(&mut self, id: NodeId) -> Result<&mut Node> {
        self.open.get_mut(&id).ok_or(Error::NotFound)
    }

    fn file(&mut self, id: NodeId) -> Result<&mut Node> {
        let node = self.node(id)?;
        if node.folder { Err(Error::NotAFile) } else { Ok(node) }
    }

    pub fn info(&mut self, id: NodeId) -> Result<Info> {
        let node = self.node(id)?;
        Ok(Info { size: node.size.into(), folder: node.folder, modified: node.modified })
    }

    /// Returns the cluster at a place in a file, counted from 0.
    fn cluster_of(&mut self, id: NodeId, place: u32) -> Result<u32> {
        let node = self.node(id)?;
        let (mut at, mut cluster) = match node.recent {
            Some((at, cluster)) if at <= place => (at, cluster),
            _ => (0, node.first),
        };
        while at < place {
            cluster = self.next_cluster(cluster)?.ok_or(Error::Damaged)?;
            at += 1;
        }
        self.node(id)?.recent = Some((at, cluster));
        Ok(cluster)
    }

    /// Calls `action` with pieces of a range of a file that lie in one piece on
    /// the disk: the position there, and start and length in the range.
    fn for_pieces(
        &mut self,
        id: NodeId,
        offset: u64,
        length: usize,
        mut action: impl FnMut(&mut Self, u64, usize, usize) -> Result<()>,
    ) -> Result<()> {
        let size = self.cluster_bytes();
        let mut done = 0;
        while done < length {
            let at = offset + done as u64;
            let mut place = (at / size) as u32;
            let first = self.cluster_of(id, place)?;
            let mut piece = (size - at % size) as usize;
            // Join clusters that follow each other on the disk.
            let mut last = first;
            while piece < length - done {
                let next = self.cluster_of(id, place + 1)?;
                if next != last + 1 {
                    break;
                }
                last = next;
                place += 1;
                piece += size as usize;
            }
            let piece = piece.min(length - done);
            let position = self.position(first)? + at % size;
            action(self, position, done, piece)?;
            done += piece;
        }
        Ok(())
    }

    /// Reads from a file. Returns fewer bytes than asked for at its end.
    pub fn read(&mut self, id: NodeId, offset: u64, into: &mut [u8]) -> Result<usize> {
        let size = u64::from(self.file(id)?.size);
        let length = size.saturating_sub(offset).min(into.len() as u64) as usize;
        self.for_pieces(id, offset, length, |volume, position, start, piece| {
            volume.read_bytes(position, &mut into[start..start + piece])
        })?;
        Ok(length)
    }

    /// Writes to a file and makes it longer if needed. A gap between the old
    /// end and `offset` reads as zeros.
    pub fn write(&mut self, id: NodeId, offset: u64, from: &[u8]) -> Result<()> {
        if from.is_empty() {
            self.file(id)?;
            return Ok(());
        }
        let end = offset.checked_add(from.len() as u64).ok_or(Error::TooLarge)?;
        let old = u64::from(self.file(id)?.size);
        if end > old {
            self.reserve(id, end)?;
            self.fill_zeros(id, old, offset)?;
        }
        self.for_pieces(id, offset, from.len(), |volume, position, start, piece| {
            volume.write_bytes(position, &from[start..start + piece])
        })?;
        self.finish(id, end.max(old) as u32)
    }

    /// Makes a file shorter, or longer with zeros.
    pub fn set_size(&mut self, id: NodeId, size: u64) -> Result<()> {
        let old = u64::from(self.file(id)?.size);
        if size > old {
            self.reserve(id, size)?;
            self.fill_zeros(id, old, size)?;
            return self.finish(id, size as u32);
        }
        let first = self.node(id)?.first;
        let keep = size.div_ceil(self.cluster_bytes()) as u32;
        let cut = match keep {
            0 => first,
            _ if first == 0 => 0,
            _ => {
                let last = self.cluster_of(id, keep - 1)?;
                let rest = self.next_cluster(last)?.unwrap_or(0);
                if rest != 0 {
                    self.finish(id, size as u32)?;
                    self.link(last, None)?;
                }
                rest
            }
        };
        let node = self.node(id)?;
        node.recent = None;
        if keep == 0 {
            node.first = 0;
        }
        // The file lets go of the clusters before they become free.
        self.finish(id, size as u32)?;
        self.free_chain(cut)
    }

    /// Makes sure that a file has clusters up to `end`.
    fn reserve(&mut self, id: NodeId, end: u64) -> Result<()> {
        if end > u64::from(u32::MAX) {
            return Err(Error::TooLarge);
        }
        let node = self.node(id)?;
        let (first, size) = (node.first, node.size);
        let have = u64::from(size).div_ceil(self.cluster_bytes()) as u32;
        let need = end.div_ceil(self.cluster_bytes()) as u32;
        if need <= have {
            return Ok(());
        }
        if need - have > self.free {
            return Err(Error::NoSpace);
        }
        // Something else may have reserved more than the size says.
        let mut last = if have == 0 { 0 } else { self.cluster_of(id, have - 1)? };
        let mut next = if last != 0 { self.next_cluster(last)? } else { Some(first) };
        let mut reached = have;
        while let Some(cluster) = next.filter(|&cluster| cluster != 0 && reached < need) {
            last = cluster;
            reached += 1;
            next = self.next_cluster(cluster)?;
        }
        if reached < need {
            let new = self.allocate(need - reached)?;
            if last == 0 {
                self.node(id)?.first = new;
            } else {
                self.link(last, Some(new))?;
            }
        }
        Ok(())
    }

    fn fill_zeros(&mut self, id: NodeId, from: u64, to: u64) -> Result<()> {
        const PIECE: u64 = 64 * 1024;
        let zeros = vec![0; to.saturating_sub(from).min(PIECE) as usize];
        let mut at = from;
        while at < to {
            let length = (to - at).min(PIECE) as usize;
            self.for_pieces(id, at, length, |volume, position, _, piece| {
                volume.write_bytes(position, &zeros[..piece])
            })?;
            at += length as u64;
        }
        Ok(())
    }

    /// Records the new size of a file in its folder.
    fn finish(&mut self, id: NodeId, size: u32) -> Result<()> {
        let now = self.now;
        let node = self.node(id)?;
        node.size = size;
        node.modified = now;
        let first = node.first;
        self.update_entry(id.0, first, size)
    }

    // Folders.

    /// Lists the contents of an open folder.
    pub fn list(&mut self, id: NodeId) -> Result<Vec<Item>> {
        let node = self.node(id)?;
        if !node.folder {
            return Err(Error::NotAFolder);
        }
        let first = node.first;
        let mut items = Vec::new();
        self.for_entries(first, |entry| {
            let size = if entry.folder { 0 } else { entry.size.into() };
            let info = Info { size, folder: entry.folder, modified: entry.modified };
            items.push(Item { name: entry.name, info });
            ControlFlow::<()>::Continue(())
        })?;
        Ok(items)
    }

    pub fn create_folder(&mut self, path: &str) -> Result<()> {
        let (parent, name) = self.find_parent(path)?.ok_or(Error::AlreadyExists)?;
        if self.find_in(parent, name)?.is_some() {
            return Err(Error::AlreadyExists);
        }
        if !is_valid_name(name) {
            return Err(Error::BadName);
        }
        let first = self.allocate_zeroed(0)?;
        let result = self.write_links(first, parent).and_then(|()| {
            self.add_entry(parent, name, &Contents { folder: true, first, size: 0 })
        });
        if result.is_err() {
            self.free_chain(first)?;
        }
        result.map(|_| ())
    }

    /// Removes a file or an empty folder.
    pub fn remove(&mut self, path: &str) -> Result<()> {
        let entry = self.find(path)?.ok_or(Error::InUse)?;
        if self.open.contains_key(&NodeId(entry.at)) {
            return Err(Error::InUse);
        }
        if entry.folder && !self.is_folder_empty(entry.first)? {
            return Err(Error::NotEmpty);
        }
        self.remove_entry(&entry)?;
        self.free_chain(entry.first)
    }

    /// Gives a file or folder a new name, or moves it to another folder.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        let (old_parent, _) = self.find_parent(from)?.ok_or(Error::InUse)?;
        let entry = self.find(from)?.ok_or(Error::InUse)?;
        if self.open.contains_key(&NodeId(entry.at)) {
            return Err(Error::InUse);
        }
        if entry.folder {
            self.check_not_inside(entry.first, to)?;
        }
        let (parent, name) = self.find_parent(to)?.ok_or(Error::AlreadyExists)?;
        if !is_valid_name(name) {
            return Err(Error::BadName);
        }
        // The same file may be found under the new name if only the case of
        // some letters changes.
        if self.find_in(parent, name)?.is_some_and(|other| other.at != entry.at) {
            return Err(Error::AlreadyExists);
        }
        let contents = Contents { folder: entry.folder, first: entry.first, size: entry.size };
        self.add_entry(parent, name, &contents)?;
        self.remove_entry(&entry)?;
        if entry.folder && parent != old_parent {
            self.write_links(entry.first, parent)?;
        }
        Ok(())
    }

    /// A folder cannot move into itself or into a folder inside it.
    fn check_not_inside(&mut self, folder: u32, path: &str) -> Result<()> {
        let mut parts = path.split('/').filter(|part| !part.is_empty()).peekable();
        let mut current = ROOT_CLUSTER;
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                break;
            }
            let entry = self.find_in(current, part)?.ok_or(Error::NotFound)?;
            if entry.first == folder {
                return Err(Error::InUse);
            }
            current = entry.first;
        }
        Ok(())
    }
}
