use core::alloc::Layout;
use core::mem::size_of;
use core::ptr::{NonNull, null_mut};

use crate::PAGE_SIZE;

/// Where a [`Heap`] gets its memory from.
///
/// # Safety
///
/// `allocate` must return a block that is aligned to [`PAGE_SIZE`], readable
/// and writable, and used by nothing else until it is freed.
pub unsafe trait PageSource {
    fn allocate(&mut self, pages: usize) -> Option<NonNull<u8>>;

    /// # Safety
    ///
    /// The block must come from `allocate` with the same number of pages and
    /// must not be used afterwards.
    unsafe fn free(&mut self, block: NonNull<u8>, pages: usize);
}

/// Sizes from 16 to 1024 bytes, each twice the one before.
const CLASSES: usize = 7;
const SMALLEST: usize = 16;
const LARGEST: usize = SMALLEST << (CLASSES - 1);

/// The kernel heap.
///
/// Small requests are rounded up to a power of two and share a page, called a
/// slab, with others of the same size. Larger requests get their own pages. A
/// slab goes back to the source when its last object is freed, except for one
/// per size, which avoids constant work when one object comes and goes.
pub struct Heap<S> {
    source: S,
    /// For each size, a list of the slabs that have room.
    with_room: [*mut Slab; CLASSES],
    pages: usize,
}

// SAFETY: the pointers lead to memory that only this heap manages, so it can
// move to another processor as a whole if its source can.
unsafe impl<S: Send> Send for Heap<S> {}

/// Stands at the start of each slab page. Objects follow.
#[repr(C)]
struct Slab {
    next: *mut Slab,
    previous: *mut Slab,
    free: *mut FreeObject,
    used: usize,
}

/// Lies in the memory of a free object.
struct FreeObject {
    next: *mut FreeObject,
}

/// The size class of a request, or `None` if it needs whole pages.
fn class_of(layout: Layout) -> Option<usize> {
    // Objects are aligned to their own size, so this covers alignment too.
    let size = layout.size().max(layout.align()).max(SMALLEST);
    (size <= LARGEST).then(|| (size.next_power_of_two() / SMALLEST).ilog2() as usize)
}

impl<S: PageSource> Heap<S> {
    pub const fn new(source: S) -> Self {
        Self { source, with_room: [null_mut(); CLASSES], pages: 0 }
    }

    /// Pages currently taken from the source.
    pub fn pages(&self) -> usize {
        self.pages
    }

    /// Returns `None` when memory runs out, or for alignments above one page.
    pub fn allocate(&mut self, layout: Layout) -> Option<NonNull<u8>> {
        let Some(class) = class_of(layout) else {
            if layout.align() > PAGE_SIZE {
                return None;
            }
            let pages = layout.size().div_ceil(PAGE_SIZE);
            let block = self.source.allocate(pages)?;
            self.pages += pages;
            return Some(block);
        };
        if self.with_room[class].is_null() {
            self.add_slab(class)?;
        }
        let slab = self.with_room[class];
        // SAFETY: slabs in `with_room` are live pages of this heap with a valid
        // header and at least one free object. `&mut self` gives sole access.
        unsafe {
            let object = (*slab).free;
            (*slab).free = (*object).next;
            (*slab).used += 1;
            if (*slab).free.is_null() {
                self.unlink(slab, class);
            }
            NonNull::new(object.cast())
        }
    }

    /// # Safety
    ///
    /// `block` must come from `allocate` on this heap with the same layout and
    /// must not be used afterwards.
    pub unsafe fn free(&mut self, block: NonNull<u8>, layout: Layout) {
        let Some(class) = class_of(layout) else {
            let pages = layout.size().div_ceil(PAGE_SIZE);
            self.pages -= pages;
            // SAFETY: requests of this size came straight from the source.
            unsafe { self.source.free(block, pages) };
            return;
        };
        let object: *mut FreeObject = block.as_ptr().cast();
        let slab: *mut Slab = block.as_ptr().map_addr(|a| a & !(PAGE_SIZE - 1)).cast();
        // SAFETY: small objects lie in a slab page, whose header is at its
        // start. The caller gives up the object, so its memory can hold a link.
        unsafe {
            let was_full = (*slab).free.is_null();
            object.write(FreeObject { next: (*slab).free });
            (*slab).free = object;
            (*slab).used -= 1;
            if was_full {
                self.link(slab, class);
            }
            let only_one = (*slab).next.is_null() && (*slab).previous.is_null();
            if (*slab).used == 0 && !only_one {
                self.unlink(slab, class);
                self.pages -= 1;
                self.source.free(NonNull::new_unchecked(slab.cast()), 1);
            }
        }
    }

