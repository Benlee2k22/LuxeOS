//! Builds the page tables the kernel starts with.
//!
//! | Range                 | Contents                 | Access               |
//! |-----------------------|--------------------------|----------------------|
//! | `0`                   | Identity map, temporary  | read, write, execute |
//! | `DIRECT_MAP_BASE`     | All physical memory      | read, write          |
//! | `FRAMEBUFFER_BASE`    | Screen, write-combining  | read, write          |
//! | `KERNEL_BASE`         | Kernel image             | per section          |
//! | below `KERNEL_STACK_TOP` | Boot stack, guard page | read, write         |
//!
//! The kernel removes the identity map as soon as it runs.

use alloc::format;

use luxe_boot_protocol::{DIRECT_MAP_BASE, LARGE_PAGE_SIZE, PAGE_SIZE};

use crate::{Result, allocate};

const PRESENT: u64 = 1;
const WRITABLE: u64 = 1 << 1;
const LARGE: u64 = 1 << 7;
/// In a 4 KiB entry, selects PAT entry 4. `handoff` sets that entry to
/// write-combining.
const PAT_4K: u64 = 1 << 7;
const NO_EXECUTE: u64 = 1 << 63;
const ADDRESS_MASK: u64 = 0x000f_ffff_ffff_f000;

#[derive(Clone, Copy, PartialEq)]
pub enum Access {
    Code,
    ReadOnly,
    Data,
    Framebuffer,
}

impl Access {
    fn flags(self) -> u64 {
        match self {
            Self::Code => PRESENT,
            Self::ReadOnly => PRESENT | NO_EXECUTE,
            Self::Data => PRESENT | WRITABLE | NO_EXECUTE,
            Self::Framebuffer => PRESENT | WRITABLE | NO_EXECUTE | PAT_4K,
        }
    }
}

pub struct AddressSpace {
    root: u64,
}

fn index(address: u64, level: u32) -> usize {
    (address >> (12 + 9 * level)) as usize & 511
}

fn entry(table: u64, index: usize) -> *mut u64 {
    debug_assert!(index < 512);
    (table + index as u64 * 8) as *mut u64
}

impl AddressSpace {
    pub fn new() -> Result<Self> {
        Ok(Self { root: allocate(PAGE_SIZE)? })
    }

    /// Physical address of the top-level table.
    pub fn root(&self) -> u64 {
        self.root
    }

    /// Returns the table below `table[index]`, creating it if needed.
    fn descend(table: u64, index: usize) -> Result<u64> {
        let slot = entry(table, index);
        // SAFETY: every table is a page from `allocate`, identity-mapped by the
        // firmware, and `index` is below 512.
        let value = unsafe { slot.read() };
        if value & PRESENT != 0 {
            return Ok(value & ADDRESS_MASK);
        }
        let next = allocate(PAGE_SIZE)?;
        // SAFETY: as above. Restrictions are applied in the lowest level only.
        unsafe { slot.write(next | PRESENT | WRITABLE) };
        Ok(next)
    }

    /// Maps `size` bytes at `virt` to `phys` using 4 KiB pages.
    pub fn map(&mut self, virt: u64, phys: u64, size: u64, access: Access) -> Result<()> {
        if !virt.is_multiple_of(PAGE_SIZE) || !phys.is_multiple_of(PAGE_SIZE) {
            return Err(format!("Cannot map {phys:#x} at {virt:#x}: not page aligned."));
        }
        for offset in (0..size).step_by(PAGE_SIZE as usize) {
            let address = virt + offset;
            let mut table = self.root;
            for level in [3, 2, 1] {
                table = Self::descend(table, index(address, level))?;
            }
            let slot = entry(table, index(address, 0));
            // SAFETY: `slot` is inside a table page owned by `self`.
            unsafe { slot.write((phys + offset) | access.flags()) };
        }
        Ok(())
    }

    /// Maps physical memory below `top` twice: at its own address, for the
    /// jump into the kernel, and at `DIRECT_MAP_BASE`.
    ///
    /// `skip` is left out. The framebuffer has its own mapping, and mapping one
    /// address with two cache types is not allowed.
    pub fn map_physical_memory(&mut self, top: u64, skip: Option<(u64, u64)>) -> Result<()> {
        let directory = Self::descend(self.root, 0)?;
        for phys in (0..top).step_by(LARGE_PAGE_SIZE as usize) {
            if skip.is_some_and(|(start, end)| phys < end && phys + LARGE_PAGE_SIZE > start) {
                continue;
            }
            let table = Self::descend(directory, index(phys, 2))?;
            let slot = entry(table, index(phys, 1));
            // SAFETY: `slot` is inside a table page owned by `self`.
            unsafe { slot.write(phys | PRESENT | WRITABLE | LARGE) };
        }
        // Both views share their lower tables. The no-execute bit in the
        // top-level entry applies to everything below it.
        let slot = entry(self.root, index(DIRECT_MAP_BASE, 3));
        // SAFETY: `slot` is inside the top-level table owned by `self`.
        unsafe { slot.write(directory | PRESENT | WRITABLE | NO_EXECUTE) };
        Ok(())
    }
}
