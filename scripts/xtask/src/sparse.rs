//! A disk in memory that only stores the parts that are not empty.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use luxe_block::{BlockDevice, DiskError, SECTOR, check_range};

use crate::Result;

pub const BLOCK: usize = 1024 * 1024;

pub struct SparseDisk {
    bytes: u64,
    /// Blocks by number. Missing ones are full of zeros.
    pub blocks: BTreeMap<u64, Vec<u8>>,
}

impl SparseDisk {
    pub fn new(bytes: u64) -> Self {
        Self { bytes: bytes.next_multiple_of(BLOCK as u64), blocks: BTreeMap::new() }
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn read_raw(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let mut disk = Self::new(file.metadata()?.len());
        for number in 0..disk.bytes / BLOCK as u64 {
            let mut block = Vec::with_capacity(BLOCK);
            Read::by_ref(&mut file).take(BLOCK as u64).read_to_end(&mut block)?;
            block.resize(BLOCK, 0);
            if block.iter().any(|&byte| byte != 0) {
                disk.blocks.insert(number, block);
            }
        }
        Ok(disk)
    }

    pub fn write_raw(&self, path: &Path) -> Result<()> {
        let mut file = File::create(path)?;
        file.set_len(self.bytes)?;
        for (number, block) in &self.blocks {
            file.seek(SeekFrom::Start(number * BLOCK as u64))?;
            file.write_all(block)?;
        }
        Ok(())
    }

    /// Calls `action` with block, place in the block and place in the request.
    fn for_pieces(first: u64, length: usize, mut action: impl FnMut(u64, usize, usize, usize)) {
        let mut done = 0;
        while done < length {
            let at = first * SECTOR as u64 + done as u64;
            let inside = (at % BLOCK as u64) as usize;
            let size = (BLOCK - inside).min(length - done);
            action(at / BLOCK as u64, inside, done, size);
            done += size;
        }
    }
}

impl BlockDevice for SparseDisk {
    fn sectors(&self) -> u64 {
        self.bytes / SECTOR as u64
    }

    fn read(&mut self, first: u64, into: &mut [u8]) -> std::result::Result<(), DiskError> {
        check_range(self.sectors(), first, into.len())?;
        Self::for_pieces(first, into.len(), |number, inside, done, size| {
            let target = &mut into[done..done + size];
            match self.blocks.get(&number) {
                Some(block) => target.copy_from_slice(&block[inside..inside + size]),
                None => target.fill(0),
            }
        });
        Ok(())
    }

    fn write(&mut self, first: u64, from: &[u8]) -> std::result::Result<(), DiskError> {
        check_range(self.sectors(), first, from.len())?;
        Self::for_pieces(first, from.len(), |number, inside, done, size| {
            let source = &from[done..done + size];
            if self.blocks.contains_key(&number) || source.iter().any(|&byte| byte != 0) {
                let block = self.blocks.entry(number).or_insert_with(|| vec![0; BLOCK]);
                block[inside..inside + size].copy_from_slice(source);
            }
        });
        Ok(())
    }

    fn flush(&mut self) -> std::result::Result<(), DiskError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_used_blocks_are_stored() {
        let mut disk = SparseDisk::new(10 * BLOCK as u64);
        let last = 3 * (BLOCK / SECTOR) as u64 - 1;
        disk.write(0, &vec![0; 2 * BLOCK]).unwrap();
        assert!(disk.blocks.is_empty());
        disk.write(last, &[7; 2 * SECTOR]).unwrap();
        assert_eq!(disk.blocks.len(), 2);
        let mut back = [1; 4 * SECTOR];
        disk.read(last - 1, &mut back).unwrap();
        assert!(back[..SECTOR].iter().all(|&b| b == 0) && back[3 * SECTOR] == 0);
        assert!(back[SECTOR..3 * SECTOR].iter().all(|&b| b == 7));
    }
}