    fn add_slab(&mut self, class: usize) -> Option<()> {
        let size = SMALLEST << class;
        let page = self.source.allocate(1)?;
        self.pages += 1;
        let slab: *mut Slab = page.as_ptr().cast();
        // Starting at a multiple of the size aligns every object to it.
        let first = size_of::<Slab>().next_multiple_of(size);
        let mut free = null_mut();
        for offset in (first..PAGE_SIZE).step_by(size).rev() {
            // SAFETY: the object lies inside the new page, behind the header,
            // and is aligned for a pointer because sizes start at 16.
            unsafe {
                let object: *mut FreeObject = page.as_ptr().add(offset).cast();
                object.write(FreeObject { next: free });
                free = object;
            }
        }
        // SAFETY: the page is new, page-aligned and large enough.
        unsafe {
            slab.write(Slab { next: null_mut(), previous: null_mut(), free, used: 0 });
            self.link(slab, class);
        }
        Some(())
    }

    /// # Safety
    ///
    /// `slab` must be a live slab of this class that is not in the list.
    unsafe fn link(&mut self, slab: *mut Slab, class: usize) {
        let first = self.with_room[class];
        // SAFETY: `slab` is live per the caller, `first` because it is listed.
        unsafe {
            (*slab).previous = null_mut();
            (*slab).next = first;
            if !first.is_null() {
                (*first).previous = slab;
            }
        }
        self.with_room[class] = slab;
    }

    /// # Safety
    ///
    /// `slab` must be in the list of this class.
    unsafe fn unlink(&mut self, slab: *mut Slab, class: usize) {
        // SAFETY: all slabs in the list are live, and so are their neighbours.
        unsafe {
            let (previous, next) = ((*slab).previous, (*slab).next);
            if previous.is_null() {
                self.with_room[class] = next;
            } else {
                (*previous).next = next;
            }
            if !next.is_null() {
                (*next).previous = previous;
            }
            (*slab).previous = null_mut();
            (*slab).next = null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{alloc, dealloc};
    use std::collections::HashMap;

    #[derive(Default)]
    struct Pages {
        live: HashMap<usize, usize>,
        limit: usize,
    }

    // SAFETY: the standard allocator gives unique, aligned blocks.
    unsafe impl PageSource for Pages {
        fn allocate(&mut self, pages: usize) -> Option<NonNull<u8>> {
            if self.live.values().sum::<usize>() + pages > self.limit {
                return None;
            }
            let layout = Layout::from_size_align(pages * PAGE_SIZE, PAGE_SIZE).unwrap();
            // SAFETY: the size is not zero.
            let block = NonNull::new(unsafe { alloc(layout) }).unwrap();
            self.live.insert(block.as_ptr() as usize, pages);
            Some(block)
        }

        unsafe fn free(&mut self, block: NonNull<u8>, pages: usize) {
            assert_eq!(self.live.remove(&(block.as_ptr() as usize)), Some(pages));
            let layout = Layout::from_size_align(pages * PAGE_SIZE, PAGE_SIZE).unwrap();
            // SAFETY: the block was in `live`, so it came from `allocate`.
            unsafe { dealloc(block.as_ptr(), layout) };
        }
    }

    fn heap(limit: usize) -> Heap<Pages> {
        Heap::new(Pages { limit, ..Default::default() })
    }

    #[test]
    fn random_use_never_mixes_up_objects() {
        let mut heap = heap(100_000);
        let mut live: Vec<(NonNull<u8>, Layout, u8)> = Vec::new();
        let mut random = 99u64;
        for step in 0..60_000 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let value = (random >> 33) as usize;
            // Grow for the first half and shrink for the second.
            let grow = if step < 30_000 { value % 10 < 6 } else { value % 10 < 4 };
            if grow {
                let size = [1, 8, 24, 100, 500, 1024, 1025, 4096, 9000][value / 10 % 9];
                let align = 1 << (value / 100 % 9);
                let layout = Layout::from_size_align(size, align).unwrap();
                let block = heap.allocate(layout).unwrap();
                assert_eq!(block.as_ptr() as usize % align, 0);
                // SAFETY: the block has `size` bytes.
                unsafe { block.write_bytes(step as u8, size) };
                live.push((block, layout, step as u8));
            } else if !live.is_empty() {
                let (block, layout, mark) = live.swap_remove(value / 10 % live.len());
                // SAFETY: the block is live, was filled above and is dropped.
                unsafe {
                    let bytes = std::slice::from_raw_parts(block.as_ptr(), layout.size());
                    assert!(bytes.iter().all(|&b| b == mark));
                    heap.free(block, layout);
                }
            }
        }
        for (block, layout, _) in live {
            // SAFETY: the block is live and dropped here.
            unsafe { heap.free(block, layout) };
        }
        assert!(heap.pages() <= CLASSES, "{} pages were not returned", heap.pages());
        assert_eq!(heap.source.live.len(), heap.pages());
    }

    #[test]
    fn running_out_is_not_fatal() {
        let mut heap = heap(1);
        let small = Layout::new::<u64>();
        let first = heap.allocate(small).unwrap();
        assert_eq!(heap.allocate(Layout::new::<[u8; 512]>()), None);
        assert_eq!(heap.allocate(Layout::from_size_align(8, 8192).unwrap()), None);
        // SAFETY: `first` is live and not used again.
        unsafe { heap.free(first, small) };
        assert!(heap.allocate(small).is_some());
    }
}
