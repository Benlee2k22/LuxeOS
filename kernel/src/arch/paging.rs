//! The kernel's page tables. The bootloader builds the first ones, the kernel
//! tightens them and adds its own mappings.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use luxe_boot_protocol::{DIRECT_MAP_BASE, PAGE_SIZE};

const PRESENT: u64 = 1;
const WRITABLE: u64 = 1 << 1;
const USER: u64 = 1 << 2;
const WRITE_THROUGH: u64 = 1 << 3;
const NO_CACHE: u64 = 1 << 4;
const LARGE: u64 = 1 << 7;
/// Chooses entry 4 of the attribute table. Only for the lowest level, where this
/// bit does not mean "large".
const WRITE_COMBINING: u64 = 1 << 7;
const NO_EXECUTE: u64 = 1 << 63;
const ADDRESS_MASK: u64 = 0x000f_ffff_ffff_f000;

/// The tables of the kernel itself, without any program.
static KERNEL_ROOT: AtomicU64 = AtomicU64::new(0);

pub fn kernel_root() -> u64 {
    KERNEL_ROOT.load(Ordering::Relaxed)
}

/// The tables in use on the current processor.
pub fn root() -> u64 {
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
    KERNEL_ROOT.store(root(), Ordering::Relaxed);
    flush();
}

/// Makes this processor forget all address translations.
pub fn flush() {
    // SAFETY: the tables stay the same. No page is marked global.
    unsafe { activate(root()) };
}

/// # Safety
///
/// `root` must be a complete set of tables that contains the whole kernel.
pub unsafe fn activate(root: u64) {
    // SAFETY: guaranteed by the caller.
    unsafe { asm!("mov cr3, {}", in(reg) root, options(nostack, preserves_flags)) };
}

#[derive(Clone, Copy)]
pub enum Kind {
    /// Kernel memory: read and write, never execute.
    Memory,
    /// Device registers: also never cached.
    Device,
    /// Kernel code. Only used to start processors.
    Code,
    /// Memory of a program.
    Program { write: bool, execute: bool },
    /// Screen memory for a program: writes are collected and never cached.
    Screen,
}

/// The entry for `virt` in the lowest table. With `new_table`, missing tables
/// on the way are created from the pages it returns.
///
/// # Safety
///
/// `root` must be a live set of tables that nothing else changes at the same
/// time, and `new_table` must return unused, zeroed pages.
unsafe fn find_entry(
    root: u64,
    virt: u64,
    mut new_table: impl FnMut() -> Option<u64>,
) -> Option<*mut u64> {
    // Programs may use a page only if every level allows it.
    let user = if virt < 1 << 47 { USER } else { 0 };
    let mut table = root;
    for level in [3, 2, 1] {
        let slot = entry_at(table, virt >> (12 + 9 * level));
        // SAFETY: `slot` is in a live page table, seen through the direct map.
        let mut entry = unsafe { slot.read() };
        if entry & PRESENT == 0 {
            entry = new_table()? | PRESENT | WRITABLE | user;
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
/// As for `find_entry`. `virt` must be unused, and `phys` must be a page that is
/// safe to access in this way.
pub unsafe fn map(
    root: u64,
    virt: u64,
    phys: u64,
    kind: Kind,
    new_table: impl FnMut() -> Option<u64>,
) -> Option<()> {
    debug_assert!(virt.is_multiple_of(PAGE_SIZE) && phys.is_multiple_of(PAGE_SIZE));
    let flags = PRESENT
        | match kind {
            Kind::Memory => WRITABLE | NO_EXECUTE,
            Kind::Device => WRITABLE | NO_EXECUTE | NO_CACHE | WRITE_THROUGH,
            Kind::Code => 0,
            Kind::Screen => USER | WRITABLE | NO_EXECUTE | WRITE_COMBINING,
            Kind::Program { write: true, .. } => USER | WRITABLE | NO_EXECUTE,
            Kind::Program { execute: true, .. } => USER,
            Kind::Program { .. } => USER | NO_EXECUTE,
        };
    // SAFETY: guaranteed by the caller.
    let slot = unsafe { find_entry(root, virt, new_table)? };
    // SAFETY: `slot` is a live entry. Changing an absent one needs no flush.
    unsafe {
        if slot.read() != 0 {
            return None;
        }
        slot.write(phys | flags);
    }
    Some(())
}

/// Returns the physical address of a mapped page.
///
/// # Safety
///
/// As for `find_entry`.
pub unsafe fn translate(root: u64, virt: u64) -> Option<u64> {
    // SAFETY: guaranteed by the caller.
    let entry = unsafe { find_entry(root, virt, || None)?.read() };
    (entry & PRESENT != 0).then_some(entry & ADDRESS_MASK)
}

/// First half of removing a page: makes it unreachable, but remembers what was
/// there. `tlb::flush_everywhere` must follow before `take_unmapped`.
///
/// # Safety
///
/// As for `find_entry`. Nothing may use the page afterwards.
pub unsafe fn unmap(root: u64, virt: u64) {
    // SAFETY: guaranteed by the caller.
    unsafe {
        if let Some(slot) = find_entry(root, virt, || None) {
            slot.write(slot.read() & !PRESENT);
        }
    }
}

/// Second half: clears the entry and returns the physical page, which is free
/// for other uses now.
///
/// # Safety
///
/// As for `find_entry`, after `unmap` and a flush on all processors.
pub unsafe fn take_unmapped(root: u64, virt: u64) -> Option<u64> {
    // SAFETY: guaranteed by the caller.
    let entry = unsafe { find_entry(root, virt, || None)?.replace(0) };
    (entry != 0).then_some(entry & ADDRESS_MASK)
}

/// Fills a new top-level table with the kernel's half.
///
/// All programs share the tables below it, so later changes to kernel mappings
/// show up everywhere. The top level itself must not change any more.
///
/// # Safety
///
/// `new` must be an unused, zeroed page.
pub unsafe fn copy_kernel_half(new: u64) {
    for index in 256..512 {
        // SAFETY: both are whole tables in the direct map.
        unsafe { entry_at(new, index).write(entry_at(kernel_root(), index).read()) };
    }
}

/// Hands every page and table of a program's half to `free`.
///
/// # Safety
///
/// No processor may use the tables any more. All mapped pages must belong to
/// the program alone.
pub unsafe fn free_program_half(root: u64, free: &mut impl FnMut(u64)) {
    for index in 0..256 {
        // SAFETY: guaranteed by the caller.
        unsafe { free_below(entry_at(root, index).read(), 3, free) };
    }
}

/// # Safety
///
/// As for `free_program_half`. `entry` must come from a table at `level`.
unsafe fn free_below(entry: u64, level: u32, free: &mut impl FnMut(u64)) {
    if entry == 0 {
        return;
    }
    let address = entry & ADDRESS_MASK;
    if level > 0 {
        for index in 0..512 {
            // SAFETY: the entry points to a table one level down.
            unsafe { free_below(entry_at(address, index).read(), level - 1, free) };
        }
    }
    free(address);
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
