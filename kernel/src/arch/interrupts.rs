//! The interrupt table, processor exceptions and dispatch of interrupts.

use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::mem::size_of;
use core::sync::atomic::{AtomicU64, Ordering};

use super::gdt::{FAULT_STACK, KERNEL_CODE, TablePointer};
use super::{apic, ps2, tlb};
use crate::text::Line;
use crate::{drivers, kinfo, line, panic, process, sched, timer, watchdog};

/// The first 32 vectors belong to the processor. The rest are ours.
pub const TIMER: u8 = 0x30;
pub const KEYBOARD: u8 = 0x31;
/// From another processor: there may be a thread to run.
pub const RESCHEDULE: u8 = 0x32;
/// From another processor: forget old address translations.
pub const FLUSH: u8 = 0x33;
pub const MOUSE: u8 = 0x34;
/// Messages from storage devices.
pub const DEVICE_FIRST: u8 = 0x40;
pub const DEVICE_COUNT: u8 = 16;
/// Wires that several devices share.
pub const WIRE_FIRST: u8 = 0x50;
pub const WIRE_COUNT: u8 = 12;
pub const APIC_ERROR: u8 = 0xfe;
/// The low four bits must be set on old processors.
pub const SPURIOUS: u8 = 0xff;

const DEVICE_END: u8 = DEVICE_FIRST + DEVICE_COUNT;
const WIRE_END: u8 = WIRE_FIRST + WIRE_COUNT;

const BREAKPOINT: u64 = 3;
const NON_MASKABLE: u64 = 2;
const DOUBLE_FAULT: u64 = 8;
const GENERAL_PROTECTION: u64 = 13;
const PAGE_FAULT: u64 = 14;
const MACHINE_CHECK: u64 = 18;

/// What the entry code and the processor leave on the stack.
#[repr(C)]
struct Frame {
    r15: u64,
    r14: u64,
    r13: u64,
    r12: u64,
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rbp: u64,
    rdi: u64,
    rsi: u64,
    rdx: u64,
    rcx: u64,
    rbx: u64,
    rax: u64,
    vector: u64,
    error: u64,
    rip: u64,
    cs: u64,
    flags: u64,
    rsp: u64,
    ss: u64,
}

impl Frame {
    /// Whether a program was running, not the kernel.
    fn in_program(&self) -> bool {
        self.cs & 3 != 0
    }
}

// One small entry point per vector. Each one leaves the same frame: vectors
// without an error code push a zero in its place. The entries are 16 bytes
// apart. The processor aligns the stack, and 22 pushed values keep it aligned
// for the call. When a program was running, `swapgs` brings in the kernel's
// value of GS and takes it away again at the end.
global_asm!(
    ".balign 16",
    "interrupt_entries:",
    ".set vector, 0",
    ".rept 256",
    ".balign 16",
    ".if (vector == 8) || (vector >= 10 && vector <= 14) || (vector == 17) || (vector == 21) || (vector == 29) || (vector == 30)",
    ".else",
    "pushq $0",
    ".endif",
    "pushq $vector",
    "jmp interrupt_common",
    ".set vector, vector + 1",
    ".endr",
    "interrupt_common:",
    "testb $3, 24(%rsp)",
    "jz 1f",
    "swapgs",
    "1:",
    "pushq %rax",
    "pushq %rbx",
    "pushq %rcx",
    "pushq %rdx",
    "pushq %rsi",
    "pushq %rdi",
    "pushq %rbp",
    "pushq %r8",
    "pushq %r9",
    "pushq %r10",
    "pushq %r11",
    "pushq %r12",
    "pushq %r13",
    "pushq %r14",
    "pushq %r15",
    "cld",
    "movq %rsp, %rdi",
    "call {dispatch}",
    "popq %r15",
    "popq %r14",
    "popq %r13",
    "popq %r12",
    "popq %r11",
    "popq %r10",
    "popq %r9",
    "popq %r8",
    "popq %rbp",
    "popq %rdi",
    "popq %rsi",
    "popq %rdx",
    "popq %rcx",
    "popq %rbx",
    "popq %rax",
    "testb $3, 24(%rsp)",
    "jz 2f",
    "swapgs",
    "2:",
    "addq $16, %rsp",
    "iretq",
    dispatch = sym dispatch,
    options(att_syntax),
);

unsafe extern "C" {
    static interrupt_entries: [[u8; 16]; 256];
}

