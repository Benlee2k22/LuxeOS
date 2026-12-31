//! The mouse of VirtualBox.
//!
//! VirtualBox can tell where the pointer of the host is, so that the mouse moves
//! in and out of the window freely. Requests are blocks of memory whose address
//! is written to a port. Buttons and the wheel still come from the PS/2 mouse,
//! which also sends an interrupt for every movement.

use luxe_pci::{ConfigSpace, Device};

use super::{Buffer, Problem};
use crate::arch::pci::PciPorts;
use crate::arch::port;
use crate::sync::SpinLock;

const VERSION: u32 = 0x0001_0001;
const GET_MOUSE: u32 = 1;
const SET_MOUSE: u32 = 2;
const SET_POINTER: u32 = 3;
const REPORT_GUEST: u32 = 50;
const HEADER: usize = 24;

const GUEST_CAN_POSITION: u32 = 1;
const HOST_WANTS_POSITION: u32 = 1 << 1;

struct Mouse {
    port: u16,
    memory: Buffer,
}

static MOUSE: SpinLock<Option<Mouse>> = SpinLock::new(None);

/// Tells VirtualBox that this system understands positions.
pub fn start(device: &Device) -> Result<(), Problem> {
    let port = device.port(&mut PciPorts, 0).ok_or("it has no ports")?;
    // Answer on ports. The rest of the settings stays as it is.
    let command = PciPorts.read(device.address, 0x04) & 0xffff;
    PciPorts.write(device.address, 0x04, command | 1 | 1 << 2);
    let memory = Buffer::new(4096)?;
    if memory.address >> 32 != 0 {
        return Err("it cannot reach the memory it was given");
    }
    let mouse = Mouse { port, memory };
    // Interface version 1.4 and an unknown kind of system.
    mouse.request(REPORT_GUEST, &[0x0001_0004, 0]).ok_or("it does not know this system")?;
    mouse
        .request(SET_MOUSE, &[GUEST_CAN_POSITION, 0, 0])
        .ok_or("it does not share the position of the mouse")?;
    *MOUSE.lock() = Some(mouse);
    Ok(())
}

/// Shows or hides the pointer of the host over the window. It has to go away
/// while a program draws its own.
pub fn show_host_pointer(visible: bool) {
    if let Some(mouse) = &*MOUSE.lock() {
        // Flags, hot spot, size and the start of a shape, which stays as it is.
        let _ = mouse.request(SET_POINTER, &[visible.into(), 0, 0, 0, 0, 0]);
    }
}

/// The place of the pointer, from 0 to 65,535 on both axes, if VirtualBox
/// shares it right now.
pub fn position() -> Option<(u16, u16)> {
    let guard = MOUSE.lock();
    let mouse = guard.as_ref()?;
    mouse.request(GET_MOUSE, &[0, 0, 0])?;
    let features: u32 = mouse.memory.read(HEADER);
    let (x, y): (i32, i32) = (mouse.memory.read(HEADER + 4), mouse.memory.read(HEADER + 8));
    let axis = |value: i32| value.clamp(0, 0xffff) as u16;
    (features & HOST_WANTS_POSITION != 0).then(|| (axis(x), axis(y)))
}

impl Mouse {
    /// Carries out a request with some numbers. Returns `None` if it failed.
    fn request(&self, kind: u32, numbers: &[u32]) -> Option<()> {
        const NOT_DONE: i32 = -1;
        let size = HEADER + numbers.len() * 4;
        self.memory.write(0, size as u32);
        self.memory.write(4, VERSION);
        self.memory.write(8, kind);
        self.memory.write(12, NOT_DONE);
        self.memory.write(16, 0u32);
        self.memory.write(20, 0u32);
        for (index, number) in numbers.iter().enumerate() {
            self.memory.write(HEADER + index * 4, *number);
        }
        // SAFETY: the port belongs to this device, which only uses the memory
        // of the request, and answers before the instruction ends.
        unsafe { port::write_32(self.port, self.memory.address as u32) };
        (self.memory.read::<i32>(12) >= 0).then_some(())
    }
}
