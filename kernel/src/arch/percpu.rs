//! Data that each processor has for itself, reached through its GS register.

use core::arch::asm;
use core::cell::UnsafeCell;
use core::ptr::null;
use core::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering};

use super::cpu::write_msr;
use super::gdt::TaskState;
use crate::sched::Thread;

pub const MAX: usize = luxe_acpi::MAX_PROCESSORS;

const GS_BASE: u32 = 0xc000_0101;
const KERNEL_GS_BASE: u32 = 0xc000_0102;

/// The entry code in `syscall` uses the offsets of the first three fields.
#[repr(C)]
pub struct PerCpu {
    this: *const PerCpu,
    /// Holds the stack pointer of a program for a moment during entry.
    user_stack: UnsafeCell<u64>,
    /// Top of the kernel stack of the current thread.
    kernel_stack: UnsafeCell<u64>,
    pub index: usize,
    pub apic_id: u32,
    task_state: *mut TaskState,
    /// The thread that is running. Null before the scheduler starts.
    pub current: AtomicPtr<Thread>,
    /// The last flush request this processor has carried out.
    pub flushed: AtomicU64,
    /// Times this processor woke from its idle state.
    pub wake_ups: AtomicU64,
}

// SAFETY: the shared fields are atomic. The cells and the task state are only
// used by the processor itself, with interrupts off.
unsafe impl Sync for PerCpu {}
// SAFETY: as above.
unsafe impl Send for PerCpu {}

static ALL: [AtomicPtr<PerCpu>; MAX] = [const { AtomicPtr::new(core::ptr::null_mut()) }; MAX];
/// Processors that run threads, counted from 0 without gaps.
static COUNT: AtomicUsize = AtomicUsize::new(0);

impl PerCpu {
    pub const fn new(index: usize, apic_id: u32, task_state: *mut TaskState) -> Self {
        Self {
            this: null(),
            user_stack: UnsafeCell::new(0),
            kernel_stack: UnsafeCell::new(0),
            index,
            apic_id,
            task_state,
            current: AtomicPtr::new(core::ptr::null_mut()),
            flushed: AtomicU64::new(0),
            wake_ups: AtomicU64::new(0),
        }
    }

    /// Sets the stack for the next entry from a program.
    ///
    /// # Safety
    ///
    /// Must be called by this processor with interrupts off. `top` must be the
    /// upper end of the kernel stack of the thread about to run.
    pub unsafe fn set_kernel_stack(&self, top: u64) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            *self.kernel_stack.get() = top;
            (&raw mut (*self.task_state).privilege_stacks).cast::<u64>().write_unaligned(top);
        }
    }
}

/// Makes `data` the data of the processor that calls this.
///
/// # Safety
///
/// Must be called once on each processor, with a `data` of its own that stays
/// valid for good.
pub unsafe fn install(data: *mut PerCpu) {
    // SAFETY: guaranteed by the caller. In the kernel GS points here. The
    // other register holds the value for programs, which is always 0.
    unsafe {
        (*data).this = data;
        write_msr(GS_BASE, data as u64);
        write_msr(KERNEL_GS_BASE, 0);
        ALL[(*data).index].store(data, Ordering::SeqCst);
    }
}

/// The scheduler reports each processor that has joined it.
pub fn joined() {
    COUNT.fetch_add(1, Ordering::SeqCst);
}

/// The data of the current processor. With interrupts on, the thread may move
/// to another processor at any time, so the answer can be outdated at once.
pub fn this() -> &'static PerCpu {
    let this: *const PerCpu;
    // SAFETY: `install` ran before anything calls this. The first field points
    // to the structure, which lives for good.
    unsafe {
        asm!("mov {}, gs:[0]", out(reg) this, options(nostack, preserves_flags, readonly));
        &*this
    }
}

pub fn count() -> usize {
    COUNT.load(Ordering::SeqCst)
}

/// Every processor that uses the kernel's memory, even if it runs no threads
/// yet.
pub fn all() -> impl Iterator<Item = &'static PerCpu> {
    // SAFETY: every pointer that is not null was stored by `install`.
    ALL.iter().filter_map(|slot| unsafe { slot.load(Ordering::SeqCst).as_ref() })
}