struct Table(UnsafeCell<[[u64; 2]; 256]>);
// SAFETY: written once by `init`. Afterwards only the processor reads it.
unsafe impl Sync for Table {}
static TABLE: Table = Table(UnsafeCell::new([[0; 2]; 256]));

static BREAKPOINTS: AtomicU64 = AtomicU64::new(0);

/// Builds the table, so that every processor exception is reported.
///
/// # Safety
///
/// May be called once, before `load`.
pub unsafe fn init() {
    let table = TABLE.0.get();
    let entries = &raw const interrupt_entries as u64;
    for vector in 0..256 {
        // The entries are 16 bytes apart.
        let entry = entries + vector * 16;
        let stack = match vector {
            NON_MASKABLE | DOUBLE_FAULT | MACHINE_CHECK => FAULT_STACK,
            _ => 0,
        };
        let low = entry & 0xffff
            | u64::from(KERNEL_CODE) << 16
            | u64::from(stack) << 32
            | 0x8e << 40 // Present, interrupts stay off in the handler.
            | (entry >> 16 & 0xffff) << 48;
        // SAFETY: this is the only access before the table is loaded.
        unsafe { (*table)[vector as usize] = [low, entry >> 32] };
    }
}

/// Makes the current processor use the table.
///
/// # Safety
///
/// `init` must have run, and this processor must have loaded its segments.
pub unsafe fn load() {
    let pointer =
        TablePointer { limit: size_of::<[[u64; 2]; 256]>() as u16 - 1, base: TABLE.0.get() as u64 };
    // SAFETY: the table is complete and never moves.
    unsafe { asm!("lidt [{}]", in(reg) &pointer, options(readonly, nostack, preserves_flags)) };
}

/// Raises a harmless exception to prove that the table works.
pub fn self_test() -> bool {
    let before = BREAKPOINTS.load(Ordering::Relaxed);
    // SAFETY: the breakpoint handler returns to the next instruction and
    // restores all registers.
    unsafe { asm!("int3") };
    BREAKPOINTS.load(Ordering::Relaxed) == before + 1
}

/// Turns interrupts off and returns whether they were on.
pub fn disable() -> bool {
    let flags: u64;
    // SAFETY: turning interrupts off is always allowed in ring 0.
    unsafe { asm!("pushfq", "pop {}", "cli", out(reg) flags) };
    flags & (1 << 9) != 0
}

pub fn are_enabled() -> bool {
    let flags: u64;
    // SAFETY: reading the flags has no side effects.
    unsafe { asm!("pushfq", "pop {}", out(reg) flags) };
    flags & (1 << 9) != 0
}

pub fn enable() {
    // SAFETY: `init` installed a handler for every vector.
    unsafe { asm!("sti") };
}

/// Sleeps until the next interrupt and handles it. Call with interrupts off,
/// so that nothing can slip in between the last check and the sleep. They are
/// off again afterwards.
pub fn sleep() {
    // SAFETY: `sti` takes effect after the next instruction, so an interrupt
    // always ends the `hlt`. Handlers exist for every vector.
    unsafe { asm!("sti", "hlt", "cli") };
}

extern "sysv64" fn dispatch(frame: &Frame) {
    match frame.vector {
        BREAKPOINT if !frame.in_program() => {
            BREAKPOINTS.fetch_add(1, Ordering::Relaxed);
        }
        NON_MASKABLE if panic::is_stopping() => {
            watchdog::count();
            // Another processor stopped the system and tells the rest to stop. The
            // one that reports the error goes on after the watchdog's signals.
            if !panic::is_reporter() {
                panic::stop_quietly()
            }
        }
        NON_MASKABLE if watchdog::count() => {}
        0..32 => on_exception(frame),
        vector => {
            let mut reschedule = false;
            match vector as u8 {
                TIMER => {
                    timer::on_interrupt();
                    reschedule = true;
                }
                KEYBOARD | MOUSE => ps2::on_interrupt(),
                RESCHEDULE => reschedule = true,
                FLUSH => tlb::poll(),
                vector @ DEVICE_FIRST..DEVICE_END => {
                    drivers::on_interrupt(usize::from(vector - DEVICE_FIRST));
                    reschedule = true;
                }
                vector @ WIRE_FIRST..WIRE_END => {
                    drivers::lines::on_interrupt(usize::from(vector - WIRE_FIRST));
                }
                APIC_ERROR => kinfo!("local APIC error {:#x}", apic::error_status()),
                // Spurious interrupts must not be acknowledged.
                SPURIOUS => return,
                other => kinfo!("unexpected interrupt {other:#x}"),
            }
            apic::end_of_interrupt();
            if reschedule {
                sched::reschedule();
            }
        }
    }
    if frame.in_program() {
        process::end_if_stopped();
    }
}

