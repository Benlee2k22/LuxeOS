//! Software drawing for Luxe OS.
//!
//! Draws into a plain slice of pixels and contains no unsafe code. It runs in the kernel and in ordinary tests on the host.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod bitmap;
mod color;
mod damage;
mod font;
mod glass;
mod image;
mod path;
mod shadow;
mod surface;
mod truetype;

pub use bitmap::Bitmap;
pub use color::{Color, palette};
pub use damage::Damage;
pub use font::{Font, FontError, Glyph};
pub use glass::{Backdrop, Glass};
pub use image::{Image, ImageError};
pub use path::{Mask, PIXEL, Path, Point};
pub use shadow::Shadow;
pub use surface::{Rect, Surface};
pub use truetype::{Picture, Typeface};
