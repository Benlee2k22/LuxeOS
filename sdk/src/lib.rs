//! Everything a Luxe OS program needs.
//!
//! ```ignore
//! #![no_std]
//! #![no_main]
//!
//! luxe_sdk::program!(main);
//!
//! fn main() {
//!     luxe_sdk::print!("Hello from Luxe OS");
//! }
//! ```
#![no_std]

extern crate alloc;

mod arguments;
pub mod files;
pub mod firmware;
mod heap;
pub mod messages;
pub mod network;
pub mod power;
pub mod programs;
pub mod sound;
pub mod streams;
pub mod system;

use core::arch::asm;

pub use arguments::{Arguments, arguments};

pub use luxe_abi::{self as abi, Error};

/// Names the function that runs when the program starts.
#[macro_export]
macro_rules! program {
    ($main:path) => {
        #[unsafe(no_mangle)]
        extern "sysv64" fn _start() -> ! {
            let main: fn() = $main;
            main();
            $crate::exit(0)
        }
    };
}

/// Writes a line of text to the output.
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::streams::print_line($crate::streams::OUTPUT, format_args!($($arg)*))
    };
}

/// Writes a line of text to the errors, which the person sees even if the
/// output goes to a file.
#[macro_export]
macro_rules! complain {
    ($($arg:tt)*) => {
        $crate::streams::print_line($crate::streams::ERRORS, format_args!($($arg)*))
    };
}

/// Explains an error and ends the program.
#[macro_export]
macro_rules! fail {
    ($($arg:tt)*) => {{
        $crate::complain!($($arg)*);
        $crate::exit(1)
    }};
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
    complain!("The program failed: {}", info.message());
    exit(101)
}
