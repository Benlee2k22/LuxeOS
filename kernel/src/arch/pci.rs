//! Access to PCI configuration registers through the classic ports.

use luxe_pci::{Address, ConfigSpace};

use super::port;

/// Used by start-up code on the first processor only.
pub struct PciPorts;

impl ConfigSpace for PciPorts {
    fn read(&mut self, address: Address, offset: u8) -> u32 {
        port::read_pci(
            1 << 31
                | u32::from(address.bus) << 16
                | u32::from(address.device & 31) << 11
                | u32::from(address.function & 7) << 8
                | u32::from(offset & !3),
        )
    }
}
