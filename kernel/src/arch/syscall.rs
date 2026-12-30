//! The way from a program into the kernel through the `syscall` instruction.

use core::arch::naked_asm;

use super::cpu::{read_msr, write_msr};
use super::gdt::{KERNEL_CODE, USER_DATA};

const EFER: u32 = 0xc000_0080;
const STAR: u32 = 0xc000_0081;
const LSTAR: u32 = 0xc000_0082;
const FLAG_MASK: u32 = 0xc000_0084;

/// Turns on `syscall` for the current processor.
pub fn init() {
    // On return the processor takes the data segment from 8 above this value
    // and the code segment from 16 above it.
    let user_base = u64::from(USER_DATA) - 8;
    // Turned off on entry: interrupts, single step, string direction, nested
    // task and alignment checks.
    let mask = 1 << 9 | 1 << 8 | 1 << 10 | 1 << 14 | 1 << 18;
    // SAFETY: the segments exist in `gdt`, and the entry point follows the
    // rules of the instruction.
    unsafe {
        write_msr(STAR, user_base << 48 | u64::from(KERNEL_CODE) << 32);
        write_msr(LSTAR, entry as *const () as u64);
        write_msr(FLAG_MASK, mask);
        write_msr(EFER, read_msr(EFER) | 1);
    }
}

/// The processor jumps here with interrupts off, still on the program's stack.
/// `rcx` holds the address to return to and `r11` the flags.
///
/// Returning with `sysretq` is safe because `rcx` is always in the lower half:
/// no program can have code at its very end, see `process::USER_END`.
#[unsafe(naked)]
unsafe extern "sysv64" fn entry() {
    naked_asm!(
        "swapgs",
        "mov gs:[8], rsp",
        "mov rsp, gs:[16]",
        "push qword ptr gs:[8]",
        "push r11",
        "push rcx",
        "sub rsp, 8",
        "sti",
        // Number and values, in the order of a normal call.
        "mov r8, r10",
        "mov rcx, rdx",
        "mov rdx, rsi",
        "mov rsi, rdi",
        "mov rdi, rax",
        "call {handle}",
        "cli",
        "add rsp, 8",
        "pop rcx",
        "pop r11",
        // Leave nothing from the kernel in the other registers.
        "xor edi, edi",
        "xor esi, esi",
        "xor edx, edx",
        "xor r8d, r8d",
        "xor r9d, r9d",
        "xor r10d, r10d",
        "pop rsp",
        "swapgs",
        "sysretq",
        handle = sym crate::syscalls::handle,
    )
}
