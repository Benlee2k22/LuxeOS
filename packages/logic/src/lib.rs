//! What the programs of the Luxe Store do, without windows, so that it can be
//! tested on any computer.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod mines;
pub mod page;
pub mod word;

/// Numbers that look random, from a start that is random.
pub struct Chance(u64);

impl Chance {
    pub fn new(start: u64) -> Self {
        Self(start)
    }

    /// A number below `limit`, by the method SplitMix64.
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((value ^ value >> 31) % limit.max(1) as u64) as usize
    }
}
