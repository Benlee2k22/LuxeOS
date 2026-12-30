//! The contract between the Luxe Kernel and programs.
//!
//! A program puts the number of a call in `rax` and up to four values in `rdi`,
//! `rsi`, `rdx` and `r10`, then executes `syscall`. The result comes back in
//! `rax`. Negative results are errors. `rcx` and `r11` are overwritten.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod date;
mod files;

pub use date::Date;
pub use files::Info;

/// Ends the program with all its threads. Values: exit code.
pub const EXIT: u64 = 0;
/// Shows a line of text. Values: address, length.
pub const PRINT: u64 = 1;
/// Waits. Values: microseconds.
pub const SLEEP: u64 = 2;
/// Lets other threads run first.
pub const YIELD: u64 = 3;
/// Returns the microseconds since the system started.
pub const TIME: u64 = 4;
/// Reserves memory filled with zeros. Values: bytes. Returns the address.
pub const MAP: u64 = 5;
/// Gives memory back. Values: address from `MAP`.
pub const UNMAP: u64 = 6;
/// Returns the number of this program.
pub const PROCESS_ID: u64 = 7;
/// Starts a thread. Values: address of the code, top of its stack, a value for
/// `rdi`. Returns its number.
pub const START_THREAD: u64 = 8;
/// Ends the current thread. The program ends with its last thread.
pub const END_THREAD: u64 = 9;
/// Returns the number of processors in use.
pub const PROCESSORS: u64 = 10;
/// Copies the text that followed the name of the program. Values: address and
/// size of a buffer of at least `LONGEST_ARGUMENTS`. Returns the length.
pub const ARGUMENTS: u64 = 11;

// Files. Paths are UTF-8 and start at `/`. Upper and lower case are the same.

/// Opens a file or folder. Values: address and length of the path, a sum of
/// `OPEN_` values. Returns a handle, which closes when the program ends.
pub const OPEN: u64 = 12;
/// Closes a handle. Once this succeeds, all changes are safe on the disk.
/// Values: handle.
pub const CLOSE: u64 = 13;
/// Reads from a file. Values: handle, offset, address, length. Returns how much
/// was read, which is less than asked for at the end and for large requests.
pub const READ: u64 = 14;
/// Writes to a file, like `READ`.
pub const WRITE: u64 = 15;
/// Describes what is open. Values: handle, address for an `Info`.
pub const INFO: u64 = 16;
/// Cuts a file or adds zeros. Values: handle, size.
pub const SET_SIZE: u64 = 17;
/// Describes one item of an open folder as it was when it was opened. Values:
/// handle, number of the item from 0, address and size of a buffer of at least
/// `LONGEST_ITEM`. Writes an `Info` and then the name. Returns the length of
/// both, or 0 after the last item.
pub const LIST: u64 = 18;
/// Creates a folder. Values: address and length of the path.
pub const CREATE_FOLDER: u64 = 19;
/// Deletes a file or an empty folder. Values: address and length of the path.
pub const REMOVE: u64 = 20;
/// Renames or moves. Values: address and length of the old and the new path.
pub const RENAME: u64 = 21;

/// The file will be changed. Without this, it can only be read.
pub const OPEN_WRITE: u64 = 1;
/// Creates the file if it is missing. Needs `OPEN_WRITE`.
pub const OPEN_CREATE: u64 = 2;

pub const LONGEST_ARGUMENTS: usize = 400;
pub const LONGEST_PATH: usize = 1024;
/// Names have at most 255 UTF-16 units, each up to three bytes.
pub const LONGEST_ITEM: usize = Info::SIZE + 255 * 3;
/// Most files and folders one program can have open.
pub const OPEN_LIMIT: usize = 64;

pub const LONGEST_TEXT: usize = 200;
/// Most memory one program may use.
pub const MEMORY_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum Error {
    /// There is no call with this number.
    UnknownCall = -1,
    /// An address does not belong to the program.
    BadAddress = -2,
    /// A value is not allowed.
    BadValue = -3,
    OutOfMemory = -4,
    NotFound = -5,
    AlreadyExists = -6,
    /// The folder still has contents.
    NotEmpty = -7,
    /// The disk is full.
    NoSpace = -8,
    /// This file or folder cannot be changed, or was opened for reading only.
    ReadOnly = -9,
    /// It is open, or a folder would move into itself.
    InUse = -10,
    BadName = -11,
    /// A file where a folder is needed, or the other way round.
    WrongKind = -12,
    TooLarge = -13,
    /// The disk failed or its contents are damaged.
    DiskProblem = -14,
    /// There is no such handle, or too many are open.
    BadHandle = -15,
}

impl Error {
    const ALL: [Self; 15] = [
        Self::UnknownCall,
        Self::BadAddress,
        Self::BadValue,
        Self::OutOfMemory,
        Self::NotFound,
        Self::AlreadyExists,
        Self::NotEmpty,
        Self::NoSpace,
        Self::ReadOnly,
        Self::InUse,
        Self::BadName,
        Self::WrongKind,
        Self::TooLarge,
        Self::DiskProblem,
        Self::BadHandle,
    ];

    pub fn from_result(result: i64) -> Result<u64, Error> {
        if result >= 0 {
            return Ok(result as u64);
        }
        Err(Self::ALL.into_iter().find(|&e| e as i64 == result).unwrap_or(Self::UnknownCall))
    }
}

/// Explains the error to a person.
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str(match self {
            Self::UnknownCall => "this system does not support that",
            Self::BadAddress => "the program used a wrong address",
            Self::BadValue => "a value is not allowed",
            Self::OutOfMemory => "there is not enough memory",
            Self::NotFound => "it does not exist",
            Self::AlreadyExists => "it exists already",
            Self::NotEmpty => "the folder is not empty",
            Self::NoSpace => "the disk is full",
            Self::ReadOnly => "it cannot be changed",
            Self::InUse => "it is in use",
            Self::BadName => "the name is not allowed",
            Self::WrongKind => "files and folders were mixed up",
            Self::TooLarge => "it is too large",
            Self::DiskProblem => "the disk has a problem",
            Self::BadHandle => "too many files are open, or this one is not",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_survive_the_way_through_a_register() {
        for error in Error::ALL {
            assert_eq!(Error::from_result(error as i64), Err(error));
        }
        assert_eq!(Error::from_result(-999), Err(Error::UnknownCall));
        assert_eq!(Error::from_result(7), Ok(7));
    }
}
