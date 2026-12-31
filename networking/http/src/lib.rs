//! Web addresses, requests and answers of HTTP/1.1.
//!
//! Servers are not trusted: every length has a limit, and anything unclear is an
//! error instead of a guess.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod answer;
mod url;

use alloc::string::String;
use core::fmt;

pub use answer::{Answer, Body};
pub use url::Url;

/// Carries bytes in both directions.
pub trait Stream {
    /// Why it can fail.
    type Problem: fmt::Display;

    /// Waits for bytes and returns how many came. 0 means that the other side has
    /// finished properly.
    fn read(&mut self, into: &mut [u8]) -> Result<usize, Self::Problem>;

    /// Sends all of the bytes.
    fn write(&mut self, from: &[u8]) -> Result<(), Self::Problem>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Problem<P> {
    Connection(P),
    /// This is not HTTP, or it breaks the rules.
    BadAnswer(&'static str),
    /// The answer ended too early.
    Incomplete,
}

impl<P: fmt::Display> fmt::Display for Problem<P> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Connection(problem) => problem.fmt(f),
            Self::BadAnswer(what) => write!(f, "the server sent {what}"),
            Self::Incomplete => f.write_str("the server stopped in the middle"),
        }
    }
}

/// Writes the request for a page. The server learns nothing but the address and
/// that this is Luxe OS. `part` asks for some bytes only, from the first to the
/// one after the last.
pub fn request(url: &Url, part: Option<(u64, u64)>) -> String {
    let part = part.filter(|(from, to)| from < to);
    let range = part.map(|(from, to)| alloc::format!("Range: bytes={from}-{}\r\n", to - 1));
    alloc::format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: LuxeOS\r\nAccept: */*\r\n\
         Accept-Encoding: identity\r\n{}Connection: close\r\n\r\n",
        url.path,
        url.authority(),
        range.unwrap_or_default()
    )
}
