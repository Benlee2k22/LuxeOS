//! Allocators for the Luxe Kernel.
//!
//! Nothing here depends on hardware, so all of it runs in ordinary tests.
#![cfg_attr(not(test), no_std)]

mod bitmap;
mod heap;

pub use bitmap::{Bitmap, NotAllocated};
pub use heap::{Heap, PageSource};

pub const PAGE_SIZE: usize = 4096;
