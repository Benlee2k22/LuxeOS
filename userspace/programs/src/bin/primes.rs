//! Counts prime numbers on every processor at once.
#![no_std]
#![no_main]

extern crate alloc;

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use luxe_sdk::streams::{INPUT, OUTPUT};
use luxe_sdk::{print, processors, sleep, start_thread, time};

luxe_sdk::program!(main);

const LIMIT: u64 = 1_000_000_000;
/// Numbers per piece of work.
const PIECE: u64 = 120_000;

static NEXT: AtomicU64 = AtomicU64::new(0);
static FOUND: AtomicU64 = AtomicU64::new(0);
static WORKING: AtomicUsize = AtomicUsize::new(0);

fn main() {
    let start = time();
    let threads = processors().clamp(1, 16);
    WORKING.store(threads, Ordering::Relaxed);
    for number in 0..threads {
        if start_thread(work, number as u64).is_err() {
            WORKING.fetch_sub(1, Ordering::Relaxed);
        }
    }
    // The progress is for people who wait. Programs in the background have no
    // keyboard.
    let show = INPUT.is_console() && OUTPUT.is_console();
    while WORKING.load(Ordering::Acquire) > 0 {
        let done = NEXT.load(Ordering::Relaxed).min(LIMIT);
        if show {
            let text = alloc::format!("\r{}% with {threads} threads\x1b[K", done * 100 / LIMIT);
            let _ = OUTPUT.write(text.as_bytes());
        }
        sleep(100_000);
    }
    if show {
        let _ = OUTPUT.write(b"\r\x1b[K");
    }
    let tenths = (time() - start) / 100_000;
    let found = FOUND.load(Ordering::Relaxed);
    print!(
        "{},{:03},{:03} primes in {}.{} s",
        found / 1_000_000,
        found / 1000 % 1000,
        found % 1000,
        tenths / 10,
        tenths % 10
    );
}

fn work(_: u64) {
    loop {
        let from = NEXT.fetch_add(PIECE, Ordering::Relaxed);
        if from >= LIMIT {
            break;
        }
        FOUND.fetch_add(count(from, (from + PIECE).min(LIMIT)), Ordering::Relaxed);
    }
    WORKING.fetch_sub(1, Ordering::Release);
}

/// Counts the primes in a range by crossing out multiples.
fn count(from: u64, to: u64) -> u64 {
    let mut crossed_out = [0u64; PIECE as usize / 64];
    let mut divisor = 2;
    while divisor * divisor < to {
        let mut multiple = from.next_multiple_of(divisor).max(divisor * divisor);
        while multiple < to {
            let at = (multiple - from) as usize;
            crossed_out[at / 64] |= 1 << (at % 64);
            multiple += divisor;
        }
        divisor += if divisor == 2 { 1 } else { 2 };
    }
    let used: u32 = crossed_out.iter().map(|word| word.count_ones()).sum();
    // 0 and 1 are not prime and are never crossed out.
    (to - from) - u64::from(used) - if from == 0 { 2 } else { 0 }
}
