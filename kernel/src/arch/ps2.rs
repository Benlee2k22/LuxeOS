//! Driver for the PS/2 ports of keyboard and mouse. Virtual machines and most laptops have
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

const READ_SETTINGS: u8 = 0x20;
const WRITE_SETTINGS: u8 = 0x60;
const START_SENDING: u8 = 0xf4;
const ACCEPTED: u8 = 0xfa;

fn port(address: u16) -> Port {
    // SAFETY: these are the standard ports of the keyboard controller. They
    // cannot affect memory, and only this module uses them.
    unsafe { Port::new(address) }
}

static MOUSE: Queue = Queue::new();

/// Bytes from the interrupt handler to the kernel's main loop.
struct Queue {
    bytes: [AtomicU8; 128],
    /// Total numbers of bytes put in and taken out.
    written: AtomicUsize,
    read: AtomicUsize,
}

static KEYBOARD: Queue = Queue::new();

impl Queue {
    const fn new() -> Self {
        Self {
            bytes: [const { AtomicU8::new(0) }; 128],
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    fn is_empty(&self) -> bool {
        self.read.load(Ordering::Relaxed) == self.written.load(Ordering::Acquire)
    }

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

/// Handles the interrupts of both devices, which share one controller. They
/// must go to the same processor, because each queue has one writer only.
pub fn on_interrupt() {
    // Stop after a few bytes, in case a broken controller is always full.
    for _ in 0..16 {
        let status = port(COMMAND).read();
        if status & OUTPUT_FULL == 0 {
            break;
        }
        let byte = port(DATA).read();
        if status & FROM_MOUSE == 0 {
            KEYBOARD.push(byte);
        } else {
            MOUSE.push(byte);
        }
    }
    console::notify();
}

pub fn next_byte() -> Option<u8> {
    KEYBOARD.pop()
}

pub fn next_mouse_byte() -> Option<u8> {
    MOUSE.pop()
}

pub fn has_bytes() -> bool {
    !KEYBOARD.is_empty() || !MOUSE.is_empty()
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
    const ENABLE_KEYBOARD: u8 = 0xae;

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

/// Sends a byte to the mouse and waits until it agrees.
fn tell_mouse(byte: u8) -> Option<()> {
    const TO_MOUSE: u8 = 0xd4;
    send(COMMAND, TO_MOUSE)?;
    send(DATA, byte)?;
    (receive_from_mouse()? == ACCEPTED).then_some(())
}

fn receive_from_mouse() -> Option<u8> {
    // Keys that are pressed meanwhile are lost.
    for _ in 0..16 {
        wait_for(OUTPUT_FULL, OUTPUT_FULL)?;
        let from_mouse = port(COMMAND).read() & FROM_MOUSE != 0;
        let byte = port(DATA).read();
        if from_mouse {
            return Some(byte);
        }
    }
    None
}

/// Sets up the mouse, after the keyboard. Returns whether it has a wheel, or
/// `None` if there is no mouse.
pub fn init_mouse() -> Option<bool> {
    const ENABLE_MOUSE: u8 = 0xa8;
    const DEFAULTS: u8 = 0xf6;
    const SET_RATE: u8 = 0xf3;
    const IDENTIFY: u8 = 0xf2;
    const WHEEL_MOUSE: u8 = 3;
    send(COMMAND, ENABLE_MOUSE)?;
    tell_mouse(DEFAULTS)?;
    // These three rates in a row turn the wheel on.
    for rate in [200, 100, 80] {
        tell_mouse(SET_RATE)?;
        tell_mouse(rate)?;
    }
    tell_mouse(IDENTIFY)?;
    let has_wheel = receive_from_mouse()? == WHEEL_MOUSE;
    // 100 reports per second.
    tell_mouse(SET_RATE)?;
    tell_mouse(100)?;
    tell_mouse(START_SENDING)?;

    send(COMMAND, READ_SETTINGS)?;
    let settings = receive()?;
    send(COMMAND, WRITE_SETTINGS)?;
    send(DATA, settings & !(1 << 5) | 1 << 1)?;
    Some(has_wheel)
}
