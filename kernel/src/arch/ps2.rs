//! Driver for the PS/2 keyboard port. Virtual machines and most laptops have
//! one. USB keyboards come in Phase 11.

use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use super::clock;
use super::port::Port;
use crate::console;

const DATA: u16 = 0x60;
const COMMAND: u16 = 0x64;
const OUTPUT_FULL: u8 = 1;
const INPUT_FULL: u8 = 1 << 1;
const FROM_MOUSE: u8 = 1 << 5;

fn port(address: u16) -> Port {
    // SAFETY: these are the standard ports of the keyboard controller. They
    // cannot affect memory, and only this module uses them.
    unsafe { Port::new(address) }
}

/// Bytes from the interrupt handler to the kernel's main loop.
struct Queue {
    bytes: [AtomicU8; 128],
    /// Total numbers of bytes put in and taken out.
    written: AtomicUsize,
    read: AtomicUsize,
}

static QUEUE: Queue = Queue {
    bytes: [const { AtomicU8::new(0) }; 128],
    written: AtomicUsize::new(0),
    read: AtomicUsize::new(0),
};

impl Queue {
    /// Only the interrupt handler calls this.
    fn push(&self, byte: u8) {
        let at = self.written.load(Ordering::Relaxed);
        // When nobody reads for 128 bytes, new ones are lost.
        if at.wrapping_sub(self.read.load(Ordering::Acquire)) < self.bytes.len() {
            self.bytes[at % self.bytes.len()].store(byte, Ordering::Relaxed);
            self.written.store(at.wrapping_add(1), Ordering::Release);
        }
    }

    /// Only the main loop calls this.
    fn pop(&self) -> Option<u8> {
        let at = self.read.load(Ordering::Relaxed);
        if at == self.written.load(Ordering::Acquire) {
            return None;
        }
        let byte = self.bytes[at % self.bytes.len()].load(Ordering::Relaxed);
        self.read.store(at.wrapping_add(1), Ordering::Release);
        Some(byte)
    }
}

pub fn on_interrupt() {
    // Stop after a few bytes, in case a broken controller is always full.
    for _ in 0..16 {
        let status = port(COMMAND).read();
        if status & OUTPUT_FULL == 0 {
            break;
        }
        let byte = port(DATA).read();
        if status & FROM_MOUSE == 0 {
            QUEUE.push(byte);
        }
    }
    console::notify();
}

pub fn next_byte() -> Option<u8> {
    QUEUE.pop()
}

pub fn has_bytes() -> bool {
    QUEUE.read.load(Ordering::Relaxed) != QUEUE.written.load(Ordering::Acquire)
}

/// Waits until the status bits match, for 50 to 500 ms at most.
fn wait_for(mask: u8, value: u8) -> Option<()> {
    let start = clock::ticks();
    while port(COMMAND).read() & mask != value {
        if clock::ticks().wrapping_sub(start) > 500_000_000 {
            return None;
        }
        core::hint::spin_loop();
    }
    Some(())
}

fn send(address: u16, byte: u8) -> Option<()> {
    wait_for(INPUT_FULL, 0)?;
    port(address).write(byte);
    Some(())
}

fn receive() -> Option<u8> {
    wait_for(OUTPUT_FULL, OUTPUT_FULL)?;
    Some(port(DATA).read())
}

/// Sets up the controller and the keyboard behind it. Returns `None` if there
/// is no answer. The caller connects the interrupt afterwards.
pub fn init() -> Option<()> {
    const DISABLE_KEYBOARD: u8 = 0xad;
    const DISABLE_MOUSE: u8 = 0xa7;
    const READ_SETTINGS: u8 = 0x20;
    const WRITE_SETTINGS: u8 = 0x60;
    const ENABLE_KEYBOARD: u8 = 0xae;
    const START_SENDING: u8 = 0xf4;
    const ACCEPTED: u8 = 0xfa;

    // A missing controller reads as all ones.
    if port(COMMAND).read() == 0xff {
        return None;
    }
    send(COMMAND, DISABLE_KEYBOARD)?;
    send(COMMAND, DISABLE_MOUSE)?;
    // Throw away anything left over from the firmware.
    for _ in 0..64 {
        if port(COMMAND).read() & OUTPUT_FULL == 0 {
            break;
        }
        port(DATA).read();
    }
    send(COMMAND, READ_SETTINGS)?;
    let settings = receive()?;
    // Bit 0: keyboard interrupt. Bit 1: mouse interrupt. Bit 4: keyboard
    // clock off. Bit 6: translate to scan code set 1.
    send(COMMAND, WRITE_SETTINGS)?;
    send(DATA, settings & !(1 << 1 | 1 << 4) | 1 | 1 << 6)?;
    send(COMMAND, ENABLE_KEYBOARD)?;
    send(DATA, START_SENDING)?;
    // Keys pressed right now may arrive before the answer.
    for _ in 0..16 {
        if receive()? == ACCEPTED {
            return Some(());
        }
    }
    None
}
