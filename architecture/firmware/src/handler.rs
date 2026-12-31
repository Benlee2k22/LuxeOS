use alloc::boxed::Box;
use alloc::rc::Rc;
use core::cell::Cell;
use core::ptr::NonNull;

use acpi::aml::AmlError;
use acpi::{Handle, Handler, PciAddress, RawPhysicalMapping};

use crate::Hardware;

/// Leads the interpreter's wishes to the hardware.
pub struct Adapter<H> {
    hardware: Rc<H>,
    locks: Rc<Cell<u32>>,
}

impl<H> Clone for Adapter<H> {
    fn clone(&self) -> Self {
        Self { hardware: self.hardware.clone(), locks: self.locks.clone() }
    }
}

impl<H: Hardware> Adapter<H> {
    pub fn new(hardware: Rc<H>) -> Self {
        Self { hardware, locks: Rc::new(Cell::new(0)) }
    }

    fn read<const N: usize>(&self, address: usize) -> [u8; N] {
        let mut bytes = [0; N];
        if self.hardware.read_memory(address as u64, &mut bytes) {
            bytes
        } else {
            // Missing hardware answers with ones everywhere.
            [0xff; N]
        }
    }

    fn write(&self, address: usize, bytes: &[u8]) {
        self.hardware.write_memory(address as u64, bytes);
    }

    fn pci(&self, address: PciAddress, offset: u16, width: u8) -> u32 {
        // Only the first group of buses, as in nearly all computers.
        if address.segment() != 0 {
            return u32::MAX;
        }
        let place = (address.bus(), address.device(), address.function());
        self.hardware.read_pci(place, offset, width)
    }
}

/// Number of 64-bit pieces that hold some bytes.
fn pieces(size: usize) -> usize {
    size.div_ceil(8).max(1)
}

impl<H: Hardware> Handler for Adapter<H> {
    /// Hands out a copy. That is enough for tables, which never change.
    unsafe fn map_physical_region<T>(&self, address: usize, size: usize) -> RawPhysicalMapping<T> {
        // Older tables are shorter than what `T` has room for. The rest stays empty.
        let whole = size.max(size_of::<T>());
        let mut copy = alloc::vec![0u64; pieces(whole)].into_boxed_slice();
        let mut bytes = alloc::vec![0; copy.len() * 8];
        if self.hardware.read_memory(address as u64, &mut bytes[..size]) {
            for (piece, bytes) in copy.iter_mut().zip(bytes.as_chunks::<8>().0) {
                *piece = u64::from_ne_bytes(*bytes);
            }
        }
        assert!(align_of::<T>() <= align_of::<u64>());
        let start = NonNull::from(Box::leak(copy)).cast::<T>();
        // SAFETY: the copy is new, large enough and aligned. It stays until
        // `unmap_physical_region` takes it back.
        unsafe { RawPhysicalMapping::new(address, start, size, whole) }
    }

    unsafe fn unmap_physical_region<T>(&self, region: RawPhysicalMapping<T>) {
        let length = pieces(region.mapped_length());
        // SAFETY: this came from `map_physical_region` with the same length, and the
        // caller gives it up.
        unsafe {
            let start = region.virtual_start().cast::<u64>().as_ptr();
            drop(Box::from_raw(core::ptr::slice_from_raw_parts_mut(start, length)));
        }
    }

    fn read_u8(&self, address: usize) -> u8 {
        self.read::<1>(address)[0]
    }
    fn read_u16(&self, address: usize) -> u16 {
        u16::from_le_bytes(self.read(address))
    }
    fn read_u32(&self, address: usize) -> u32 {
        u32::from_le_bytes(self.read(address))
    }
    fn read_u64(&self, address: usize) -> u64 {
        u64::from_le_bytes(self.read(address))
    }

    fn write_u8(&self, address: usize, value: u8) {
        self.write(address, &[value]);
    }
    fn write_u16(&self, address: usize, value: u16) {
        self.write(address, &value.to_le_bytes());
    }
    fn write_u32(&self, address: usize, value: u32) {
        self.write(address, &value.to_le_bytes());
    }
    fn write_u64(&self, address: usize, value: u64) {
        self.write(address, &value.to_le_bytes());
    }

    fn read_io_u8(&self, port: u16) -> u8 {
        self.hardware.read_port(port, 1) as u8
    }
    fn read_io_u16(&self, port: u16) -> u16 {
        self.hardware.read_port(port, 2) as u16
    }
    fn read_io_u32(&self, port: u16) -> u32 {
        self.hardware.read_port(port, 4)
    }

    fn write_io_u8(&self, port: u16, value: u8) {
        self.hardware.write_port(port, 1, value.into());
    }
    fn write_io_u16(&self, port: u16, value: u16) {
        self.hardware.write_port(port, 2, value.into());
    }
    fn write_io_u32(&self, port: u16, value: u32) {
        self.hardware.write_port(port, 4, value);
    }

    fn read_pci_u8(&self, address: PciAddress, offset: u16) -> u8 {
        self.pci(address, offset, 1) as u8
    }
    fn read_pci_u16(&self, address: PciAddress, offset: u16) -> u16 {
        self.pci(address, offset, 2) as u16
    }
    fn read_pci_u32(&self, address: PciAddress, offset: u16) -> u32 {
        self.pci(address, offset, 4)
    }

    // Drivers rely on the settings of their devices, so nobody else changes them.
    fn write_pci_u8(&self, _: PciAddress, _: u16, _: u8) {}
    fn write_pci_u16(&self, _: PciAddress, _: u16, _: u16) {}
    fn write_pci_u32(&self, _: PciAddress, _: u16, _: u32) {}

    fn nanos_since_boot(&self) -> u64 {
        self.hardware.time() * 1000
    }

    fn stall(&self, micros: u64) {
        self.hardware.sleep(micros);
    }

    fn sleep(&self, millis: u64) {
        self.hardware.sleep(millis.saturating_mul(1000));
    }

    // There is only one thread, which may take a lock again. So nobody ever waits.
    fn create_mutex(&self) -> Handle {
        self.locks.set(self.locks.get() + 1);
        Handle(self.locks.get())
    }

    fn acquire(&self, _: Handle, _: u16) -> Result<(), AmlError> {
        Ok(())
    }

    fn release(&self, _: Handle) {}

    fn handle_fatal_error(&self, _: u8, _: u32, _: u64) {}
}
