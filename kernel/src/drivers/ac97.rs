//! Sound chips of the kind AC'97, which old PCs had and VirtualBox imitates.

use luxe_pci::Device;

use super::{Buffer, PciPorts, Problem, SOUND_RING, SoundCard, wait_until};
use crate::arch::port;

/// Registers of the mixer, behind the first port.
const RESET: u16 = 0x00;
const MASTER_VOLUME: u16 = 0x02;
const WAVE_VOLUME: u16 = 0x18;

/// Registers for transfers, behind the second port.
const LIST: u16 = 0x10;
const CURRENT: u16 = 0x14;
const LAST: u16 = 0x15;
const STATUS: u16 = 0x16;
const LEFT: u16 = 0x18;
const CONTROL: u16 = 0x1b;
const GLOBAL_CONTROL: u16 = 0x2c;
const GLOBAL_STATUS: u16 = 0x30;

const PARTS: usize = 32;
const PART: usize = SOUND_RING / PARTS;

struct Ac97 {
    mixer: u16,
    transfer: u16,
    ring: Buffer,
    list: Buffer,
}

impl Ac97 {
    fn write_8(&self, register: u16, value: u8) {
        // SAFETY: the port belongs to this device. The only memory that it uses
        // is the ring and the list, which stay reserved.
        unsafe { port::Port::new(self.transfer + register).write(value) };
    }

    fn read_8(&self, register: u16) -> u8 {
        // SAFETY: as above.
        unsafe { port::Port::new(self.transfer + register).read() }
    }

    fn set_volume(&self, register: u16, value: u16) {
        // SAFETY: as above.
        unsafe { port::write_16(self.mixer + register, value) };
    }
}

pub fn start(device: &Device) -> Result<super::FoundSound, Problem> {
    device.enable_ports(&mut PciPorts);
    let port = |slot| device.port(&mut PciPorts, slot).ok_or("it has no ports");
    let (mixer, transfer) = (port(0)?, port(1)?);
    let ring = Buffer::new(SOUND_RING)?;
    let list = Buffer::new(PARTS * 8)?;
    if (ring.address + SOUND_RING as u64).max(list.address) >> 32 != 0 {
        return Err("it cannot reach the memory it was given");
    }
    let card = Ac97 { mixer, transfer, ring, list };
    // Wake the chip and wait until it answers.
    // SAFETY: as in `write_8`.
    unsafe { port::write_32(transfer + GLOBAL_CONTROL, 0b10) };
    wait_until(|| port::read_16(transfer + GLOBAL_STATUS) & 1 << 8 != 0)?;
    card.set_volume(RESET, 1);
    // Zeros are the full volume here, and 8 is where nothing gets louder.
    card.set_volume(MASTER_VOLUME, 0);
    card.set_volume(WAVE_VOLUME, 0x0808);
    for index in 0..PARTS {
        card.list.write(index * 8, (card.ring.address + (index * PART) as u64) as u32);
        // Counted in single numbers of 16 bits.
        card.list.write(index * 8 + 4, (PART / 2) as u32);
    }
    Ok(super::FoundSound { kind: "AC'97", card: alloc::boxed::Box::new(card) })
}

impl SoundCard for Ac97 {
    fn ring(&self) -> &Buffer {
        &self.ring
    }

    fn play(&mut self) {
        self.write_8(CONTROL, 0b10);
        let _ = wait_until(|| self.read_8(CONTROL) & 0b10 == 0);
        // SAFETY: the list stays reserved and describes only the ring.
        unsafe { port::write_32(self.transfer + LIST, self.list.address as u32) };
        self.write_8(LAST, PARTS as u8 - 1);
        self.write_8(CONTROL, 1);
    }

    fn stop(&mut self) {
        self.write_8(CONTROL, 0);
    }

    fn position(&mut self) -> usize {
        let (mut part, mut left);
        loop {
            part = self.read_8(CURRENT);
            left = port::read_16(self.transfer + LEFT);
            // The next part may begin between the two.
            if self.read_8(CURRENT) == part {
                break;
            }
        }
        // It stops at the last part, so move that ahead.
        self.write_8(LAST, part.wrapping_sub(1) % PARTS as u8);
        // SAFETY: clears old events of this device.
        unsafe { port::write_16(self.transfer + STATUS, 0b1_1100) };
        let done = PART.saturating_sub(usize::from(left) * 2);
        (usize::from(part) % PARTS * PART + done) % SOUND_RING
    }
}