fn exception_name(vector: u64) -> &'static str {
    match vector {
        0 => "division by zero",
        1 => "debug exception",
        NON_MASKABLE => "hardware failure (NMI)",
        4 => "overflow",
        5 => "bound range exceeded",
        6 => "invalid instruction",
        7 => "floating point not available",
        DOUBLE_FAULT => "double fault",
        10 => "invalid task state",
        11 => "missing segment",
        12 => "stack segment fault",
        GENERAL_PROTECTION => "general protection fault",
        PAGE_FAULT => "page fault",
        16 => "floating point error",
        17 => "unaligned access",
        MACHINE_CHECK => "hardware failure (machine check)",
        19 => "vector floating point error",
        _ => "unknown processor exception",
    }
}

fn describe(frame: &Frame, address: u64) -> Line {
    match frame.vector {
        PAGE_FAULT => {
            let action = match frame.error {
                error if error & (1 << 4) != 0 => "running code at",
                error if error & (1 << 1) != 0 => "writing to",
                _ => "reading from",
            };
            let cause = if frame.error & 1 == 0 { "nothing is there" } else { "not allowed" };
            line!("page fault {action} address {address:#x}: {cause}")
        }
        vector => line!("{} (error code {:#x})", exception_name(vector), frame.error),
    }
}

/// What a program did wrong, short enough for the list on the screen.
fn describe_briefly(frame: &Frame, address: u64) -> Line {
    match frame.vector {
        PAGE_FAULT if frame.error & (1 << 4) != 0 => line!("ran code at {address:#x}"),
        PAGE_FAULT if frame.error & (1 << 1) != 0 => line!("wrote to {address:#x}"),
        PAGE_FAULT => line!("read from {address:#x}"),
        GENERAL_PROTECTION => line!("forbidden instruction"),
        vector => line!("{}", exception_name(vector)),
    }
}

fn on_exception(frame: &Frame) {
    let address: u64;
    // SAFETY: reading CR2 has no side effects.
    unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags)) };

    // Hardware failures concern everyone, whoever was running.
    let hardware = matches!(frame.vector, NON_MASKABLE | DOUBLE_FAULT | MACHINE_CHECK);
    if frame.in_program() && !hardware {
        enable();
        let write = frame.error & (1 << 1) != 0;
        let execute = frame.error & (1 << 4) != 0;
        if frame.vector == PAGE_FAULT && process::provide_page(address, write, execute) {
            disable();
            return;
        }
        kinfo!("program fault: {} at {:#x}", &*describe(frame, address), frame.rip);
        process::end_with_fault(&describe_briefly(frame, address));
    }

    // With no stack left, the processor cannot even report the page fault.
    let stack_full = frame.vector == DOUBLE_FAULT && frame.rsp.abs_diff(address) < 8192;
    let reason =
        if stack_full { line!("the kernel stack is full") } else { describe(frame, address) };
    let place = line!("instruction at {:#x}", frame.rip);
    panic::stop(&reason, &place, || {
        let f = frame;
        panic::detail(format_args!("vector {} error {:#x} cr2 {address:#x}", f.vector, f.error));
        panic::detail(format_args!(
            "rip {:#x} cs {:#x} flags {:#x} rsp {:#x} ss {:#x}",
            f.rip, f.cs, f.flags, f.rsp, f.ss
        ));
        panic::detail(format_args!(
            "rax {:#x} rbx {:#x} rcx {:#x} rdx {:#x} rsi {:#x} rdi {:#x} rbp {:#x}",
            f.rax, f.rbx, f.rcx, f.rdx, f.rsi, f.rdi, f.rbp
        ));
        panic::detail(format_args!(
            "r8 {:#x} r9 {:#x} r10 {:#x} r11 {:#x} r12 {:#x} r13 {:#x} r14 {:#x} r15 {:#x}",
            f.r8, f.r9, f.r10, f.r11, f.r12, f.r13, f.r14, f.r15
        ));
    })
}
