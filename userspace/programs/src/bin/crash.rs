//! Breaks the rules on purpose. The kernel must stop it without harm to
//! anything else. The value says which rule.
#![no_std]
#![no_main]

use core::arch::asm;
use core::hint::black_box;

use luxe_sdk::{abi, arguments, call, print};

luxe_sdk::program!(main);

static mut DATA: [u8; 16] = [0xc3; 16];

fn main() {
    let rule = match arguments().next().map(|word| word.parse()) {
        Some(Ok(rule)) => rule,
        _ => luxe_sdk::fail!("Which rule? For example: crash 0"),
    };
    print!("Breaking rule {rule}");
    // SAFETY: not safe at all. That is the point of this program.
    unsafe {
        match rule {
            0 => (black_box(0x8) as *mut u64).write_volatile(1),
            // The kernel's own code.
            1 => _ = (black_box(0xffff_ffff_8000_0000u64) as *const u64).read_volatile(),
            // All physical memory, through the kernel's map.
            2 => (black_box(0xffff_8000_0010_0000u64) as *mut u64).write_volatile(1),
            // Its own code, which is read-only.
            3 => (main as fn() as usize as *mut u8).write_volatile(0),
            // Data as code.
            4 => {
                let code: extern "C" fn() = core::mem::transmute(&raw const DATA);
                code();
            }
            // Instructions that only the kernel may use.
            5 => asm!("cli"),
            6 => asm!("out 0x64, al", in("al") 0xfeu8),
            7 => asm!("mov rax, cr3", out("rax") _),
            8 => print!("{}", endless(1)),
            9 => asm!("ud2"),
            10 => asm!("div {0:r}", in(reg) 0u64, inout("rax") 1u64 => _, inout("rdx") 0u64 => _),
            11 => asm!("jmp {}", in(reg) 0x8000_0000_0000_0000u64),
            12 => asm!("int 0x30"),
            // The screen, after giving it back.
            13 => {
                let mut screen = [0; abi::Screen::SIZE];
                let taken = call(abi::TAKE_SCREEN, [screen.as_mut_ptr() as u64, 0, 0, 0]);
                let _ = call(abi::CLOSE, [taken.unwrap_or(0), 0, 0, 0]);
                let address = abi::Screen::from_bytes(&screen).address;
                (address as *mut u32).write_volatile(0xffffff);
            }
            _ => print!("There is no such rule"),
        }
    }
    print!("Rule {rule} could be broken");
}

fn endless(depth: u64) -> u64 {
    let block = black_box([depth; 64]);
    if depth == 0 { 0 } else { endless(depth + 1) + block[5] }
}
