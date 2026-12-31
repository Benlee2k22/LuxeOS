//! Code that only makes sense on x86_64.
pub mod apic;
pub mod clock;
pub mod cpu;
pub mod gdt;
pub mod interrupts;
pub mod paging;
pub mod pci;
pub mod percpu;
pub mod port;
pub mod ps2;
pub mod rtc;
pub mod smp;
pub mod switch;
pub mod syscall;
pub mod temperature;
pub mod tlb;
