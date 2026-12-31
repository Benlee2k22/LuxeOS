//! The computer as a whole.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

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
    /// See `power::Power`, which reads it.
    Power = abi::REPORT_POWER,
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

/// The sizes that the screen can have, in pixels. Empty if it cannot change.
pub fn screen_sizes() -> Vec<(u32, u32)> {
    let size = |index| harmless(abi::SCREEN_SIZE, [index, 0, 0, 0]).ok();
    (0..64).map_while(size).map(|size| ((size >> 16) as u32, size as u32 & 0xffff)).collect()
}

/// Sets the clock of the computer, in local time.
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

/// The copy of Luxe OS that is not running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Other {
    /// Empty or half written.
    Unfinished,
    Ready,
    /// Starts next.
    Next,
    /// Was chosen and did not start.
    Failed,
}

/// Something to do with the two copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copies {
    Look,
    /// The running copy works.
    Keep,
    /// The other one is about to change.
    Change,
    /// The other one starts next.
    Next,
    /// It does not.
    Stay,
}

/// Returns the state of the other copy and whether the running one is new and
/// not kept yet, both from before the call.
pub fn copies(action: Copies) -> Result<(Other, bool), Error> {
    let action = match action {
        Copies::Look => abi::COPIES_LOOK,
        Copies::Keep => abi::COPIES_KEEP,
        Copies::Change => abi::COPIES_CHANGE,
        Copies::Next => abi::COPIES_NEXT,
        Copies::Stay => abi::COPIES_STAY,
    };
    let state = harmless(abi::COPIES, [action, 0, 0, 0])?;
    let other = match state & !abi::ON_TRIAL {
        abi::OTHER_READY => Other::Ready,
        abi::OTHER_NEXT => Other::Next,
        abi::OTHER_FAILED => Other::Failed,
        _ => Other::Unfinished,
    };
    Ok((other, state & abi::ON_TRIAL != 0))
}
