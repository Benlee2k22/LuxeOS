//! What USB devices say about themselves, and the languages that keyboards, mice
//! and sticks speak.
//!
//! Anybody can plug in anything, so nothing here trusts a length or a number.
//! The controller itself is the kernel's job.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod descriptors;
pub mod keyboard;
pub mod pointer;
pub mod storage;

pub use descriptors::{Endpoint, Interface, Transfer, interfaces};

/// The eight bytes that start every request on the first endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub kind: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

impl Request {
    const fn new(kind: u8, request: u8, value: u16, index: u16, length: u16) -> Self {
        Self { kind, request, value, index, length }
    }

    /// `kind`: 1 device, 2 configuration.
    pub const fn descriptor(kind: u8, length: u16) -> Self {
        Self::new(0x80, 6, (kind as u16) << 8, 0, length)
    }

    pub const fn choose_configuration(number: u8) -> Self {
        Self::new(0x00, 9, number as u16, 0, 0)
    }

    /// Lets an endpoint go on after an error.
    pub const fn clear_halt(endpoint: u8) -> Self {
        Self::new(0x02, 1, 0, endpoint as u16, 0)
    }

    // Keyboards and mice.

    pub const fn report_descriptor(interface: u8, length: u16) -> Self {
        Self::new(0x81, 6, 0x2200, interface as u16, length)
    }

    /// The simple reports that every keyboard knows.
    pub const fn simple_reports(interface: u8) -> Self {
        Self::new(0x21, 0x0b, 0, interface as u16, 0)
    }

    /// Reports only when something changes.
    pub const fn no_repeats(interface: u8) -> Self {
        Self::new(0x21, 0x0a, 0, interface as u16, 0)
    }

    // Sticks.

    pub const fn reset_storage(interface: u8) -> Self {
        Self::new(0x21, 0xff, 0, interface as u16, 0)
    }

    // Hubs. Ports count from 1.

    pub const fn hub_descriptor(is_fast: bool, length: u16) -> Self {
        Self::new(0xa0, 6, if is_fast { 0x2a00 } else { 0x2900 }, 0, length)
    }

    pub const fn hub_depth(depth: u16) -> Self {
        Self::new(0x20, 12, depth, 0, 0)
    }

    pub const fn port_status(port: u8) -> Self {
        Self::new(0xa3, 0, 0, port as u16, 4)
    }

    pub const fn set_port(port: u8, feature: u16) -> Self {
        Self::new(0x23, 3, feature, port as u16, 0)
    }

    pub const fn clear_port(port: u8, feature: u16) -> Self {
        Self::new(0x23, 1, feature, port as u16, 0)
    }

    pub const fn is_answer(self) -> bool {
        self.kind & 0x80 != 0
    }

    pub fn to_number(self) -> u64 {
        u64::from(self.kind)
            | u64::from(self.request) << 8
            | u64::from(self.value) << 16
            | u64::from(self.index) << 32
            | u64::from(self.length) << 48
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_have_the_layout_of_the_standard() {
        let number = Request::descriptor(1, 18).to_number();
        assert_eq!(number.to_le_bytes(), [0x80, 6, 0, 1, 0, 0, 18, 0]);
        let number = Request::set_port(3, 8).to_number();
        assert_eq!(number.to_le_bytes(), [0x23, 3, 8, 0, 3, 0, 0, 0]);
    }
}
