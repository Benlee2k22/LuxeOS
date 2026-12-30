//! Kernel log. Every line goes to the serial port.

use core::fmt::{self, Write};

use crate::serial::SERIAL;

pub fn write(level: &str, message: fmt::Arguments) {
    // Writing to the serial port cannot fail: a broken port drops the text.
    let _ = writeln!(SERIAL.lock(), "[{level}] {message}");
}

#[macro_export]
macro_rules! kinfo {
    ($($arg:tt)*) => { $crate::log::write("info", format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! kwarn {
    ($($arg:tt)*) => { $crate::log::write("warn", format_args!($($arg)*)) };
}
