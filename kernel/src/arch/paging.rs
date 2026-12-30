//! The kernel's page tables. The bootloader builds the first ones, the kernel
//! tightens them and adds its own mappings.

use core::arch::asm;

use luxe_boot_protocol::{DIRECT_MAP_BASE, PAGE_SIZE};

const PRESENT: u64 = 1;
const WRITABLE: u64 = 1 << 1;
const WRITE_THROUGH: u64 = 1 << 3;
const NO_CACHE: u64 = 1 << 4;
const LARGE: u64 = 1 << 7;
const NO_EXECUTE: u64 = 1 << 63;
const ADDRESS_MASK: u64 = 0x000f_ffff_ffff_f000;

fn root() -> u64 {
    let cr3: u64;
    // SAFETY: reading CR3 has no side effects, and the kernel runs in ring 0.
    unsafe { asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags)) };
    cr3 & ADDRESS_MASK
}

/// Removes the bootloader's temporary mapping of the lower half, so that null
/// and other stray pointers cause a fault.
///
/// # Safety
///
/// Nothing may use an address in the lower half any more, including the code
/// and stack of the caller.
pub unsafe fn remove_identity_map() {
    let table = (DIRECT_MAP_BASE + root()) as *mut u64;
    for index in 0..256 {
        // SAFETY: `table` is the live top-level table, seen through the direct
        // map. It has 512 entries, and the caller no longer needs these.
        unsafe { table.add(index).write_volatile(0) };
    }
    // SAFETY: reloading CR3 with its own value only drops cached translations.
    // No page is marked global.
    unsafe { asm!("mov cr3, {}", in(reg) root(), options(nostack, preserves_flags)) };
}

#[derive(Clone, Copy)]
pub enum Kind {
    /// Ordinary memory: read and write, never execute.
    Memory,
    /// Device registers: also never cached.
    Device,
}

/// The entry for `virt` in the lowest table. With `new_table`, missing tables
/// on the way are created from the pages it returns.
///
/// # Safety
///
/// Nothing else may use the page tables at the same time, and `new_table` must
/// return unused, zeroed pages in the direct map.
unsafe fn find_entry(virt: u64, mut new_table: impl FnMut() -> Option<u64>) -> Option<*mut u64> {
    let mut table = root();
    for level in [3, 2, 1] {
        let slot = entry_at(table, virt >> (12 + 9 * level));
        // SAFETY: `slot` is in a live page table, seen through the direct map.
        let mut entry = unsafe { slot.read() };
        if entry & PRESENT == 0 {
            entry = new_table()? | PRESENT | WRITABLE;
            // SAFETY: as above. The new table is empty, so this maps nothing.
            unsafe { slot.write(entry) };
        } else if entry & LARGE != 0 {
            return None;
        }
        table = entry & ADDRESS_MASK;
    }
    Some(entry_at(table, virt >> 12))
}

fn entry_at(table: u64, index: u64) -> *mut u64 {
    (DIRECT_MAP_BASE + table + (index & 511) * 8) as *mut u64
}

/// Maps one page. Returns `None` if a table cannot be allocated or the address
/// is taken.
///
/// # Safety
///
/// As for `find_entry`. `virt` must be an unused kernel address, and `phys`
/// must be a page that is safe to access in this way.
pub unsafe fn map(
    virt: u64,
    phys: u64,
    kind: Kind,
    new_table: impl FnMut() -> Option<u64>,
) -> Option<()> {
    debug_assert!(virt.is_multiple_of(PAGE_SIZE) && phys.is_multiple_of(PAGE_SIZE));
    let flags = match kind {
        Kind::Memory => PRESENT | WRITABLE | NO_EXECUTE,
        Kind::Device => PRESENT | WRITABLE | NO_EXECUTE | NO_CACHE | WRITE_THROUGH,
    };
    // SAFETY: guaranteed by the caller.
    let slot = unsafe { find_entry(virt, new_table)? };
    // SAFETY: `slot` is a live entry. Changing an absent one needs no flush.
    unsafe {
        if slot.read() & PRESENT != 0 {
            return None;
        }
        slot.write(phys | flags);
    }
    Some(())
}

/// Removes the mapping of one page and returns its physical address.
///
/// # Safety
///
/// As for `find_entry`. Nothing may use the page afterwards. Only the current
/// processor forgets the mapping, which is enough while just one is running.
pub unsafe fn unmap(virt: u64) -> Option<u64> {
    // SAFETY: guaranteed by the caller.
    let slot = unsafe { find_entry(virt, || None)? };
    // SAFETY: `slot` is a live entry, and the caller gives up the page.
    let entry = unsafe { slot.replace(0) };
    // SAFETY: only drops a cached translation.
    unsafe { asm!("invlpg [{}]", in(reg) virt, options(nostack, preserves_flags)) };
    (entry & PRESENT != 0).then_some(entry & ADDRESS_MASK)
}

#[derive(Default)]
pub struct Audit {
    pub small_pages: u64,
    pub large_pages: u64,
    pub writable_and_executable: u64,
}

/// Walks every live page table entry.
///
/// # Safety
///
/// Every page table must be reachable through the direct map, and nothing may
/// change them during the walk.
pub unsafe fn audit() -> Audit {
    let mut result = Audit::default();
    // SAFETY: passed on to the caller.
    unsafe { walk(root(), 3, true, true, &mut result) };
    result
}

/// # Safety
///
/// As for [`audit`]. `table` must be the physical address of a page table at
/// `level`.
unsafe fn walk(table: u64, level: u32, writable: bool, executable: bool, result: &mut Audit) {
    let entries = (DIRECT_MAP_BASE + table) as *const u64;
    for index in 0..512 {
        // SAFETY: a page table has 512 entries and is mapped, per the caller.
        let entry = unsafe { entries.add(index).read() };
        if entry & PRESENT == 0 {
            continue;
        }
        // A page is writable or executable only if every level allows it.
        let writable = writable && entry & WRITABLE != 0;
        let executable = executable && entry & NO_EXECUTE == 0;
        if level == 0 || (level < 3 && entry & LARGE != 0) {
            result.writable_and_executable += u64::from(writable && executable);
            if level == 0 {
                result.small_pages += 1;
            } else {
                result.large_pages += 1;
            }
        } else {
            // SAFETY: a present entry that is not a page points to a table one
            // level down.
            unsafe { walk(entry & ADDRESS_MASK, level - 1, writable, executable, result) };
        }
    }
}
