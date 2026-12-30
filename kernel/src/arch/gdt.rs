//! Segments, and the stacks the processor switches to.

use alloc::boxed::Box;
use core::arch::asm;
use core::cell::UnsafeCell;
use core::mem::size_of;

pub const KERNEL_CODE: u16 = 0x08;
const KERNEL_DATA: u16 = 0x10;
/// The low two bits give the privilege level of programs. `syscall::init`
/// relies on the order of these two.
pub const USER_DATA: u16 = 0x20 | 3;
pub const USER_CODE: u16 = 0x28 | 3;
const TASK_STATE: u16 = 0x30;
const ENTRIES: usize = 8;

/// Position in the interrupt stack table for faults that must work even when
/// the current stack does not.
pub const FAULT_STACK: u8 = 1;
const STACK_SIZE: usize = 16 * 1024;

#[repr(C, align(16))]
struct Stack([u8; STACK_SIZE]);

/// Tells the processor which stacks to use for interrupts.
#[repr(C, packed(4))]
pub struct TaskState {
    reserved0: u32,
    /// The first one is for interrupts that arrive while a program runs.
    pub privilege_stacks: [u64; 3],
    reserved1: u64,
    interrupt_stacks: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    io_map: u16,
}

/// Each processor has its own.
struct Tables {
    segments: [u64; ENTRIES],
    task_state: TaskState,
    fault_stack: Stack,
}

impl Tables {
    const fn new() -> Self {
        Self {
            segments: [
                0,
                0x00af_9a00_0000_ffff, // Kernel code, 64-bit.
                0x00cf_9200_0000_ffff, // Kernel data.
                0,
                0x00cf_f200_0000_ffff, // Program data.
                0x00af_fa00_0000_ffff, // Program code, 64-bit.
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
                // At the end, so programs have no access to any I/O port.
                io_map: size_of::<TaskState>() as u16,
            },
            fault_stack: Stack([0; STACK_SIZE]),
        }
    }
}

struct Shared(UnsafeCell<Tables>);
// SAFETY: only the first processor uses it.
unsafe impl Sync for Shared {}
static FIRST: Shared = Shared(UnsafeCell::new(Tables::new()));

/// Tables that are ready to load.
pub struct Prepared {
    tables: *mut Tables,
    pub state: *mut TaskState,
}

#[repr(C, packed)]
pub struct TablePointer {
    pub limit: u16,
    pub base: u64,
}

/// The tables of the first processor, which starts before there is a heap.
///
/// # Safety
///
/// May be called once.
pub unsafe fn prepare_first() -> Prepared {
    // SAFETY: this is the only use of the static, per the caller.
    unsafe { fill(FIRST.0.get()) }
}

/// Tables for another processor. They stay in memory for good.
pub fn prepare() -> Prepared {
    // SAFETY: the tables are new and nobody else knows them.
    unsafe { fill(Box::leak(Box::new(Tables::new()))) }
}

/// # Safety
///
/// `tables` must be valid for good and not in use.
unsafe fn fill(tables: *mut Tables) -> Prepared {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let stack_top = (&raw const (*tables).fault_stack) as u64 + STACK_SIZE as u64;
        let mut stacks = [0; 7];
        stacks[usize::from(FAULT_STACK) - 1] = stack_top;
        (*tables).task_state.interrupt_stacks = stacks;

        let base = (&raw const (*tables).task_state) as u64;
        let limit = size_of::<TaskState>() as u64 - 1;
        let slot = usize::from(TASK_STATE / 8);
        (*tables).segments[slot] = limit
            | (base & 0x00ff_ffff) << 16
            | 0x89 << 40 // Present, available 64-bit task state.
            | (base >> 24 & 0xff) << 56;
        (*tables).segments[slot + 1] = base >> 32;
        Prepared { tables, state: &raw mut (*tables).task_state }
    }
}

/// Makes the current processor use these tables.
///
/// # Safety
///
/// Each processor needs its own tables. Interrupts must be off. This clears
/// the GS base, so it must come before `percpu::install`.
pub unsafe fn load(prepared: Prepared) {
    let tables = prepared.tables;
    let pointer = TablePointer {
        limit: size_of::<[u64; ENTRIES]>() as u16 - 1,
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
