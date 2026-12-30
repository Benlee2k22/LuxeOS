//! Starts the other processors.
//!
//! A processor starts in the 16-bit mode of the first PCs and can only begin
//! below 1 MB. A small piece of code there takes it straight to 64-bit mode.

use alloc::boxed::Box;
use core::arch::global_asm;
use core::sync::atomic::Ordering;

use luxe_acpi::InterruptModel;
use luxe_boot_protocol::{DIRECT_MAP_BASE, MemoryKind, MemoryRegion, PAGE_SIZE};

use super::percpu::{self, PerCpu};
use super::{apic, cpu, gdt, interrupts, paging, syscall};
use crate::{kwarn, memory, sched};

// Position-independent: it addresses its data relative to the start of its page,
// which is also the start of its real-mode segment.
global_asm!(
    ".balign 16",
    ".code16",
    "start_code:",
    "cli",
    "cld",
    "movw %cs, %ax",
    "movw %ax, %ds",
    // Large pages and more than 4 GB.
    "movl $0x20, %eax",
    "movl %eax, %cr4",
    "movl start_tables - start_code, %eax",
    "movl %eax, %cr3",
    // Long mode and no-execute pages.
    "movl $0xc0000080, %ecx",
    "rdmsr",
    "orl $0x900, %eax",
    "wrmsr",
    "lgdtl start_segments - start_code",
    // Paging, write protection and protected mode, with caches on.
    "movl $0x80010011, %eax",
    "movl %eax, %cr0",
    // A far jump through the pointer below enters 64-bit mode.
    ".byte 0x66, 0xff, 0x2e",
    ".word start_far - start_code",
    ".code64",
    "start_long:",
    "movl $0x10, %eax",
    "movl %eax, %ds",
    "movl %eax, %es",
    "movl %eax, %ss",
    "movq start_stack(%rip), %rsp",
    "movq start_data(%rip), %rdi",
    "xorl %ebp, %ebp",
    "callq *start_entry(%rip)",
    "ud2",
    ".balign 8",
    "start_table:",
    ".quad 0",
    // Marked as used already, because the processor cannot write to this page.
    ".quad 0x00af9b000000ffff",
    ".quad 0x00cf93000000ffff",
    "start_segments:",
    ".word 23",
    "start_segments_base:",
    ".long 0",
    ".balign 8",
    "start_far:",
    ".long 0",
    ".word 8",
    ".balign 8",
    "start_tables:",
    ".quad 0",
    "start_stack:",
    ".quad 0",
    "start_data:",
    ".quad 0",
    "start_entry:",
    ".quad 0",
    "start_end:",
    options(att_syntax),
);

unsafe extern "C" {
    static start_code: u8;
    static start_long: u8;
    static start_table: u8;
    static start_segments_base: u8;
    static start_far: u8;
    static start_tables: u8;
    static start_stack: u8;
    static start_data: u8;
    static start_entry: u8;
    static start_end: u8;
}

/// A page below 1 MB, seen through the direct map.
struct StartPage(u64);

impl StartPage {
    fn find(regions: &[MemoryRegion]) -> Option<Self> {
        // The page allocator leaves this memory alone. Skip the first pages,
        // which some firmware still uses.
        (0x8000..0x9f000).step_by(PAGE_SIZE as usize).map(Self).find(|page| {
            regions.iter().any(|r| {
                r.kind == MemoryKind::USABLE && r.start <= page.0 && page.0 + PAGE_SIZE <= r.end()
            })
        })
    }

    fn offset(symbol: *const u8) -> u64 {
        symbol as u64 - (&raw const start_code) as u64
    }

    fn copy_code(&self) {
        let size = Self::offset(&raw const start_end);
        assert!(size <= PAGE_SIZE);
        // SAFETY: the page is free memory that nothing else uses, and the code
        // fits into it.
        unsafe {
            core::ptr::copy_nonoverlapping(
                &raw const start_code,
                (DIRECT_MAP_BASE + self.0) as *mut u8,
                size as usize,
            );
        }
        let long = self.0 + Self::offset(&raw const start_long);
        self.set(&raw const start_far, long as u32);
        let table = self.0 + Self::offset(&raw const start_table);
        self.set(&raw const start_segments_base, table as u32);
        self.set(&raw const start_entry, main as *const () as u64);
    }

    fn set<T>(&self, symbol: *const u8, value: T) {
        let address = DIRECT_MAP_BASE + self.0 + Self::offset(symbol);
        // SAFETY: the symbols lie inside the copied code. No processor reads
        // the page while it changes.
        unsafe { (address as *mut T).write_unaligned(value) };
    }
}

/// Starts all processors in `model`. Returns how many are running afterwards.
///
/// # Safety
///
/// May be called once, from a thread, with interrupts on. `regions` must be the
/// memory map from the bootloader.
pub unsafe fn start_all(model: &InterruptModel, regions: &[MemoryRegion]) -> usize {
    let own = percpu::this().apic_id;
    let listed = (model.processors as usize).min(percpu::MAX);
    let others = model.apic_ids[..listed].iter().copied().filter(|&id| id != own);
    let Some(page) = StartPage::find(regions) else {
        kwarn!("no free memory below 1 MB, so only one processor runs");
        return percpu::count();
    };
    let Some(tables) = memory::start_tables(page.0) else {
        kwarn!("cannot prepare page tables for the other processors");
        return percpu::count();
    };
    page.copy_code();
    page.set(&raw const start_tables, tables);

    for id in others {
        let index = percpu::count();
        let Some(stack) = memory::KernelStack::new(memory::STACK_PAGES) else { break };
        let task_state = gdt::prepare();
        let data = Box::leak(Box::new(PerCpu::new(index, id, task_state.state)));
        page.set(&raw const start_stack, stack.top());
        let start = Start { data: &raw mut *data, segments: Some(task_state) };
        page.set(&raw const start_data, Box::into_raw(Box::new(start)));
        sched::prepare_processor(index, stack);

        apic::send_init(id);
        sched::sleep(10_000);
        // The second attempt is for processors that missed the first.
        for _ in 0..2 {
            if percpu::count() > index {
                break;
            }
            apic::send_start(id, (page.0 / PAGE_SIZE) as u8);
            for _ in 0..50 {
                if percpu::count() > index {
                    break;
                }
                sched::sleep(1_000);
            }
        }
        if percpu::count() == index {
            // It could still wake up later, so its memory stays reserved.
            kwarn!("processor {id} did not start");
            break;
        }
    }
    percpu::count()
}

struct Start {
    data: *mut PerCpu,
    segments: Option<gdt::Prepared>,
}

/// The first Rust code on a new processor. Interrupts are off.
///
/// Until `install` has run, nothing here may take a lock, and that includes
/// allocating and freeing memory: waiting for a lock needs the processor data.
extern "sysv64" fn main(start: *mut Start) -> ! {
    // SAFETY: `start_all` made this box for this processor alone. The rest
    // follows the order that the first processor uses. The kernel's tables
    // contain everything that is in use here, including this stack.
    unsafe {
        paging::activate(paging::kernel_root());
        if let Some(segments) = (*start).segments.take() {
            gdt::load(segments);
        }
        interrupts::load();
        cpu::init();
        percpu::install((*start).data);
        drop(Box::from_raw(start));
    }
    syscall::init();
    apic::init_processor();
    let this = percpu::this();
    // Requests from before this processor counted do not concern it.
    paging::flush();
    super::tlb::poll();
    this.wake_ups.store(0, Ordering::Relaxed);
    sched::run_idle()
}
