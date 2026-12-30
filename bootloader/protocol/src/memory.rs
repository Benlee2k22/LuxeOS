//! Physical memory regions as reported by the firmware.

use crate::PAGE_SIZE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct MemoryKind(pub u32);

impl MemoryKind {
    /// Not RAM the kernel may ever use, or an unknown type.
    pub const RESERVED: Self = Self(0);
    /// Free for general use.
    pub const USABLE: Self = Self(1);
    /// Used by the bootloader itself. Free once the kernel has started.
    pub const LOADER: Self = Self(2);
    /// Kernel image, stack, page tables, boot information and back buffer.
    pub const KERNEL: Self = Self(3);
    /// Free once the ACPI tables have been read.
    pub const ACPI_TABLES: Self = Self(4);
    pub const ACPI_NVS: Self = Self(5);
    pub const FIRMWARE_RUNTIME: Self = Self(6);
    pub const MMIO: Self = Self(7);
    pub const FAULTY: Self = Self(8);

    pub fn is_ram(self) -> bool {
        !matches!(self, Self::RESERVED | Self::MMIO | Self::FAULTY)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct MemoryRegion {
    pub start: u64,
    pub pages: u64,
    pub kind: MemoryKind,
    pub reserved: u32,
}

impl MemoryRegion {
    pub fn new(start: u64, pages: u64, kind: MemoryKind) -> Self {
        Self { start, pages, kind, reserved: 0 }
    }

    pub fn bytes(&self) -> u64 {
        self.pages.saturating_mul(PAGE_SIZE)
    }

    pub fn end(&self) -> u64 {
        self.start.saturating_add(self.bytes())
    }
}

/// Totals over a memory map, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemorySummary {
    /// RAM described by the firmware.
    pub total: u64,
    /// RAM that is free now or can be reclaimed after start-up.
    pub available: u64,
    /// RAM holding the kernel and its boot data.
    pub kernel: u64,
    /// The largest single free region.
    pub largest_free: u64,
}

impl MemorySummary {
    pub fn from_regions(regions: &[MemoryRegion]) -> Self {
        let mut summary = Self::default();
        for region in regions {
            let bytes = region.bytes();
            if region.kind.is_ram() {
                summary.total += bytes;
            }
            match region.kind {
                MemoryKind::USABLE => {
                    summary.available += bytes;
                    summary.largest_free = summary.largest_free.max(bytes);
                }
                MemoryKind::LOADER | MemoryKind::ACPI_TABLES => summary.available += bytes,
                MemoryKind::KERNEL => summary.kernel += bytes,
                _ => {}
            }
        }
        summary
    }
}

/// Adds `region` to `regions[..count]`, merging it with the previous entry when
/// they touch and have the same kind. Returns the new count, or `None` when the
/// array is full.
pub fn push_region(
    regions: &mut [MemoryRegion],
    count: usize,
    region: MemoryRegion,
) -> Option<usize> {
    if region.pages == 0 {
        return Some(count);
    }
    if let Some(last) = count.checked_sub(1).and_then(|i| regions.get_mut(i))
        && last.kind == region.kind
        && last.end() == region.start
    {
        last.pages += region.pages;
        return Some(count);
    }
    *regions.get_mut(count)? = region;
    Some(count + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY: MemoryRegion =
        MemoryRegion { start: 0, pages: 0, kind: MemoryKind::RESERVED, reserved: 0 };

    #[test]
    fn touching_regions_of_one_kind_merge() {
        let mut map = [EMPTY; 4];
        let mut n = 0;
        for (start, pages, kind) in [
            (0x0000, 1, MemoryKind::USABLE),
            (0x1000, 2, MemoryKind::USABLE),
            (0x3000, 1, MemoryKind::KERNEL),
            (0x5000, 1, MemoryKind::KERNEL),
        ] {
            n = push_region(&mut map, n, MemoryRegion::new(start, pages, kind)).unwrap();
        }
        assert_eq!(n, 3);
        assert_eq!(map[0].pages, 3);
    }

    #[test]
    fn full_map_is_reported() {
        let mut map = [EMPTY; 1];
        let a = MemoryRegion::new(0, 1, MemoryKind::USABLE);
        let b = MemoryRegion::new(0x9000, 1, MemoryKind::USABLE);
        assert_eq!(push_region(&mut map, 0, a), Some(1));
        assert_eq!(push_region(&mut map, 1, b), None);
    }

    #[test]
    fn summary_ignores_mmio() {
        let map = [
            MemoryRegion::new(0, 10, MemoryKind::USABLE),
            MemoryRegion::new(0x10000, 2, MemoryKind::LOADER),
            MemoryRegion::new(0x20000, 3, MemoryKind::KERNEL),
            MemoryRegion::new(0x8000_0000, 1000, MemoryKind::MMIO),
        ];
        let s = MemorySummary::from_regions(&map);
        assert_eq!(s.total, 15 * PAGE_SIZE);
        assert_eq!(s.available, 12 * PAGE_SIZE);
        assert_eq!(s.kernel, 3 * PAGE_SIZE);
        assert_eq!(s.largest_free, 10 * PAGE_SIZE);
    }
}
