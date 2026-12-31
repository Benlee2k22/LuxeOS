//! What the program `firmware` needs. No other program can use it meanwhile.

use luxe_abi::{self as abi, Error};

use crate::files::Handle;
use crate::{call, harmless};

pub struct Firmware(Handle);

impl Firmware {
    pub fn take() -> Result<Self, Error> {
        harmless(abi::TAKE_FIRMWARE, [0; 4]).map(|number| Self(Handle::from_number(number)))
    }

    fn values(&self, what: u64, size: usize, place: u64, value: u64) -> [u64; 4] {
        [self.0.number(), what | (size as u64) << 8, place, value]
    }

    /// Physical address of the first table.
    pub fn root(&self) -> Result<u64, Error> {
        harmless(abi::FIRMWARE, self.values(abi::FIRMWARE_ROOT, 0, 0, 0))
    }

    pub fn read_memory(&self, address: u64, into: &mut [u8]) -> Result<(), Error> {
        const LARGEST: usize = 4096;
        // The kernel gives at most one page of registers at once.
        for (index, piece) in into.chunks_mut(LARGEST).enumerate() {
            let place = address + (index * LARGEST) as u64;
            let to = piece.as_mut_ptr() as u64;
            // SAFETY: the kernel only writes into the buffer.
            unsafe {
                call(abi::FIRMWARE, self.values(abi::FIRMWARE_READ, piece.len(), place, to))
            }?;
        }
        Ok(())
    }

    pub fn write_memory(&self, address: u64, from: &[u8]) -> Result<(), Error> {
        let values = self.values(abi::FIRMWARE_WRITE, from.len(), address, from.as_ptr() as u64);
        harmless(abi::FIRMWARE, values).map(|_| ())
    }

    /// `width` is 1, 2 or 4 bytes.
    pub fn read_port(&self, port: u16, width: u8) -> Result<u32, Error> {
        let values = self.values(abi::FIRMWARE_PORT_READ, width.into(), port.into(), 0);
        harmless(abi::FIRMWARE, values).map(|value| value as u32)
    }

    pub fn write_port(&self, port: u16, width: u8, value: u32) -> Result<(), Error> {
        let what = abi::FIRMWARE_PORT_WRITE;
        harmless(abi::FIRMWARE, self.values(what, width.into(), port.into(), value.into()))
            .map(|_| ())
    }

    /// Reads four bytes of the settings of a PCI device.
    pub fn read_pci(&self, (bus, device, function): (u8, u8, u8), register: u8) -> u32 {
        let place = u32::from_le_bytes([register, function, device, bus]);
        let values = self.values(abi::FIRMWARE_PCI_READ, 0, place.into(), 0);
        harmless(abi::FIRMWARE, values).map_or(u32::MAX, |value| value as u32)
    }

    /// Tells everybody what was found out, in the form of `REPORT_POWER`.
    pub fn report(&self, text: &str) -> Result<(), Error> {
        let values = self.values(abi::FIRMWARE_REPORT, text.len(), 0, text.as_ptr() as u64);
        harmless(abi::FIRMWARE, values).map(|_| ())
    }
}
