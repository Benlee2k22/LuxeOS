//! The computer as a whole.

use alloc::string::String;
use alloc::vec;

use luxe_abi::{self as abi, Date, Error};

use crate::{call, harmless};

#[derive(Clone, Copy)]
#[repr(u64)]
pub enum Report {
    System = abi::REPORT_SYSTEM,
    Devices = abi::REPORT_DEVICES,
    Programs = abi::REPORT_PROGRAMS,
    Log = abi::REPORT_LOG,
    Usage = abi::REPORT_USAGE,
}

/// Returns a text about the system. `luxe_abi` describes the formats.
pub fn report(which: Report) -> Result<String, Error> {
    let mut bytes = vec![0; 4096];
    loop {
        let values = [which as u64, bytes.as_mut_ptr() as u64, bytes.len() as u64, 0];
        // SAFETY: the kernel only writes into the buffer.
        let length = unsafe { call(abi::REPORT, values) }? as usize;
        if length <= bytes.len() {
            bytes.truncate(length);
            return String::from_utf8(bytes).map_err(|_| Error::BadValue);
        }
        // The text may grow until the next try.
        bytes = vec![0; length + 1024];
    }
}

pub fn date() -> Date {
    Date::from_seconds(harmless(abi::DATE, [0; 4]).unwrap_or(0))
}

/// Sets the clock of the computer until the next start, in local time.
pub fn set_date(seconds: u64) -> Result<(), Error> {
    harmless(abi::SET_DATE, [seconds, 0, 0, 0]).map(|_| ())
}

/// Fills a buffer with bytes that nobody can guess.
pub fn random(into: &mut [u8]) -> Result<(), Error> {
    for piece in into.chunks_mut(abi::MOST_RANDOM) {
        let values = [piece.as_mut_ptr() as u64, piece.len() as u64, 0, 0];
        // SAFETY: the kernel only writes into the buffer.
        unsafe { call(abi::RANDOM, values) }?;
    }
    Ok(())
}

/// How the console hands over what is typed.
#[derive(Clone, Copy)]
#[repr(u64)]
pub enum ConsoleMode {
    Lines = abi::CONSOLE_LINES,
    Keys = abi::CONSOLE_KEYS,
}

pub fn set_console_mode(mode: ConsoleMode) {
    let _ = harmless(abi::CONSOLE, [mode as u64, 0, 0, 0]);
}

/// Columns and rows of the console.
pub fn console_size() -> (usize, usize) {
    let size = harmless(abi::CONSOLE, [abi::CONSOLE_SIZE, 0, 0, 0]).unwrap_or(80 << 16 | 25);
    ((size >> 16) as usize, (size & 0xffff) as usize)
}

/// Ends all programs and turns the computer off.
pub fn shut_down() -> Error {
    power(abi::POWER_OFF)
}

/// Ends all programs and restarts the computer.
pub fn restart() -> Error {
    power(abi::POWER_RESTART)
}

/// Only returns if the kernel refuses.
fn power(what: u64) -> Error {
    harmless(abi::POWER, [what, 0, 0, 0]).err().unwrap_or(Error::UnknownCall)
}
