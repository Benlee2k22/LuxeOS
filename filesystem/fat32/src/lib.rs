//! The FAT32 filesystem: reading, writing, folders and long names.
//!
//! Changes are made in an order that keeps the volume usable if the power fails
//! in between. At worst some space stays reserved without belonging to a file.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod folder;
mod format;
mod names;
#[cfg(test)]
mod tests;
mod volume;

pub use format::{FormatOptions, format};
pub use names::is_valid_name;
pub use volume::{Info, Item, NodeId, Volume};

use luxe_block::DiskError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Disk(DiskError),
    /// This is not a FAT32 volume, or one this driver cannot use.
    NotFat32,
    /// The structure on the disk contradicts itself.
    Damaged,
    NotFound,
    AlreadyExists,
    NotAFolder,
    NotAFile,
    /// The folder still has contents.
    NotEmpty,
    NoSpace,
    /// Files cannot be larger than 4 GB.
    TooLarge,
    BadName,
    /// Somebody has the file or folder open.
    InUse,
}

impl From<DiskError> for Error {
    fn from(error: DiskError) -> Self {
        Self::Disk(error)
    }
}

pub type Result<T> = core::result::Result<T, Error>;

/// Date and time in the format of FAT, in local time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timestamp {
    pub date: u16,
    pub time: u16,
}

impl Timestamp {
    /// Years before 1980 and after 2107 cannot be stored and are changed.
    pub fn new(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Self {
        let year = year.clamp(1980, 2107) - 1980;
        Self {
            date: year << 9 | u16::from(month.clamp(1, 12)) << 5 | u16::from(day.clamp(1, 31)),
            time: u16::from(hour.min(23)) << 11
                | u16::from(minute.min(59)) << 5
                | u16::from(second.min(59) / 2),
        }
    }

    /// Year, month, day, hour, minute and second.
    pub fn parts(self) -> (u16, u8, u8, u8, u8, u8) {
        let (d, t) = (self.date, self.time);
        // Some systems leave the date empty.
        let (month, day) = ((d >> 5 & 15).max(1), (d & 31).max(1));
        let time = ((t >> 11) as u8, (t >> 5 & 63) as u8, (t & 31) as u8 * 2);
        ((d >> 9) + 1980, month as u8, day as u8, time.0, time.1, time.2)
    }
}

const SECTOR: u64 = luxe_block::SECTOR as u64;
/// Bytes per entry in a folder.
const ENTRY: usize = 32;
const ROOT_CLUSTER: u32 = 2;
/// Larger values in the allocation table end a chain.
const END_OF_CHAIN: u32 = 0x0fff_fff8;
/// Volumes with fewer clusters are FAT16 by definition.
const MIN_CLUSTERS: u64 = 65525;
const MAX_CLUSTERS: u64 = 0x0fff_fff5;

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
