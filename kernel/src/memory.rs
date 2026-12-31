//! Memory management: physical pages, the kernel's address space and the heap.

use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::ptr::{NonNull, null_mut};

use luxe_acpi::PhysicalMemory;
use luxe_boot_protocol::{BootInfo, DIRECT_MAP_BASE, MemoryKind, MemoryRegion, PAGE_SIZE};
use luxe_memory::{Bitmap, Heap, PageSource};

use crate::arch::paging::{self, Kind};
use crate::arch::tlb;
use crate::sync::SpinLock;

/// Physical pages. The number of a page is its address divided by its size.
static FRAMES: SpinLock<Option<Bitmap>> = SpinLock::new(None);

/// Addresses for blocks of several pages and for device registers.
const AREA_BASE: u64 = 0xffff_c000_0000_0000;
const AREA_PAGES: usize = (1 << 30) / PAGE_SIZE as usize;
static AREA: SpinLock<Option<Bitmap>> = SpinLock::new(None);

/// Memory below this address stays unused. Other processors can only start
/// there.
const LOW_MEMORY: u64 = 1024 * 1024;

#[global_allocator]
static HEAP: KernelHeap = KernelHeap(SpinLock::new(Heap::new(KernelPages)));

struct KernelHeap(SpinLock<Heap<KernelPages>>);

// SAFETY: `Heap` returns unique blocks of the right size and alignment, and
// the lock allows only one user at a time.
unsafe impl GlobalAlloc for KernelHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.0.lock().allocate(layout).map_or(null_mut(), NonNull::as_ptr)
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if let Some(block) = NonNull::new(block) {
            // SAFETY: the caller got `block` from `alloc` with this layout.
            unsafe { self.0.lock().free(block, layout) };
        }
    }
}

struct KernelPages;

// SAFETY: pages come from `FRAMES`, which hands out each page once, and
// addresses from `AREA` or from the direct map, which covers all memory.
unsafe impl PageSource for KernelPages {
    fn allocate(&mut self, pages: usize) -> Option<NonNull<u8>> {
        let address = match pages {
            1 => DIRECT_MAP_BASE + allocate_frame()?,
            _ => map_block(pages)?,
        };
        NonNull::new(address as *mut u8)
    }

    unsafe fn free(&mut self, block: NonNull<u8>, pages: usize) {
        let address = block.as_ptr() as u64;
        if pages == 1 {
            free_frame(address - DIRECT_MAP_BASE);
        } else {
            // SAFETY: the caller gives up the block, which came from
            // `map_block` because it has several pages.
            unsafe { unmap_block(address, pages, pages) };
        }
    }
}

fn allocate_frame() -> Option<u64> {
    let frame = FRAMES.lock().as_mut()?.allocate(1)?;
    Some(frame as u64 * PAGE_SIZE)
}

/// Returns a page filled with zeros.
pub fn allocate_table() -> Option<u64> {
    let frame = allocate_frame()?;
    // SAFETY: the page was just allocated and is part of the direct map.
    unsafe { ((DIRECT_MAP_BASE + frame) as *mut u8).write_bytes(0, PAGE_SIZE as usize) };
    Some(frame)
}

pub fn free_frame(address: u64) {
    let result = FRAMES.lock().as_mut().map(|f| f.free((address / PAGE_SIZE) as usize, 1));
    assert!(result == Some(Ok(())), "physical page {address:#x} was freed twice");
}

/// Reserves addresses for `pages` pages and an empty one behind them, so that
/// running past the end causes a fault.
fn reserve_area(pages: usize) -> Option<u64> {
    let first = AREA.lock().as_mut()?.allocate(pages + 1)?;
    Some(AREA_BASE + first as u64 * PAGE_SIZE)
}

fn release_area(address: u64, pages: usize) {
    let first = ((address - AREA_BASE) / PAGE_SIZE) as usize;
    let result = AREA.lock().as_mut().map(|area| area.free(first, pages + 1));
    assert!(result == Some(Ok(())), "kernel address {address:#x} was freed twice");
}

/// Changes to the kernel's own mappings, one at a time.
static KERNEL_TABLES: SpinLock<()> = SpinLock::new(());

/// # Safety
///
/// As for `paging::map` with the kernel's tables.
unsafe fn map_kernel(virt: u64, phys: u64, kind: Kind) -> Option<()> {
    let _guard = KERNEL_TABLES.lock();
    // SAFETY: guaranteed by the caller, and the lock keeps others away.
    unsafe { paging::map(paging::kernel_root(), virt, phys, kind, allocate_table) }
}

