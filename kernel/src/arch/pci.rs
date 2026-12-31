//! Access to PCI configuration registers through the classic ports.

use luxe_pci::{Address, ConfigSpace};

use super::port;
use crate::sync::SpinLock;

pub struct PciPorts;

/// Every access takes two steps.
static LOCK: SpinLock<()> = SpinLock::new(());

fn selector(address: Address, offset: u8) -> u32 {
    1 << 31
        | u32::from(address.bus) << 16
        | u32::from(address.device & 31) << 11
        | u32::from(address.function & 7) << 8
        | u32::from(offset & !3)
}

impl ConfigSpace for PciPorts {
    fn read(&mut self, address: Address, offset: u8) -> u32 {
        let _guard = LOCK.lock();
        port::read_pci(selector(address, offset))
    }

    fn write(&mut self, address: Address, offset: u8, value: u32) {
        let _guard = LOCK.lock();
        // SAFETY: only drivers use this, to turn on devices they control. They
        // tell a device which memory to use only after preparing it.
        unsafe { port::write_pci(selector(address, offset), value) };
    }
}
