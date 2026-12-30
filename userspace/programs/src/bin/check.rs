//! Checks the kernel from the inside of a program. Ends with code 0 if all is
//! well, otherwise with the number of the failed check.
#![no_std]
#![no_main]

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use luxe_sdk::{Error, call, exit, map, print, process_id, sleep, start_thread, time, unmap};

luxe_sdk::program!(main);

/// At the same address in every copy of this program.
static MINE: AtomicU64 = AtomicU64::new(0);
static THREADS: AtomicU64 = AtomicU64::new(0);

fn check(number: i32, passed: bool) {
    if !passed {
        print!("Check {number} failed");
        exit(number);
    }
}

fn main(value: u64) {
    // Copies run at the same time. Each must only ever see its own value.
    MINE.store(value, Ordering::SeqCst);
    let me = process_id();
    let marker = value << 32 | me;
    for _ in 0..5 {
        // SAFETY: this program uses no floating point, so the register is free.
        unsafe { asm!("movq xmm7, {}", in(reg) marker) };
        sleep(1000);
        let kept: u64;
        // SAFETY: as above.
        unsafe { asm!("movq {}, xmm7", out(reg) kept) };
        check(1, MINE.load(Ordering::SeqCst) == value);
        check(2, kept == marker);
    }

    let before = time();
    sleep(3000);
    let slept = time() - before;
    check(3, (3000..200_000).contains(&slept));

    let Ok(memory) = map(100_000) else { return check(4, false) };
    check(5, memory.iter().all(|&b| b == 0));
    memory.fill(value as u8 | 1);
    check(6, memory.iter().all(|&b| b == value as u8 | 1));
    check(7, unmap(memory).is_ok());

    check(8, map(1 << 40).err() == Some(Error::OutOfMemory));
    check(9, map(0).err() == Some(Error::BadValue));

    // Addresses that are not ours must give errors, not crashes or secrets.
    for address in [0, 0xffff_ffff_8000_0000, 0xffff_8000_0000_0000, u64::MAX - 4, 0x7fff_ffff_f000]
    {
        // SAFETY: these calls only read, and the kernel must refuse them.
        let result = unsafe { call(luxe_sdk::abi::PRINT, [address, 16, 0, 0]) };
        check(10, result == Err(Error::BadAddress));
    }
    // SAFETY: the kernel must refuse unknown numbers without any effect.
    check(11, unsafe { call(9999, [0; 4]) } == Err(Error::UnknownCall));

    for _ in 0..4 {
        check(12, start_thread(|n| _ = THREADS.fetch_add(n, Ordering::SeqCst), 10).is_ok());
    }
    let limit = time() + 2_000_000;
    while THREADS.load(Ordering::SeqCst) != 40 {
        check(13, time() < limit);
        sleep(500);
    }
    print!("All checks passed");
}
