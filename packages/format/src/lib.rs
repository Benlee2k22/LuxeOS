//! Everything about packages that does not need a running system.
//!
//! A package is one file: a signature, a description and the packed files. The
//! description names the size and SHA-256 of every file, so the signature
//! covers all of it. An index lists the packages of a repository and is signed
//! as well. Nothing here trusts what comes from outside.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod index;
mod info;
mod installed;
#[cfg(feature = "files")]
mod package;
mod plan;
mod rights;
#[cfg(feature = "files")]
mod signature;
mod version;

pub use index::{Entry, Index};
pub use info::{Content, Info, Kind, Need, is_name, is_path};
pub use installed::{Installed, Package, newest};
#[cfg(feature = "files")]
pub use package::{HEAD, Head, hash, pack, unpack};
pub use plan::{Change, Plan, Problem, Unneeded, install, remove, unneeded, upgrade};
pub use rights::Rights;
#[cfg(feature = "files")]
pub use signature::{Key, Signer, open_text, seal_text};
pub use version::Version;

/// The name of the package that is Luxe OS itself.
pub const SYSTEM: &str = "luxe-os";
/// Every installed package has its description under this name.
pub const INFO: &str = "info.txt";
/// The signature of that description, 64 bytes.
pub const SIGNATURE: &str = "info.sig";

/// Bytes as hexadecimal digits.
pub fn to_hex(bytes: &[u8]) -> alloc::string::String {
    bytes.iter().map(|byte| alloc::format!("{byte:02x}")).collect()
}

/// Reads exactly 32 bytes from hexadecimal digits.
pub fn from_hex(text: &str) -> Option<[u8; 32]> {
    let digits = text.as_bytes();
    if digits.len() != 64 || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut bytes = [0; 32];
    for (byte, pair) in bytes.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = u8::from_str_radix(core::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(bytes)
}
