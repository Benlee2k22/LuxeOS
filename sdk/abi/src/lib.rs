//! The contract between the Luxe Kernel and programs.
//!
//! A program puts the number of a call in `rax` and up to four values in `rdi`,
//! `rsi`, `rdx` and `r10`, then executes `syscall`. The result comes back in
//! `rax`. Negative results are errors. `rcx` and `r11` are overwritten.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod date;
mod files;
mod input;
mod network;
mod screen;
mod start;

pub use date::Date;
pub use files::{Info, Kind};
pub use input::{InputEvent, Key, Modifiers};
pub use network::CardState;
pub use screen::Screen;
pub use start::Start;

/// Ends the program with all its threads. Values: exit code.
pub const EXIT: u64 = 0;
/// Copies a text about the system. Values: a `REPORT_` number, address, length.
/// Returns the full length. If that is more than asked for, ask again.
pub const REPORT: u64 = 1;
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

// Streams and other programs. Every program starts with three handles.

pub const INPUT: u64 = 0;
pub const OUTPUT: u64 = 1;
pub const ERRORS: u64 = 2;

/// As an offset for `READ` and `WRITE`: continue where the last call through
/// this handle ended. The console and pipes ignore the offset.
pub const CONTINUE: u64 = u64::MAX;

/// Creates a pipe. Values: address for two handles, one to read from and one to
/// write to. Reading returns 0 when nobody can write any more.
pub const PIPE: u64 = 22;
/// Starts a program. Values: address of a `Start`. Returns a handle for `WAIT`.
pub const START: u64 = 23;
/// Waits until a program has ended. Values: handle, address and size of a buffer
/// of at least `LONGEST_ENDING`. Writes how it ended (`FINISHED`, `CRASHED` or
/// `STOPPED`), the exit code as an `i32`, and the reason for a crash. Returns
/// the length of all that.
pub const WAIT: u64 = 24;
/// Ends another program. Values: its number.
pub const STOP: u64 = 25;
/// Copies the path of the current folder. Values: address, length. Returns the
/// length of the path.
pub const FOLDER: u64 = 26;
/// Changes the current folder. Values: address and length of the path.
pub const SET_FOLDER: u64 = 27;
/// Values: a `CONSOLE_` number. Returns columns times 65,536 plus rows.
pub const CONSOLE: u64 = 28;
/// Ends all programs and turns the computer off or restarts it. Values: a
/// `POWER_` number. Does not return.
pub const POWER: u64 = 29;
/// Returns the seconds since the start of 1970, in local time.
pub const DATE: u64 = 30;

// Shared memory, messages and the screen.

/// Creates memory that several programs can use. Values: bytes. Returns a
/// handle, which can be sent in a message. `INFO` tells the size.
pub const SHARE: u64 = 31;
/// Makes shared memory visible to the program. Values: handle. Returns the
/// address. `UNMAP` removes it again.
pub const MAP_SHARED: u64 = 32;
/// Offers a service. Values: address and length of its name. Returns a handle.
pub const SERVE: u64 = 33;
/// Connects to a service. Values: address and length of its name. Returns a
/// handle for a channel.
pub const CONNECT: u64 = 34;
/// Accepts the next connection to a service. Values: handle. Returns a handle
/// for a channel, or `Error::NotReady`. Does not wait.
pub const ACCEPT: u64 = 35;
/// Sends a message. Values: handle, address, length, and a handle of shared
/// memory or `NO_HANDLE`. Fails with `Error::NotReady` if too many are waiting.
pub const SEND: u64 = 36;
/// Takes the next message. Values: handle, address and size of a buffer, and an
/// address for the handle of shared memory that came with it, or 0. Returns the
/// length, or `Error::NotReady`. Does not wait. The handle of the screen gives
/// one `InputEvent` per message.
pub const RECEIVE: u64 = 37;
/// Waits until one of several channels, services or the screen has something.
/// Values: address of the handles, how many, and the `TIME` at which to give up
/// or `FOREVER`. Returns the index of the first that is ready, or
/// `Error::NotReady`.
pub const WAIT_ANY: u64 = 38;
/// Takes over the screen, the mouse and the keyboard until the handle closes.
/// Values: address for a `Screen`. Returns the handle. Ctrl+Alt+Backspace ends
/// the program from outside.
pub const TAKE_SCREEN: u64 = 39;

