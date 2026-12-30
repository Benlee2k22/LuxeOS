//! Kernel log. Every line goes to the serial port, and the latest ones stay in
//! memory for the `log` program.

use alloc::string::String;
use core::fmt::{self, Write};

use crate::serial::SERIAL;
use crate::sync::SpinLock;

const SIZE: usize = 32 * 1024;

pub struct Recent {
    bytes: [u8; SIZE],
    /// Bytes ever written. The place in `bytes` is the remainder.
    written: usize,
}

pub static RECENT: SpinLock<Recent> = SpinLock::new(Recent { bytes: [0; SIZE], written: 0 });

impl Write for Recent {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            self.bytes[self.written % SIZE] = byte;
            self.written += 1;
        }
        Ok(())
    }
}

pub fn write(level: &str, message: fmt::Arguments) {
    // Neither can fail: a broken port drops the text.
    let _ = writeln!(RECENT.lock(), "[{level}] {message}");
    let _ = writeln!(SERIAL.lock(), "[{level}] {message}");
}

/// The latest lines, starting with a whole one.
pub fn recent() -> String {
    // Allocate before taking the lock, because the heap may want to log.
    let mut bytes = alloc::vec![0; SIZE];
    let length = {
        let recent = RECENT.lock();
        let length = recent.written.min(SIZE);
        for (index, byte) in bytes[..length].iter_mut().enumerate() {
            *byte = recent.bytes[(recent.written - length + index) % SIZE];
        }
        length
    };
    let mut kept = &bytes[..length];
    if length == SIZE {
        let start = kept.iter().position(|&b| b == b'\n').map_or(0, |at| at + 1);
        kept = &kept[start..];
    }
    String::from_utf8_lossy(kept).into_owned()
}

#[macro_export]
macro_rules! kinfo {
    ($($arg:tt)*) => { $crate::log::write("info", format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! kwarn {
    ($($arg:tt)*) => { $crate::log::write("warn", format_args!($($arg)*)) };
}
