//! Block devices, partitions and the disk cache.
//!
//! Nothing here depends on hardware, so all of it runs in ordinary tests. The
//! build tool uses it as well, to create disk images.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod cache;
pub mod gpt;
pub mod mbr;
mod partition;

pub use cache::Cache;
pub use partition::Partition;

pub const SECTOR: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskError {
    /// The sectors do not exist, or the length is not a multiple of a sector.
    OutOfRange,
    /// The device reported an error.
    Failed,
    /// The device did not answer in time.
    TimedOut,
}

pub type Result<T> = core::result::Result<T, DiskError>;

/// Something that stores numbered sectors of 512 bytes.
pub trait BlockDevice {
    fn sectors(&self) -> u64;

    /// Fills `into`, whose length must be a multiple of a sector.
    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<()>;

    /// Writes `from`, whose length must be a multiple of a sector.
    fn write(&mut self, first: u64, from: &[u8]) -> Result<()>;

    /// Returns when everything written so far would survive a power cut.
    fn flush(&mut self) -> Result<()>;
}

/// Checks a request against the size of a device.
pub fn check_range(sectors: u64, first: u64, bytes: usize) -> Result<()> {
    let count = (bytes / SECTOR) as u64;
    let inside = first.checked_add(count).is_some_and(|end| end <= sectors);
    if bytes.is_multiple_of(SECTOR) && inside { Ok(()) } else { Err(DiskError::OutOfRange) }
}

impl<D: BlockDevice + ?Sized> BlockDevice for &mut D {
    fn sectors(&self) -> u64 {
        (**self).sectors()
    }
    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<()> {
        (**self).read(first, into)
    }
    fn write(&mut self, first: u64, from: &[u8]) -> Result<()> {
        (**self).write(first, from)
    }
    fn flush(&mut self) -> Result<()> {
        (**self).flush()
    }
}

impl<D: BlockDevice + ?Sized> BlockDevice for alloc::boxed::Box<D> {
    fn sectors(&self) -> u64 {
        (**self).sectors()
    }
    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<()> {
        (**self).read(first, into)
    }
    fn write(&mut self, first: u64, from: &[u8]) -> Result<()> {
        (**self).write(first, from)
    }
    fn flush(&mut self) -> Result<()> {
        (**self).flush()
    }
}

/// A small disk in memory, for tests.
impl BlockDevice for alloc::vec::Vec<u8> {
    fn sectors(&self) -> u64 {
        (self.len() / SECTOR) as u64
    }

    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<()> {
        check_range(self.sectors(), first, into.len())?;
        into.copy_from_slice(&self[first as usize * SECTOR..][..into.len()]);
        Ok(())
    }

    fn write(&mut self, first: u64, from: &[u8]) -> Result<()> {
        check_range(self.sectors(), first, from.len())?;
        self[first as usize * SECTOR..][..from.len()].copy_from_slice(from);
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}
