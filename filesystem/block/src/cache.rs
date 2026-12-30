use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

use crate::{BlockDevice, Result, SECTOR, check_range};

/// Sectors per cached block.
const BLOCK_SECTORS: u64 = 8;
const BLOCK: usize = BLOCK_SECTORS as usize * SECTOR;

struct Block {
    data: Vec<u8>,
    /// Position in the order of use.
    used: u64,
}

/// Keeps recently used parts of a device in memory.
///
/// Writes go to the device at once, so the cache can be dropped at any time and
/// a power cut loses nothing extra.
pub struct Cache<D> {
    device: D,
    blocks: BTreeMap<u64, Block>,
    /// Blocks in the order of their last use.
    order: BTreeMap<u64, u64>,
    clock: u64,
    capacity: usize,
}

impl<D: BlockDevice> Cache<D> {
    /// Uses at most `bytes` of memory for data.
    pub fn new(device: D, bytes: usize) -> Self {
        let capacity = (bytes / BLOCK).max(1);
        Self { device, blocks: BTreeMap::new(), order: BTreeMap::new(), clock: 0, capacity }
    }

    pub fn into_inner(self) -> D {
        self.device
    }

    fn touch(&mut self, number: u64) {
        if let Some(block) = self.blocks.get_mut(&number) {
            self.order.remove(&block.used);
            self.clock += 1;
            block.used = self.clock;
            self.order.insert(self.clock, number);
        }
    }

    fn insert(&mut self, number: u64, data: Vec<u8>) {
        while self.blocks.len() >= self.capacity {
            let Some((_, oldest)) = self.order.pop_first() else { break };
            self.blocks.remove(&oldest);
        }
        self.clock += 1;
        self.blocks.insert(number, Block { data, used: self.clock });
        self.order.insert(self.clock, number);
    }

    /// Reads `count` neighbouring blocks from the device in one go.
    fn load(&mut self, first: u64, count: u64) -> Result<Vec<u8>> {
        let start = first * BLOCK_SECTORS;
        let sectors = (count * BLOCK_SECTORS).min(self.device.sectors() - start);
        let mut data = vec![0; sectors as usize * SECTOR];
        self.device.read(start, &mut data)?;
        for (index, piece) in data.chunks(BLOCK).enumerate() {
            self.insert(first + index as u64, piece.to_vec());
        }
        Ok(data)
    }
}

impl<D: BlockDevice> BlockDevice for Cache<D> {
    fn sectors(&self) -> u64 {
        self.device.sectors()
    }

    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<()> {
        check_range(self.sectors(), first, into.len())?;
        let mut sector = first;
        let mut done = 0;
        while done < into.len() {
            let number = sector / BLOCK_SECTORS;
            let offset = (sector % BLOCK_SECTORS) as usize * SECTOR;
            let left = into.len() - done;
            let copied = if let Some(block) = self.blocks.get(&number) {
                let copied = left.min(block.data.len() - offset);
                into[done..done + copied].copy_from_slice(&block.data[offset..offset + copied]);
                self.touch(number);
                copied
            } else {
                // Fetch all missing neighbours that the request needs, too.
                let wanted = ((offset + left).div_ceil(BLOCK) as u64).min(self.capacity as u64);
                let missing = (1..wanted).take_while(|n| !self.blocks.contains_key(&(number + n)));
                let count = 1 + missing.count() as u64;
                let data = self.load(number, count)?;
                let copied = left.min(data.len() - offset);
                into[done..done + copied].copy_from_slice(&data[offset..offset + copied]);
                copied
            };
            done += copied;
            sector += (copied / SECTOR) as u64;
        }
        Ok(())
    }

    fn write(&mut self, first: u64, from: &[u8]) -> Result<()> {
        check_range(self.sectors(), first, from.len())?;
        let result = self.device.write(first, from);
        for (index, piece) in from.as_chunks::<SECTOR>().0.iter().enumerate() {
            let sector = first + index as u64;
            let number = sector / BLOCK_SECTORS;
            if result.is_err() {
                // Nobody knows what the device holds now.
                if let Some(block) = self.blocks.remove(&number) {
                    self.order.remove(&block.used);
                }
            } else if let Some(block) = self.blocks.get_mut(&number) {
                let offset = (sector % BLOCK_SECTORS) as usize * SECTOR;
                block.data[offset..offset + SECTOR].copy_from_slice(piece);
            }
        }
        result
    }

    fn flush(&mut self) -> Result<()> {
        self.device.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiskError;

    /// Counts requests and can be told to fail.
    struct Counting {
        disk: Vec<u8>,
        reads: usize,
        fail: bool,
    }

    impl BlockDevice for Counting {
        fn sectors(&self) -> u64 {
            self.disk.sectors()
        }
        fn read(&mut self, first: u64, into: &mut [u8]) -> Result<()> {
            self.reads += 1;
            self.disk.read(first, into)
        }
        fn write(&mut self, first: u64, from: &[u8]) -> Result<()> {
            if self.fail { Err(DiskError::Failed) } else { self.disk.write(first, from) }
        }
        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    fn counting(sectors: usize) -> Counting {
        let disk = (0..sectors * SECTOR).map(|i| (i / SECTOR) as u8).collect();
        Counting { disk, reads: 0, fail: false }
    }

    #[test]
    fn repeated_and_long_reads_take_one_request() {
        let mut cache = Cache::new(counting(100), 1 << 20);
        let mut data = vec![0; 40 * SECTOR];
        cache.read(3, &mut data).unwrap();
        cache.read(5, &mut data[..SECTOR]).unwrap();
        assert_eq!(cache.device.reads, 1);
        assert_eq!(data[0], 5);
        // The device ends in the middle of the last block.
        cache.read(99, &mut data[..SECTOR]).unwrap();
        assert_eq!(data[0], 99);
    }

    #[test]
    fn a_failed_write_forgets_the_old_contents() {
        let mut cache = Cache::new(counting(16), 1 << 20);
        let mut sector = [0; SECTOR];
        cache.read(1, &mut sector).unwrap();
        cache.device.fail = true;
        assert_eq!(cache.write(1, &[9; SECTOR]), Err(DiskError::Failed));
        cache.device.disk[SECTOR..2 * SECTOR].fill(8);
        cache.read(1, &mut sector).unwrap();
        assert_eq!(sector, [8; SECTOR]);
    }

    #[test]
    fn random_use_matches_a_plain_disk() {
        const SECTORS: usize = 203;
        let mut plain = counting(SECTORS).disk;
        let mut cache = Cache::new(counting(SECTORS), 5 * BLOCK);
        let mut random = 7u64;
        for step in 0..20_000 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let value = (random >> 33) as usize;
            let first = value % SECTORS;
            let count = (value / 1000 % 60 + 1).min(SECTORS - first);
            if value.is_multiple_of(3) {
                let data = vec![step as u8; count * SECTOR];
                plain.write(first as u64, &data).unwrap();
                cache.write(first as u64, &data).unwrap();
            } else {
                let mut data = vec![0; count * SECTOR];
                cache.read(first as u64, &mut data).unwrap();
                assert_eq!(data, plain[first * SECTOR..][..count * SECTOR]);
            }
            assert!(cache.blocks.len() <= 5 && cache.order.len() == cache.blocks.len());
        }
        assert_eq!(cache.device.disk, plain);
    }
}
