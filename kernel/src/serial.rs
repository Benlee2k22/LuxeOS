//! Driver for the first serial port (COM1), the kernel's log output.

use core::fmt;

use crate::arch::port::Port;
use crate::sync::SpinLock;

const BASE: u16 = 0x3f8;

pub static SERIAL: SpinLock<Serial> = SpinLock::new(Serial { working: false });

pub struct Serial {
    working: bool,
}

fn register(offset: u16) -> Port {
    // SAFETY: COM1 has eight registers, which cannot affect memory. Only this
    // module uses them, and always through the lock.
    unsafe { Port::new(BASE + offset) }
}

/// Sets up the port and sends one byte through the chip's loopback mode to
/// find out whether a port is really there.
pub fn init() -> Result<(), &'static str> {
    let mut serial = SERIAL.lock();
    register(1).write(0x00); // No interrupts.
    register(3).write(0x80); // Next two writes set the speed.
    register(0).write(0x01); // 115,200 baud.
    register(1).write(0x00);
    register(3).write(0x03); // 8 data bits, no parity, 1 stop bit.
    register(2).write(0xc7); // Clear and enable the buffers.
    register(4).write(0x1e); // Loopback mode.
    register(0).write(0xae);
    let mut echoed = false;
    for _ in 0..100_000 {
        if register(5).read() & 1 != 0 {
            echoed = register(0).read() == 0xae;
            break;
        }
    }
    register(4).write(0x0f); // Normal operation.
    serial.working = echoed;
    if echoed { Ok(()) } else { Err("No serial port found") }
}

impl Serial {
    fn send(&mut self, byte: u8) {
        // Wait for room, but never hang on a broken port.
        for _ in 0..1_000_000 {
            if register(5).read() & (1 << 5) != 0 {
                register(0).write(byte);
                return;
            }
            core::hint::spin_loop();
        }
        self.working = false;
    }
}

impl fmt::Write for Serial {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            if !self.working {
                break;
            }
            if byte == b'\n' {
                self.send(b'\r');
            }
            self.send(byte);
        }
        Ok(())
    }
}
