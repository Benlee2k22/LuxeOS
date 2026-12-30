//! Switching between threads and entering programs.

use core::arch::{asm, naked_asm};

use super::gdt::{USER_CODE, USER_DATA};

/// The floating point and vector registers of a program.
#[repr(C, align(16))]
pub struct FloatState([u8; 512]);

impl FloatState {
    /// The state every program starts with: no values and no exceptions.
    pub const fn new() -> Self {
        let mut state = [0; 512];
        state[0] = 0x7f; // x87 control word 0x037f.
        state[1] = 0x03;
        state[24] = 0x80; // MXCSR 0x1f80.
        state[25] = 0x1f;
        Self(state)
    }

    pub fn save(&mut self) {
        // SAFETY: the area has the required size and alignment. The kernel
        // itself never uses these registers.
        unsafe { asm!("fxsave64 [{}]", in(reg) &raw mut self.0, options(nostack)) };
    }

    pub fn restore(&self) {
        // SAFETY: as above, and the contents come from `new` or `save`.
        unsafe { asm!("fxrstor64 [{}]", in(reg) &raw const self.0, options(nostack)) };
    }
}

/// Saves the current thread and continues another. Returns when something
/// switches back.
///
/// # Safety
///
/// Interrupts must be off. `save` must be valid for writing, and `next` must be
/// a stack pointer from an earlier switch or from `prepare_stack`.
#[unsafe(naked)]
pub unsafe extern "sysv64" fn switch(save: *mut u64, next: u64) {
    naked_asm!(
        "push rbx",
        "push rbp",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov [rdi], rsp",
        "mov rsp, rsi",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbp",
        "pop rbx",
        "ret",
    )
}

/// Prepares a new stack so that the first switch to it calls `start`.
///
/// # Safety
///
/// `top` must be the 16-byte aligned upper end of an unused stack.
pub unsafe fn prepare_stack(top: u64, start: extern "sysv64" fn() -> !) -> u64 {
    // Six saved registers, the address to return to, and an empty place where a
    // call would have left its return address.
    let stack = top - 8 * 8;
    let values = [0, 0, 0, 0, 0, 0, start as usize as u64, 0];
    // SAFETY: guaranteed by the caller.
    unsafe { (stack as *mut [u64; 8]).write(values) };
    stack
}

/// Continues in a program and never returns. The program comes back through
/// interrupts and system calls, which use the kernel stack from its top.
///
/// # Safety
///
/// The address space, kernel stack and float state of the program must be
/// active. `code` must be in the lower half.
pub unsafe fn enter_program(code: u64, stack: u64, value: u64) -> ! {
    const INTERRUPTS_ON: u64 = 1 << 9 | 1 << 1;
    // SAFETY: guaranteed by the caller. All other registers are cleared, so
    // that nothing from the kernel is left in them.
    unsafe {
        asm!(
            "cli",
            "push {data}",
            "push rsi",
            "push {flags}",
            "push {code}",
            "push rdx",
            "mov eax, {data}",
            "mov ds, eax",
            "mov es, eax",
            "swapgs",
            "xor eax, eax",
            "xor ebx, ebx",
            "xor ecx, ecx",
            "xor edx, edx",
            "xor esi, esi",
            "xor ebp, ebp",
            "xor r8d, r8d",
            "xor r9d, r9d",
            "xor r10d, r10d",
            "xor r11d, r11d",
            "xor r12d, r12d",
            "xor r13d, r13d",
            "xor r14d, r14d",
            "xor r15d, r15d",
            "iretq",
            data = const USER_DATA,
            code = const USER_CODE,
            flags = const INTERRUPTS_ON,
            in("rdx") code,
            in("rsi") stack,
            in("rdi") value,
            options(noreturn),
        )
    }
}
