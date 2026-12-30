//! Everything a Luxe OS program needs.
//!
//! ```ignore
//! #![no_std]
//! #![no_main]
//!
//! luxe_sdk::program!(main);
//!
//! fn main(_value: u64) {
//!     luxe_sdk::print!("Hello from Luxe OS");
//! }
//! ```
#![no_std]

use core::arch::asm;
use core::fmt::{self, Write};

pub use luxe_abi::{self as abi, Error};

/// Names the function that runs when the program starts. It receives one value
/// from whoever started the program.
#[macro_export]
macro_rules! program {
    ($main:path) => {
        #[unsafe(no_mangle)]
        extern "sysv64" fn _start(value: u64) -> ! {
            let main: fn(u64) = $main;
            main(value);
            $crate::exit(0)
        }
    };
}

/// Shows one line of text.
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => { $crate::print_line(format_args!($($arg)*)) };
}

/// Performs a system call.
///
/// # Safety
///
/// Some calls change the program's own memory. The caller must make sure that
/// nothing still uses memory that goes away.
pub unsafe fn call(number: u64, values: [u64; 4]) -> Result<u64, Error> {
    let result: i64;
    // SAFETY: the kernel keeps all registers except the ones named here.
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") number => result,
            inlateout("rdi") values[0] => _,
            inlateout("rsi") values[1] => _,
            inlateout("rdx") values[2] => _,
            inlateout("r10") values[3] => _,
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r11") _,
            options(nostack),
        );
    }
    Error::from_result(result)
}

fn harmless(number: u64, values: [u64; 4]) -> Result<u64, Error> {
    // SAFETY: only used for calls that do not touch the program's memory.
    unsafe { call(number, values) }
}

pub fn exit(code: i32) -> ! {
    let _ = harmless(luxe_abi::EXIT, [code as u32 as u64, 0, 0, 0]);
    unreachable!("the kernel ended this program");
}

/// Waits for the given number of microseconds.
pub fn sleep(micros: u64) {
    let _ = harmless(luxe_abi::SLEEP, [micros, 0, 0, 0]);
}

pub fn yield_now() {
    let _ = harmless(luxe_abi::YIELD, [0; 4]);
}

/// Microseconds since the system started.
pub fn time() -> u64 {
    harmless(luxe_abi::TIME, [0; 4]).unwrap_or(0)
}

pub fn process_id() -> u64 {
    harmless(luxe_abi::PROCESS_ID, [0; 4]).unwrap_or(0)
}

/// Number of processors in use.
pub fn processors() -> usize {
    harmless(luxe_abi::PROCESSORS, [0; 4]).unwrap_or(1) as usize
}

struct TextLine {
    bytes: [u8; luxe_abi::LONGEST_TEXT],
    len: usize,
}

impl Write for TextLine {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for c in text.chars() {
            let slot = self.bytes.get_mut(self.len..self.len + c.len_utf8()).ok_or(fmt::Error)?;
            c.encode_utf8(slot);
            self.len += c.len_utf8();
        }
        Ok(())
    }
}

pub fn print_line(text: fmt::Arguments) {
    let mut line = TextLine { bytes: [0; luxe_abi::LONGEST_TEXT], len: 0 };
    // Text that is too long is cut off.
    let _ = line.write_fmt(text);
    let _ = harmless(luxe_abi::PRINT, [line.bytes.as_ptr() as u64, line.len as u64, 0, 0]);
}

/// Reserves memory filled with zeros. It only takes up real memory where it is
/// used.
pub fn map(bytes: usize) -> Result<&'static mut [u8], Error> {
    let address = harmless(luxe_abi::MAP, [bytes as u64, 0, 0, 0])?;
    // SAFETY: the kernel just gave this memory to us alone.
    Ok(unsafe { core::slice::from_raw_parts_mut(address as *mut u8, bytes) })
}

/// Gives memory from [`map`] back.
pub fn unmap(memory: &'static mut [u8]) -> Result<(), Error> {
    // SAFETY: the caller hands over the only reference to the memory.
    unsafe { call(luxe_abi::UNMAP, [memory.as_mut_ptr() as u64, 0, 0, 0]) }.map(|_| ())
}

/// Starts a thread that runs `work` and then ends.
pub fn start_thread(work: fn(u64), value: u64) -> Result<u64, Error> {
    const STACK: usize = 64 * 1024;

    extern "sysv64" fn begin(start: &'static (fn(u64), u64)) -> ! {
        (start.0)(start.1);
        let _ = harmless(luxe_abi::END_THREAD, [0; 4]);
        unreachable!("the kernel ended this thread");
    }

    // The stack stays reserved until the program ends.
    let stack = map(STACK)?.as_mut_ptr_range().end;
    let top = stack.wrapping_sub(64).cast::<(fn(u64), u64)>();
    // SAFETY: the place lies inside the new stack, is aligned and unused.
    let start = unsafe {
        top.write((work, value));
        &*top
    };
    // A call would have pushed a return address, which the code expects.
    let entry = begin as extern "sysv64" fn(&'static (fn(u64), u64)) -> !;
    harmless(
        luxe_abi::START_THREAD,
        [entry as usize as u64, top as u64 - 8, start as *const _ as u64, 0],
    )
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    print!("Error: {}", info.message());
    exit(101)
}
