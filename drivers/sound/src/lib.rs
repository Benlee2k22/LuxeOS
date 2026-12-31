//! Sound without any hardware: mixing, WAV files, and finding the way through a
//! chip for Intel High Definition Audio.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod chime;
pub mod hda;
mod mix;
pub mod wav;

pub use chime::chime;
pub use mix::{Frame, SILENCE, add, gain};

/// Everything plays at this rate, in frames per second.
pub const RATE: u32 = 48_000;
