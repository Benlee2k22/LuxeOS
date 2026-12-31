//! The contract between the Luxe OS bootloader and the Luxe Kernel.
//!
//! Everything here is plain data with a fixed layout. The kernel never sees a
//! UEFI type, so another bootloader (ARM64, for example) can fill in the same
//! structure.
#![cfg_attr(not(test), no_std)]

pub mod choice;
pub mod elf;
pub mod memory;

pub use memory::{MemoryKind, MemoryRegion, MemorySummary};

/// Identifies a valid [`BootInfo`]: "LUXEBOOT" in ASCII.
pub const BOOT_MAGIC: u64 = u64::from_be_bytes(*b"LUXEBOOT");
/// Increase whenever the layout of [`BootInfo`] changes.
pub const PROTOCOL_VERSION: u32 = 5;

pub const PAGE_SIZE: u64 = 4096;
pub const LARGE_PAGE_SIZE: u64 = 2 * 1024 * 1024;

/// All physical memory is mapped here, read/write and never executable.
pub const DIRECT_MAP_BASE: u64 = 0xffff_8000_0000_0000;
/// One top-level page table entry is used for the direct map.
pub const DIRECT_MAP_MAX: u64 = 512 * 1024 * 1024 * 1024;
/// The framebuffer is mapped here with write-combining caching.
pub const FRAMEBUFFER_BASE: u64 = 0xffff_ff00_0000_0000;
/// The kernel image is linked at this address. Must match `kernel/linker.ld`.
pub const KERNEL_BASE: u64 = 0xffff_ffff_8000_0000;
/// Top of the boot stack. The page below the stack is left unmapped.
pub const KERNEL_STACK_TOP: u64 = 0xffff_ffff_f000_0000;
pub const KERNEL_STACK_SIZE: u64 = 64 * 1024;

/// Byte order of a 32-bit framebuffer pixel, lowest address first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct PixelFormat(pub u32);

impl PixelFormat {
    /// No framebuffer is available.
    pub const NONE: Self = Self(0);
    pub const RGBX: Self = Self(1);
    pub const BGRX: Self = Self(2);
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct FramebufferInfo {
    /// Virtual address of the first pixel.
    pub address: u64,
    /// Virtual address of a RAM buffer of `width * height` 32-bit pixels.
    pub back_buffer: u64,
    pub width: u32,
    pub height: u32,
    /// Pixels (not bytes) from one row of the framebuffer to the next.
    pub stride: u32,
    pub format: PixelFormat,
}

impl FramebufferInfo {
    pub const NONE: Self = Self {
        address: 0,
        back_buffer: 0,
        width: 0,
        height: 0,
        stride: 0,
        format: PixelFormat::NONE,
    };
}

/// Handed to the kernel entry point by reference.
///
/// Fields only hold integers, so every bit pattern is a valid value and the
/// kernel can check `magic` before trusting anything else.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BootInfo {
    pub magic: u64,
    pub version: u32,
    pub memory_region_count: u32,
    /// Virtual address of an array of [`MemoryRegion`].
    pub memory_regions: u64,
    /// Physical memory below this address is present in the direct map.
    pub direct_map_size: u64,
    pub framebuffer: FramebufferInfo,
    /// Physical address of the ACPI RSDP, or 0.
    pub rsdp: u64,
    /// Size in bytes of the loaded kernel image, rounded up to whole pages.
    pub kernel_size: u64,
    /// Time stamp counter when the bootloader started.
    pub loader_start_tsc: u64,
    pub uefi_major: u16,
    pub uefi_minor: u16,
    pub firmware_revision: u32,
    /// ASCII, padded with zeros.
    pub firmware_vendor: [u8; 64],
    /// The copy of the system that starts, see [`choice::FOLDERS`].
    pub copy: u32,
    /// 1 if this copy is new and nobody knows yet whether it works.
    pub is_trial: u32,
}

impl BootInfo {
    pub fn firmware_vendor(&self) -> &str {
        let len =
            self.firmware_vendor.iter().position(|&b| b == 0).unwrap_or(self.firmware_vendor.len());
        core::str::from_utf8(&self.firmware_vendor[..len]).unwrap_or("Unknown")
    }
}
