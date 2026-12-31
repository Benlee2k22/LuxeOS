//! What the person sees while something happens, in the terminal or in the
//! Luxe Store.

use alloc::format;
use alloc::string::String;
use core::cell::Cell;

use luxe_programs::size;
use luxe_sdk::streams::ERRORS;
use luxe_sdk::{print, time};

pub struct Progress {
    /// The Luxe Store reads lines with a tab after each part.
    is_for_store: bool,
    done: Cell<u64>,
    total: Cell<u64>,
    shown: Cell<u64>,
}

impl Progress {
    pub fn new(is_for_store: bool) -> Self {
        let (done, total, shown) = Default::default();
        Self { is_for_store, done, total, shown }
    }

    /// Starts something with this many bytes.
    pub fn start(&self, total: u64) {
        self.total.set(total);
        self.done.set(0);
        self.shown.set(0);
    }

    pub fn add(&self, bytes: u64) {
        self.done.set(self.done.get() + bytes);
        let (now, done, total) = (time(), self.done.get(), self.total.get().max(1));
        if now < self.shown.get() + 100_000 {
            return;
        }
        self.shown.set(now);
        if self.is_for_store {
            print!("progress\t{}", (done * 1000 / total).min(1000));
        } else if ERRORS.is_console() {
            let percent = (done * 100 / total).min(100);
            let text = format!("\r\x1b[K{} of {}, {percent}%", size(done), size(total));
            let _ = ERRORS.write(text.as_bytes());
        }
    }

    /// Says what happens next.
    pub fn step(&self, text: &str) {
        if self.is_for_store {
            print!("step\t{text}");
        } else {
            self.clear();
            print!("{text}");
        }
    }

    pub fn clear(&self) {
        if !self.is_for_store && ERRORS.is_console() {
            let _ = ERRORS.write(b"\r\x1b[K");
        }
    }

    /// The last words.
    pub fn end(&self, result: Result<String, String>) -> ! {
        self.clear();
        match (result, self.is_for_store) {
            (Ok(text), true) => print!("done\t{text}"),
            (Err(text), true) => print!("problem\t{text}"),
            (Ok(text), false) if text.is_empty() => {}
            (Ok(text), false) => print!("{text}"),
            (Err(text), false) => luxe_sdk::fail!("{text}"),
        }
        luxe_sdk::exit(0)
    }
}
