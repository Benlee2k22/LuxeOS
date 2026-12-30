//! Checks the kernel from the inside of a program. Ends with code 0 if all is
//! well, otherwise with the number of the failed check.
#![no_std]
#![no_main]

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use luxe_sdk::files::{File, Folder, create_folder, remove, rename};
use luxe_sdk::{
    Arguments, Error, abi, call, exit, map, print, process_id, sleep, start_thread, time, unmap,
};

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

fn main() {
    let value = Arguments::get().next_number().unwrap_or(0);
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
        let result = unsafe { call(abi::PRINT, [address, 16, 0, 0]) };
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
    check_files(value);
    print!("All checks passed");
}

/// A path made of a folder, a word and a number.
struct Path([u8; 64], usize);

impl Path {
    fn new(parts: core::fmt::Arguments) -> Self {
        let mut path = Self([0; 64], 0);
        let _ = core::fmt::write(&mut path, parts);
        path
    }
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.0[..self.1]).unwrap_or("")
    }
}

impl core::fmt::Write for Path {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let place = self.0.get_mut(self.1..self.1 + text.len()).ok_or(core::fmt::Error)?;
        place.copy_from_slice(text.as_bytes());
        self.1 += text.len();
        Ok(())
    }
}

fn check_files(value: u64) {
    const FILES: u64 = 8;
    let me = process_id();
    let folder = Path::new(format_args!("/temporary/check {me}"));
    let file = |n: u64| Path::new(format_args!("/temporary/Check {me}/number {n}"));
    check(20, create_folder(folder.as_str()).is_ok());
    check(21, create_folder(folder.as_str()) == Err(Error::AlreadyExists));

    // Every copy of this program writes something else at the same time.
    let Ok(data) = map(20_000) else { return check(22, false) };
    for n in 0..FILES {
        data.iter_mut().enumerate().for_each(|(i, b)| *b = (i as u64 * 31 + n + value * 8) as u8);
        let Ok(new) = File::change(file(n).as_str()) else { return check(23, false) };
        check(24, new.write(100, data).is_ok());
        check(25, new.close().is_ok());
    }
    let Ok(back) = map(20_200) else { return check(26, false) };
    for n in 0..FILES {
        let Ok(old) = File::open(file(n).as_str()) else { return check(27, false) };
        check(28, old.info().is_ok_and(|info| info.size == 20_100 && !info.folder));
        check(29, old.read(0, back) == Ok(20_100));
        let expected = |i: usize| ((i - 100) as u64 * 31 + n + value * 8) as u8;
        let same = |(i, &b): (usize, &u8)| b == if i < 100 { 0 } else { expected(i) };
        check(30, back[..20_100].iter().enumerate().all(same));
        check(31, old.write(0, b"x") == Err(Error::ReadOnly));
    }

    let Ok(mut contents) = Folder::open(folder.as_str()) else { return check(32, false) };
    let mut count = 0;
    while let Ok(Some((name, info))) = contents.next_item() {
        check(33, name.starts_with("number ") && info.size == 20_100);
        count += 1;
    }
    check(34, count == FILES);
    check(35, remove(folder.as_str()) == Err(Error::NotEmpty));
    let moved = Path::new(format_args!("/temporary/moved {me}"));
    check(36, rename(file(0).as_str(), moved.as_str()).is_ok());
    check(37, File::open(file(0).as_str()).err() == Some(Error::NotFound));
    check(38, remove(moved.as_str()).is_ok());
    for n in 1..FILES {
        check(39, remove(file(n).as_str()).is_ok());
    }
    check(40, remove(folder.as_str()).is_ok());

    // What must not be possible.
    check(41, File::change("/system/kernel.elf").err() == Some(Error::ReadOnly));
    check(42, remove("/System/programs/check") == Err(Error::ReadOnly));
    check(43, remove("/temporary/../system/programs/check") == Err(Error::ReadOnly));
    let Ok(own) = File::open("/system/programs/check") else { return check(44, false) };
    drop(own);
    for place in [check_files as fn(u64) as usize as u64, 8] {
        let path = "/system/programs/check";
        // SAFETY: the kernel must refuse to write to read-only and foreign
        // memory, and the other calls touch none.
        let result = unsafe {
            let handle = call(abi::OPEN, [path.as_ptr() as u64, path.len() as u64, 0, 0]);
            call(abi::READ, [handle.unwrap_or(0), 0, place, 64])
        };
        check(45, result == Err(Error::BadAddress));
    }
    // SAFETY: there is no such handle, so nothing happens.
    check(46, unsafe { call(abi::CLOSE, [9999, 0, 0, 0]) } == Err(Error::BadHandle));

    // Leave a file open. The kernel has to close it.
    let left = Path::new(format_args!("/temporary/left {me}"));
    let Ok(left) = File::change(left.as_str()) else { return check(47, false) };
    check(48, left.write(0, b"still open").is_ok());
    core::mem::forget(left);
}
