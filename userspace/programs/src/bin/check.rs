//! Checks the kernel from the inside of a program. Ends with code 0 if all is
//! well, otherwise with the number of the failed check.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::arch::asm;
use core::hint::black_box;
use core::sync::atomic::{AtomicU64, Ordering};

use luxe_sdk::files::{File, create_folder, list, remove, rename};
use luxe_sdk::messages::{Channel, Listener, SharedPixels, wait_any};
use luxe_sdk::programs::{Ending, Program};
use luxe_sdk::streams::{ERRORS, OUTPUT, pipe};
use luxe_sdk::{
    Error, abi, arguments, call, exit, map, print, process_id, sleep, start_thread, time, unmap,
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
    let value = arguments().next().and_then(|word| word.parse().ok()).unwrap_or(0);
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

    // Once is enough, because a virtual machine can stand still meanwhile.
    let sleeps_well = || {
        let before = time();
        sleep(3000);
        (3000..200_000).contains(&(time() - before))
    };
    check(3, (0..10).any(|_| sleeps_well()));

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
        let result = unsafe { call(abi::WRITE, [abi::OUTPUT, 0, address, 16]) };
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
    check_heap();
    check_programs(value);
    check_channels(value);
    print!("All checks passed");
}

fn check_files(value: u64) {
    const FILES: u64 = 8;
    let me = process_id();
    let folder = format!("/temporary/check {me}");
    let file = |n: u64| format!("/temporary/Check {me}/number {n}");
    check(20, create_folder(&folder).is_ok());
    check(21, create_folder(&folder) == Err(Error::AlreadyExists));

    // Every copy of this program writes something else at the same time.
    let Ok(data) = map(20_000) else { return check(22, false) };
    for n in 0..FILES {
        data.iter_mut().enumerate().for_each(|(i, b)| *b = (i as u64 * 31 + n + value * 8) as u8);
        let Ok(new) = File::change(&file(n)) else { return check(23, false) };
        check(24, new.write(100, data).is_ok());
        check(25, new.close().is_ok());
    }
    let Ok(back) = map(20_200) else { return check(26, false) };
    for n in 0..FILES {
        let Ok(old) = File::open(&file(n)) else { return check(27, false) };
        check(28, old.info().is_ok_and(|info| info.size == 20_100 && !info.is_folder()));
        check(29, old.read(0, back) == Ok(20_100));
        let expected = |i: usize| ((i - 100) as u64 * 31 + n + value * 8) as u8;
        let same = |(i, &b): (usize, &u8)| b == if i < 100 { 0 } else { expected(i) };
        check(30, back[..20_100].iter().enumerate().all(same));
        check(31, old.write(0, b"x") == Err(Error::ReadOnly));
    }

    let Ok(contents) = list(&folder) else { return check(32, false) };
    check(33, contents.iter().all(|(n, i)| n.starts_with("number ") && i.size == 20_100));
    let count = contents.len() as u64;
    check(34, count == FILES);
    check(35, remove(&folder) == Err(Error::NotEmpty));
    let moved = format!("/temporary/moved {me}");
    check(36, rename(&file(0), &moved).is_ok());
    check(37, File::open(&file(0)).err() == Some(Error::NotFound));
    check(38, remove(&moved).is_ok());
    for n in 1..FILES {
        check(39, remove(&file(n)).is_ok());
    }
    check(40, remove(&folder).is_ok());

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
    let left = format!("/temporary/left {me}");
    let Ok(left) = File::change(&left) else { return check(47, false) };
    check(48, left.write(0, b"still open").is_ok());
    core::mem::forget(left);
}

fn check_heap() {
    let mut texts: Vec<String> = (0..2000).map(|n| format!("text {n}")).collect();
    texts.retain(|text| text.len() % 2 == 0);
    // Moves several times, at last to a block of its own from the kernel.
    let numbers: Vec<u64> = (0..200_000).collect();
    check(60, texts.iter().all(|text| text.starts_with("text ") && text.len() % 2 == 0));
    check(61, numbers.iter().enumerate().all(|(index, &number)| index as u64 == number));
    drop(numbers);
    // Without reuse, this would exceed the limit for one program.
    for size in 0..80 {
        let mut block: Vec<u8> = Vec::with_capacity(4 << 20);
        block.push(size);
        check(62, black_box(&block)[0] == size);
    }
}

