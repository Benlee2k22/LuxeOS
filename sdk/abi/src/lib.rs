//! The contract between the Luxe Kernel and programs.
//!
//! A program puts the number of a call in `rax` and up to four values in `rdi`,
//! `rsi`, `rdx` and `r10`, then executes `syscall`. The result comes back in
//! `rax`. Negative results are errors. `rcx` and `r11` are overwritten.
#![no_std]
#![forbid(unsafe_code)]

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
}

impl Error {
    pub fn from_result(result: i64) -> Result<u64, Error> {
        Err(match result {
            0.. => return Ok(result as u64),
            -2 => Self::BadAddress,
            -3 => Self::BadValue,
            -4 => Self::OutOfMemory,
            _ => Self::UnknownCall,
        })
    }
}