// The network, chance and the clock.

/// Takes over the network card. Returns a handle. `SEND` and `RECEIVE` move one
/// Ethernet frame each, and `WAIT_ANY` waits for one.
pub const TAKE_NETWORK: u64 = 40;
/// Describes the network card. Values: handle, address for a `CardState`.
pub const NETWORK_STATE: u64 = 41;
/// Fills memory with random bytes that nobody can guess. Values: address and
/// length, `MOST_RANDOM` at most. Fails with `Error::NotFound` if the processor
/// has no source of chance.
pub const RANDOM: u64 = 42;
/// Sets the clock, also the one on the mainboard. Values: the seconds that `DATE` returns.
pub const SET_DATE: u64 = 43;

/// Asks about the two copies of the system or chooses between them. Values: a
/// `COPIES_` number. Returns the state of the other copy before the call, an
/// `OTHER_` number, plus `ON_TRIAL` if the running copy was new and not kept yet.
pub const COPIES: u64 = 44;

/// Returns the number of a program that was started. Values: handle.
pub const NUMBER: u64 = 45;

/// Starts to play sound. Returns a handle for `WRITE`, which takes frames of two
/// signed 16-bit numbers, left and right, 48,000 per second, and waits when 500 ms
/// are ahead. What was written still plays after the handle closes. `INFO` tells how
/// many bytes still wait, and `SET_SIZE` with 0 forgets them. Fails with
/// `Error::NotFound` if there is no sound card.
pub const OPEN_SOUND: u64 = 46;
/// Asks for the volume or changes it. Values: 0 to 100, plus `SOUND_MUTED`, or
/// `VOLUME_LOOK`. Returns the volume in the same form.
pub const VOLUME: u64 = 47;
pub const SOUND_MUTED: u64 = 256;
pub const VOLUME_LOOK: u64 = u64::MAX;

/// Lists the sizes that the screen can have. Values: index from 0. Returns width and
/// height as `width << 16 | height`, or `Error::NotFound` behind the last one. Most
/// real computers have none, because their screen keeps its size.
pub const SCREEN_SIZE: u64 = 48;
/// Changes the size of the screen until the handle closes. Values: handle of the
/// screen, width, height, and address for a new `Screen`. The old address is gone
/// afterwards. If the size is not possible, the new `Screen` has the first size.
pub const SET_SCREEN: u64 = 49;

/// Takes over the firmware's tables and programs. Returns a handle for `FIRMWARE`.
pub const TAKE_FIRMWARE: u64 = 50;
/// Does something for a program of the firmware. Values: handle, a `FIRMWARE_` number
/// plus a size in bytes times 256, a place, and an address or a value. Memory in use and
/// devices with a driver are out of reach.
pub const FIRMWARE: u64 = 51;

/// Returns the physical address of the first table.
pub const FIRMWARE_ROOT: u64 = 0;
/// Copies physical memory to an address of the program, 4096 bytes at most.
pub const FIRMWARE_READ: u64 = 1;
/// Copies memory of the program to a physical address.
pub const FIRMWARE_WRITE: u64 = 2;
/// Returns what a port says, which is the place.
pub const FIRMWARE_PORT_READ: u64 = 3;
pub const FIRMWARE_PORT_WRITE: u64 = 4;
/// Returns four bytes of the settings of a device. Place: register, function, device
/// and bus, one byte each, the register lowest.
pub const FIRMWARE_PCI_READ: u64 = 5;
/// Sets the text of `REPORT_POWER`, which is at an address.
pub const FIRMWARE_REPORT: u64 = 6;

/// Only ask.
pub const COPIES_LOOK: u64 = 0;
/// The running copy works. It starts normally from now on. Also says that a
/// failure of the other copy was noticed.
pub const COPIES_KEEP: u64 = 1;
/// The other copy, `/update`, is about to change and must not start.
pub const COPIES_CHANGE: u64 = 2;
/// The other copy is complete. It starts the next time the computer does.
pub const COPIES_NEXT: u64 = 3;
/// The other copy does not start next after all.
pub const COPIES_STAY: u64 = 4;

pub const OTHER_UNFINISHED: u64 = 0;
pub const OTHER_READY: u64 = 1;
pub const OTHER_NEXT: u64 = 2;
/// It was chosen, but did not start.
pub const OTHER_FAILED: u64 = 3;
pub const ON_TRIAL: u64 = 256;

