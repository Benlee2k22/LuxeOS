//! The kernel's own segments and the stacks for serious faults.

use core::arch::asm;
use core::cell::UnsafeCell;
use core::mem::size_of;

pub const KERNEL_CODE: u16 = 0x08;
const KERNEL_DATA: u16 = 0x10;
const TASK_STATE: u16 = 0x18;

/// Position in the interrupt stack table for faults that must work even when
/// the current stack does not.
pub const FAULT_STACK: u8 = 1;
const STACK_SIZE: usize = 16 * 1024;

#[repr(C, align(16))]
struct Stack([u8; STACK_SIZE]);

/// Tells the processor which stacks to use for interrupts.
#[repr(C, packed(4))]
struct TaskState {
    reserved0: u32,
    privilege_stacks: [u64; 3],
    reserved1: u64,
    interrupt_stacks: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    io_map: u16,
}

struct Tables {
    segments: [u64; 5],
    task_state: TaskState,
    fault_stack: Stack,
}

struct Shared(UnsafeCell<Tables>);
// SAFETY: written once by `init` before interrupts and other processors run.
// Afterwards only the processor itself uses it.
unsafe impl Sync for Shared {}

static TABLES: Shared = Shared(UnsafeCell::new(Tables {
    segments: [
        0,
        0x00af_9a00_0000_ffff, // Kernel code, 64-bit.
        0x00cf_9200_0000_ffff, // Kernel data.
        0,
        0,
    ],
    task_state: TaskState {
        reserved0: 0,
        privilege_stacks: [0; 3],
        reserved1: 0,
        interrupt_stacks: [0; 7],
        reserved2: 0,
        reserved3: 0,
        io_map: size_of::<TaskState>() as u16,
    },
    fault_stack: Stack([0; STACK_SIZE]),
}));

#[repr(C, packed)]
pub struct TablePointer {
    pub limit: u16,
    pub base: u64,
}

/// Replaces the firmware's segments, which lie in memory the kernel will reuse.
///
/// # Safety
///
/// May be called once, on the first processor, with interrupts disabled.
pub unsafe fn init() {
    let tables = TABLES.0.get();
    // SAFETY: this is the only access, per the caller.
    unsafe {
        let stack_top = (&raw const (*tables).fault_stack) as u64 + STACK_SIZE as u64;
        let mut stacks = [0; 7];
        stacks[usize::from(FAULT_STACK) - 1] = stack_top;
        (*tables).task_state.interrupt_stacks = stacks;

        let base = (&raw const (*tables).task_state) as u64;
        let limit = size_of::<TaskState>() as u64 - 1;
        (*tables).segments[3] = limit
            | (base & 0x00ff_ffff) << 16
            | 0x89 << 40 // Present, available 64-bit task state.
            | (base >> 24 & 0xff) << 56;
        (*tables).segments[4] = base >> 32;
    }
    let pointer = TablePointer {
        limit: size_of::<[u64; 5]>() as u16 - 1,
        // SAFETY: only the address is taken.
        base: unsafe { &raw const (*tables).segments } as u64,
    };
    // SAFETY: the table is complete and never moves. The far return reloads the
    // code segment with an equivalent one, so execution continues normally.
    unsafe {
        asm!(
            "lgdt [{pointer}]",
            "push {code}",
            "lea {scratch}, [rip + 2f]",
            "push {scratch}",
            "retfq",
            "2:",
            "mov ds, {data:x}",
            "mov es, {data:x}",
            "mov ss, {data:x}",
            "mov fs, {zero:x}",
            "mov gs, {zero:x}",
            "ltr {task:x}",
            pointer = in(reg) &pointer,
            code = const KERNEL_CODE,
            scratch = out(reg) _,
            data = in(reg) KERNEL_DATA,
            zero = in(reg) 0,
            task = in(reg) TASK_STATE,
        );
    }
}
