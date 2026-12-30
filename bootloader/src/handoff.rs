//! The last steps before the kernel: processor checks and the jump itself.

use core::arch::asm;
use core::arch::x86_64::{__cpuid, _rdtsc};

use alloc::string::ToString;
use luxe_boot_protocol::KERNEL_STACK_TOP;

use crate::Result;

pub fn time_stamp() -> u64 {
    // SAFETY: every x86_64 processor has a time stamp counter, and UEFI
    // applications run at the privilege level that may always read it.
    unsafe { _rdtsc() }
}

/// Confirms that the processor supports the paging features the kernel needs.
pub fn check_processor() -> Result<()> {
    let extended = __cpuid(0x8000_0000).eax;
    if extended < 0x8000_0001 || __cpuid(0x8000_0001).edx & (1 << 20) == 0 {
        return Err("This processor does not support no-execute memory.".to_string());
    }
    if __cpuid(1).edx & (1 << 16) == 0 {
        return Err("This processor does not support page attribute tables.".to_string());
    }
    let cr4: u64;
    // SAFETY: reading CR4 has no side effects, and UEFI runs in ring 0.
    unsafe { asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags)) };
    if cr4 & (1 << 12) != 0 {
        return Err("The firmware uses 5-level paging, which is not supported yet.".to_string());
    }
    Ok(())
}

/// Switches to the kernel's address space and stack and calls its entry point.
///
/// # Safety
///
/// - Boot services must have ended.
/// - `check_processor` must have succeeded.
/// - `page_table` must be the physical address of a top-level page table that
///   maps the running code at its current address, the kernel, and the stack
///   ending at `KERNEL_STACK_TOP`.
/// - `entry` must be the kernel entry point and `info` a valid `BootInfo`
///   address in the new address space.
pub unsafe fn enter_kernel(page_table: u64, entry: u64, info: u64) -> ! {
    // SAFETY: guaranteed by the caller. Interrupts are disabled first because
    // the firmware's handlers do not exist in the new address space.
    unsafe {
        asm!(
            "cli",
            "cld",
            // IA32_EFER: turn on the no-execute page attribute.
            "mov ecx, 0xc0000080",
            "rdmsr",
            "or eax, 1 << 11",
            "wrmsr",
            // IA32_PAT: make entry 4 write-combining and keep the others.
            "mov ecx, 0x277",
            "rdmsr",
            "and edx, 0xfffffff8",
            "or edx, 1",
            "wrmsr",
            // CR0.WP: read-only pages are read-only for the kernel as well.
            "mov rax, cr0",
            "or rax, 1 << 16",
            "mov cr0, rax",
            // Clear CR4.PGE so that no global firmware mapping survives.
            "mov rax, cr4",
            "and rax, ~(1 << 7)",
            "mov cr4, rax",
            "mov cr3, r8",
            "mov rsp, r9",
            "xor ebp, ebp",
            "call r10",
            "ud2",
            in("r8") page_table,
            in("r9") KERNEL_STACK_TOP,
            in("r10") entry,
            in("rdi") info,
            options(noreturn),
        )
    }
}