fn map_block(pages: usize) -> Option<u64> {
    let start = reserve_area(pages)?;
    for index in 0..pages {
        let address = start + index as u64 * PAGE_SIZE;
        let mapped = allocate_frame().and_then(|frame| {
            // SAFETY: the address was just reserved and the page just
            // allocated.
            let mapped = unsafe { map_kernel(address, frame, Kind::Memory) };
            if mapped.is_none() {
                free_frame(frame);
            }
            mapped
        });
        if mapped.is_none() {
            // SAFETY: nobody has seen the block yet.
            unsafe { unmap_block(start, index, pages) };
            return None;
        }
    }
    Some(start)
}

/// # Safety
///
/// `start` must come from `reserve_area(reserved)`, its first `mapped` pages
/// must be mapped, and nothing may use the block afterwards.
unsafe fn unmap_block(start: u64, mapped: usize, reserved: usize) {
    let pages = || (0..mapped).map(|index| start + index as u64 * PAGE_SIZE);
    let root = paging::kernel_root();
    {
        let _guard = KERNEL_TABLES.lock();
        // SAFETY: guaranteed by the caller, and the lock keeps others away.
        pages().for_each(|page| unsafe { paging::unmap(root, page) });
    }
    if mapped > 0 {
        tlb::flush_everywhere();
    }
    for page in pages() {
        let guard = KERNEL_TABLES.lock();
        // SAFETY: as above, and no processor remembers the page any more.
        let frame = unsafe { paging::take_unmapped(root, page) };
        drop(guard);
        free_frame(frame.expect("a kernel block was not mapped"));
    }
    release_area(start, reserved);
}

/// Memory that several programs can use at once.
pub struct SharedMemory {
    /// Physical addresses of its pages.
    pages: Vec<u64>,
}

impl SharedMemory {
    /// Returns zeroed memory, or `None` if there is not enough.
    pub fn new(bytes: u64) -> Option<Self> {
        let count = usize::try_from(bytes.div_ceil(PAGE_SIZE)).ok()?;
        // Drop gives back what was allocated if something fails.
        let mut memory = Self { pages: Vec::new() };
        memory.pages.try_reserve_exact(count).ok()?;
        for _ in 0..count {
            memory.pages.push(allocate_table()?);
        }
        Some(memory)
    }

    pub fn size(&self) -> u64 {
        self.pages.len() as u64 * PAGE_SIZE
    }

    pub fn pages(&self) -> &[u64] {
        &self.pages
    }
}

impl Drop for SharedMemory {
    fn drop(&mut self) {
        // Whoever maps the memory holds a reference, so nobody uses it now.
        self.pages.iter().for_each(|&page| free_frame(page));
    }
}

/// Reserves zeroed memory in one piece, as devices need it, and returns its
/// physical address. It stays reserved for good.
pub fn allocate_block(size: usize) -> Option<u64> {
    let pages = size.div_ceil(PAGE_SIZE as usize);
    let address = FRAMES.lock().as_mut()?.allocate(pages)? as u64 * PAGE_SIZE;
    // SAFETY: the pages were just allocated and are part of the direct map.
    unsafe {
        ((DIRECT_MAP_BASE + address) as *mut u8).write_bytes(0, pages * PAGE_SIZE as usize);
    }
    Some(address)
}

/// Maps device registers for good and returns their virtual address.
///
/// Nothing takes it back, so callers remember it.
pub fn map_device(phys: u64, size: u64) -> Option<u64> {
    let offset = phys % PAGE_SIZE;
    let pages = (offset + size).div_ceil(PAGE_SIZE);
    let start = reserve_area(pages as usize)?;
    for at in (0..pages).map(|index| index * PAGE_SIZE) {
        // SAFETY: the address was just reserved. Mapping alone does not touch
        // the device. The caller knows what lies at `phys`.
        unsafe { map_kernel(start + at, phys - offset + at, Kind::Device)? };
    }
    Some(start + offset)
}

/// Pages of a kernel stack. The page below each stack is never mapped, because
/// every block in the area ends with an empty page.
pub const STACK_PAGES: usize = 4;

pub struct KernelStack {
    start: u64,
    pages: usize,
}

impl KernelStack {
    pub fn new(pages: usize) -> Option<Self> {
        Some(Self { start: map_block(pages)?, pages })
    }

    pub fn top(&self) -> u64 {
        self.start + self.pages as u64 * PAGE_SIZE
    }
}