/// Starts other programs and talks to them.
fn check_programs(value: u64) {
    let echo = |arguments: &str| -> Result<(Vec<u8>, Ending), Error> {
        let (reader, writer) = pipe()?;
        let streams = [reader.stream(), writer.stream(), ERRORS];
        let program = Program::start("/system/programs/echo", arguments, streams, false)?;
        // Otherwise the pipe would never end.
        drop(writer);
        let text = reader.stream().read_to_end()?;
        Ok((text, program.wait()?))
    };
    let expected = format!("copy {value} \"of\" check\n").into_bytes();
    let answer = echo(&format!("copy \"{value} \"\"of\"\"\"   check"));
    check(70, answer == Ok((expected, Ending::Finished(0))));

    let start = |name: &str, arguments: &str| {
        Program::start(name, arguments, [OUTPUT; 3], false).and_then(|program| program.wait())
    };
    let crashed = start("/system/programs/crash", "9");
    check(71, matches!(crashed, Ok(Ending::Crashed(reason)) if reason == "invalid instruction"));
    check(72, start("/system/programs/none", "") == Err(Error::NotFound));
    check(73, start("/system/programs", "") == Err(Error::WrongKind));
    check(74, start("/settings/starts.txt", "") == Err(Error::NotAProgram));
    check(75, start("/system/programs/show", "/none") == Ok(Ending::Finished(1)));

    let Ok((reader, writer)) = pipe() else { return check(76, false) };
    drop(reader);
    check(77, writer.stream().write(b"nobody") == Err(Error::Closed));
}

/// Plays both sides of a service.
fn check_channels(value: u64) {
    let name = format!("check {}", process_id());
    check(80, Channel::connect(&name).err() == Some(Error::NotFound));
    let Ok(listener) = Listener::new(&name) else { return check(81, false) };
    check(82, Listener::new(&name).err() == Some(Error::AlreadyExists));
    check(83, listener.accept().err() == Some(Error::NotReady));
    let Ok(client) = Channel::connect(&name) else { return check(84, false) };
    let Ok(server) = listener.accept() else { return check(85, false) };

    // Shared memory is the same on both sides, and starts empty.
    let Ok(sent) = SharedPixels::new(5000) else { return check(86, false) };
    let mut pixels = vec![1; 5000];
    sent.copy_out(0, &mut pixels);
    check(87, pixels.iter().all(|&pixel| pixel == 0));
    pixels.fill(value as u32 ^ 0xa5a5);
    sent.copy_in(0, &pixels);
    check(88, client.send(b"picture", Some(&sent)).is_ok());
    drop(sent);
    check(89, wait_any(&[&listener, &server], None).is_ok());
    let Ok((message, Some(handle))) = server.receive() else { return check(90, false) };
    check(91, message == b"picture");
    let Ok(received) = SharedPixels::open(handle) else { return check(92, false) };
    let mut copy = vec![0; 5000];
    received.copy_out(0, &mut copy);
    check(93, received.len() >= 5000 && copy == pixels);

    // Waiting ends in time when nothing comes.
    let until = time() + 5000;
    check(94, wait_any(&[&client], Some(until)).is_ok() && time() >= until);
    // A side that does not listen cannot use up the memory.
    let sent = (0..10_000).take_while(|_| server.send(&[7; 100], None).is_ok()).count();
    check(95, sent < 10_000 && server.send(b"more", None) == Err(Error::NotReady));
    check(96, client.send(&[0; abi::LONGEST_MESSAGE + 1], None).is_err());
    let secret = 0xffff_ffff_8000_0000_u64;
    // SAFETY: there is no such channel, and the kernel must refuse the address.
    unsafe {
        check(97, call(abi::SEND, [9999, secret, 16, abi::NO_HANDLE]) == Err(Error::BadHandle));
        check(98, call(abi::SERVE, [secret, 16, 0, 0]) == Err(Error::BadAddress));
    }

    // What was sent still arrives after the other side is gone.
    drop(server);
    check(100, (0..sent).all(|_| client.receive().is_ok_and(|(m, _)| m == [7; 100])));
    check(101, client.receive().err() == Some(Error::Closed));
    check(102, client.send(b"anyone?", None) == Err(Error::Closed));
    drop(listener);
    check(103, Channel::connect(&name).err() == Some(Error::NotFound));
}
