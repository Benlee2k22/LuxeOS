//! Memory for `Box`, `Vec`, `String` and the like.
//!
//! Small blocks come in sizes of powers of two and are used again after they
//! are freed. Large ones come from the kernel and go back to it.

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, Ordering};

const SMALLEST: usize = 16;
const CLASSES: usize = 12;
/// Larger blocks go to the kernel directly.
const LARGEST: usize = SMALLEST << (CLASSES - 1);
/// What small blocks are cut from.
const CHUNK: usize = 256 * 1024;

struct Heap {
    locked: AtomicBool,
    state: UnsafeCell<State>,
}

struct State {
    /// Free blocks of each size. Each one holds the address of the next.
    free: [*mut u8; CLASSES],
    /// The rest of the current chunk.
    next: usize,
    end: usize,
}

// SAFETY: `with` lets only one thread reach the state at a time.
unsafe impl Sync for Heap {}

#[global_allocator]
static HEAP: Heap = Heap {
    locked: AtomicBool::new(false),
    state: UnsafeCell::new(State { free: [null_mut(); CLASSES], next: 0, end: 0 }),
};

impl Heap {
    fn with<R>(&self, action: impl FnOnce(&mut State) -> R) -> R {
        while self.locked.swap(true, Ordering::Acquire) {
            crate::yield_now();
        }
        // SAFETY: the lock is held.
        let result = action(unsafe { &mut *self.state.get() });
        self.locked.store(false, Ordering::Release);
        result
    }
}

/// The class of a request, or `None` if it is large. Blocks are aligned to
/// their size, so a large alignment only needs a larger block.
fn class(layout: Layout) -> Option<usize> {
    let size = layout.size().max(layout.align()).max(SMALLEST).next_power_of_two();
    (size <= LARGEST).then(|| (size / SMALLEST).trailing_zeros() as usize)
}

impl State {
    fn allocate(&mut self, class: usize) -> *mut u8 {
        let block = self.free[class];
        if !block.is_null() {
            // SAFETY: free blocks are ours and hold the address of the next.
            self.free[class] = unsafe { block.cast::<*mut u8>().read() };
            return block;
        }
        let size = SMALLEST << class;
        let mut start = self.next.next_multiple_of(size);
        if self.next == 0 || start + size > self.end {
            // The rest of the old chunk stays unused.
            let Ok(chunk) = crate::map(CHUNK) else { return null_mut() };
            self.next = chunk.as_mut_ptr() as usize;
            self.end = self.next + CHUNK;
            start = self.next.next_multiple_of(size);
        }
        self.next = start + size;
        start as *mut u8
    }
}

// SAFETY: blocks do not overlap, are large enough and have the alignment of
// their size. The kernel's blocks start on a page of their own.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match class(layout) {
            Some(class) => self.with(|state| state.allocate(class)),
            None if layout.align() > 4096 => null_mut(),
            None => crate::map(layout.size()).map_or(null_mut(), |memory| memory.as_mut_ptr()),
        }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        match class(layout) {
            Some(class) => self.with(|state| {
                // SAFETY: the caller gives the block up, and it has room for an
                // address.
                unsafe { block.cast::<*mut u8>().write(state.free[class]) };
                state.free[class] = block;
            }),
            None => {
                // SAFETY: the caller gives the block up, which came from `map`.
                let _ = unsafe { crate::call(luxe_abi::UNMAP, [block as u64, 0, 0, 0]) };
            }
        }
    }
}
