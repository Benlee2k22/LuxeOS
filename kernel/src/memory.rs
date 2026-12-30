//! Physical memory as described by the bootloader. Phase 2 builds the page
//! allocator on top of this.

use luxe_acpi::PhysicalMemory;
use luxe_boot_protocol::{BootInfo, DIRECT_MAP_BASE, MemoryKind, MemoryRegion};

/// # Safety
///
/// `info` must come from the bootloader, and its region array must still be
/// mapped and never be written while the result is in use.
pub unsafe fn boot_regions(info: &BootInfo) -> &'static [MemoryRegion] {
    // SAFETY: guaranteed by the caller. `MemoryRegion` holds only integers.
    unsafe {
        core::slice::from_raw_parts(
            info.memory_regions as *const MemoryRegion,
            info.memory_region_count as usize,
        )
    }
}

pub fn kind_name(kind: MemoryKind) -> &'static str {
    match kind {
        MemoryKind::USABLE => "usable",
        MemoryKind::LOADER => "bootloader",
        MemoryKind::KERNEL => "kernel",
        MemoryKind::ACPI_TABLES => "ACPI tables",
        MemoryKind::ACPI_NVS => "ACPI NVS",
        MemoryKind::FIRMWARE_RUNTIME => "firmware runtime",
        MemoryKind::MMIO => "device",
        MemoryKind::FAULTY => "faulty",
        _ => "reserved",
    }
}

/// Read access to RAM that holds firmware tables.
pub struct DirectMap {
    regions: &'static [MemoryRegion],
    size: u64,
}

impl DirectMap {
    pub fn new(info: &BootInfo) -> Self {
        // SAFETY: `_start` checked `info`, and the kernel never writes the map.
        Self { regions: unsafe { boot_regions(info) }, size: info.direct_map_size }
    }
}

impl PhysicalMemory for DirectMap {
    fn read(&self, address: u64, len: usize) -> Option<&[u8]> {
        let end = address.checked_add(len as u64)?;
        // Firmware tables live in memory the firmware set aside. Refusing all
        // other addresses keeps a bad table from reaching kernel memory or
        // device registers.
        let allowed = self.regions.iter().any(|r| {
            matches!(
                r.kind,
                MemoryKind::ACPI_TABLES
                    | MemoryKind::ACPI_NVS
                    | MemoryKind::FIRMWARE_RUNTIME
                    | MemoryKind::RESERVED
            ) && r.start <= address
                && end <= r.end()
        });
        if !allowed || end > self.size {
            return None;
        }
        // SAFETY: the range is inside the direct map and inside one region the
        // kernel never writes to, so it is mapped and does not change.
        Some(unsafe { core::slice::from_raw_parts((DIRECT_MAP_BASE + address) as *const u8, len) })
    }
}