impl Drop for KernelStack {
    fn drop(&mut self) {
        // SAFETY: the block came from `map_block`. The scheduler only drops the
        // stack of a thread after it has left it for good.
        unsafe { unmap_block(self.start, self.pages, self.pages) };
    }
}

/// Makes tables for starting processors: the kernel's own mappings and the page
/// with the start code at its physical address. They stay for good.
pub fn start_tables(code: u64) -> Option<u64> {
    let root = allocate_table()?;
    // A starting processor can only load tables from below 4 GB.
    if root >= 1 << 32 {
        free_frame(root);
        return None;
    }
    // SAFETY: the table is new and nobody else uses it. The code page is only
    // read and executed through this mapping.
    unsafe {
        paging::copy_kernel_half(root);
        paging::map(root, code, code, Kind::Code, allocate_table)?;
    }
    Some(root)
}

pub struct Usage {
    pub free: u64,
    /// Pages the heap holds right now.
    pub heap: u64,
}

pub fn usage() -> Usage {
    let free = FRAMES.lock().as_ref().map_or(0, Bitmap::free_pages);
    Usage { free: free as u64 * PAGE_SIZE, heap: HEAP.0.lock().pages() as u64 * PAGE_SIZE }
}

/// Takes over all free memory. Returns `None` if there is not enough.
///
/// # Safety
///
/// May be called once, with the memory map from the bootloader, after the
/// kernel has stopped using the firmware's tables and the identity map.
pub unsafe fn init(regions: &[MemoryRegion]) -> Option<()> {
    let free = |region: &&MemoryRegion| {
        matches!(region.kind, MemoryKind::USABLE | MemoryKind::LOADER) && region.end() > LOW_MEMORY
    };
    let top = regions.iter().filter(free).map(MemoryRegion::end).max()?;
    let pages = (top / PAGE_SIZE) as usize;
    let words = Bitmap::words_for(pages);
    let map_pages = (words as u64 * 8).div_ceil(PAGE_SIZE);
    let home = regions
        .iter()
        .filter(free)
        .find(|region| region.start >= LOW_MEMORY && region.pages >= map_pages)?
        .start;
    // SAFETY: the range is free memory inside the direct map. It is left out
    // below, so nothing else ever gets it.
    let storage = unsafe {
        let start = (DIRECT_MAP_BASE + home) as *mut u64;
        start.write_bytes(0, words);
        core::slice::from_raw_parts_mut(start, words)
    };
    let mut frames = Bitmap::new(storage, pages)?;
    for region in regions.iter().filter(free) {
        let mut start = region.start.max(LOW_MEMORY) / PAGE_SIZE;
        if region.start == home {
            start += map_pages;
        }
        let count = region.end() / PAGE_SIZE - start;
        frames.free(start as usize, count as usize).ok()?;
    }

    let area_pages = Bitmap::words_for(AREA_PAGES).div_ceil(PAGE_SIZE as usize / 8);
    let area_home = frames.allocate(area_pages)? as u64 * PAGE_SIZE;
    // SAFETY: these pages were just allocated and lie in the direct map.
    let storage = unsafe {
        let start = (DIRECT_MAP_BASE + area_home) as *mut u64;
        start.write_bytes(0, Bitmap::words_for(AREA_PAGES));
        core::slice::from_raw_parts_mut(start, Bitmap::words_for(AREA_PAGES))
    };
    let mut area = Bitmap::new(storage, AREA_PAGES)?;
    area.free(0, AREA_PAGES).ok()?;

    *FRAMES.lock() = Some(frames);
    *AREA.lock() = Some(area);
    Some(())
}

/// Uses the heap in every way it supports and checks that all of it returns.
pub fn self_test() -> bool {
    use alloc::boxed::Box;

    let before = usage();
    let contents_ok = {
        let mut small: Vec<Box<u64>> = (0..500).map(Box::new).collect();
        // Needs several pages and moves as it grows.
        let large: Vec<u32> = (0..20_000).collect();
        small.retain(|n| **n % 3 != 0);
        small.iter().map(|n| **n).sum::<u64>() == 83_167
            && large.iter().enumerate().all(|(i, &n)| i as u32 == n)
    };
    let after = usage();
    // Empty slabs and new page tables may stay, but no more than a few pages.
    contents_ok && before.free - after.free <= 16 * PAGE_SIZE && after.heap <= 8 * PAGE_SIZE
}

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

impl DirectMap {
    pub fn regions(&self) -> &'static [MemoryRegion] {
        self.regions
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