/// Most bytes in an Ethernet frame, without its checksum.
pub const LONGEST_FRAME: usize = 1514;
pub const MOST_RANDOM: usize = 256;

pub const NO_HANDLE: u64 = u64::MAX;
pub const FOREVER: u64 = u64::MAX;
pub const LONGEST_MESSAGE: usize = 1024;
pub const LONGEST_SERVICE: usize = 64;
/// Most bytes in one block of shared memory.
pub const LARGEST_SHARED: u64 = 256 * 1024 * 1024;

/// Name and value per line, separated by a tab.
pub const REPORT_SYSTEM: u64 = 0;
/// Address and description of each device.
pub const REPORT_DEVICES: u64 = 1;
/// Per program: number, threads, bytes of memory, microseconds of processor
/// time, `front` or `back`, name, arguments.
pub const REPORT_PROGRAMS: u64 = 2;
/// The latest lines of the kernel log.
pub const REPORT_LOG: u64 = 3;
/// Numbers since the start: processors, microseconds passed, microseconds that
/// all processors together were idle, memory in use and in total, bytes read
/// from and written to the disk, received from and sent to the network, free and total bytes for files.
pub const REPORT_USAGE: u64 = 4;

/// Batteries and temperatures, one per line, with tabs in between. `battery`, percent,
/// `charging`, `discharging` or `resting`, and minutes until it is full or empty.
/// `mains` and `yes` or `no`. `temperature`, a name, and tenths of a degree Celsius. What
/// is unknown is empty, and what does not exist has no line.
pub const REPORT_POWER: u64 = 5;
/// The name of the temperature that the processor itself measures.
pub const PROCESSOR: &str = "Processor";

/// Only ask for the size.
pub const CONSOLE_SIZE: u64 = 0;
/// The console offers simple editing and gives programs whole lines. Ctrl+C
/// stops the programs in the foreground, Ctrl+D ends the input.
pub const CONSOLE_LINES: u64 = 1;
/// Programs get every key at once, special ones as control sequences.
pub const CONSOLE_KEYS: u64 = 2;

pub const POWER_OFF: u64 = 0;
pub const POWER_RESTART: u64 = 1;
/// All programs stand still and the screen is black until somebody presses a key or a
/// mouse button. Returns after that. The memory keeps its contents.
pub const POWER_SLEEP: u64 = 2;

pub const FINISHED: u8 = 0;
pub const CRASHED: u8 = 1;
pub const STOPPED: u8 = 2;

/// Ctrl+C does not stop the program.
pub const START_IN_BACKGROUND: u64 = 1;

/// The file will be changed. Without this, it can only be read.
pub const OPEN_WRITE: u64 = 1;
/// Creates the file if it is missing. Needs `OPEN_WRITE`.
pub const OPEN_CREATE: u64 = 2;
/// `CONTINUE` starts at the end of the file.
pub const OPEN_AT_END: u64 = 4;

pub const LONGEST_ARGUMENTS: usize = 2000;
pub const LONGEST_ENDING: usize = 256;
/// Most programs at the same time.
pub const PROGRAM_LIMIT: usize = 256;
pub const LONGEST_PATH: usize = 1024;
/// Names have at most 255 UTF-16 units, each up to three bytes.
pub const LONGEST_ITEM: usize = Info::SIZE + 255 * 3;
/// Most files and folders one program can have open.
pub const OPEN_LIMIT: usize = 256;

/// Most memory one program may use.
pub const MEMORY_LIMIT: u64 = 256 * 1024 * 1024;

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
    /// Nobody reads from the pipe any more.
    Closed = -16,
    NotAProgram = -17,
    TooManyPrograms = -18,
    /// Nothing has arrived yet, or the other side has too much to do.
    NotReady = -19,
    /// An installed program has no right to do this.
    NotAllowed = -20,
}

impl Error {
    const ALL: [Self; 20] = [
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
        Self::Closed,
        Self::NotAProgram,
        Self::TooManyPrograms,
        Self::NotReady,
        Self::NotAllowed,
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
            Self::Closed => "nobody reads the output",
            Self::NotAProgram => "it is not a program",
            Self::TooManyPrograms => "too many programs are running",
            Self::NotReady => "it is not ready",
            Self::NotAllowed => "the program has no right to do this",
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
