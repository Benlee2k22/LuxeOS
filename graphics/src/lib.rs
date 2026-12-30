//! Software drawing for Luxe OS.
//!
//! Draws into a plain slice of pixels, needs no allocator and contains no
//! unsafe code. It runs in the kernel and in ordinary tests on the host.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod color;
mod font;
pub mod logo;
mod polygon;
mod surface;

pub use color::{Color, palette};
pub use font::{Font, FontError, Glyph};
pub use polygon::{Point, SUBPIXELS};
pub use surface::{Rect, Surface};
