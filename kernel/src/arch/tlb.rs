//! Makes every processor forget old address translations.
//!
//! After a page is unmapped, its memory must not be reused until no processor
//! remembers the mapping. The caller raises a counter, interrupts the others
//! and waits until each has flushed.
//!
//! A processor may be waiting for a lock with interrupts off at that moment,
//! perhaps for one the caller holds. That is why waiting for a lock also calls
//! [`poll`].

use core::sync::atomic::{AtomicU64, Ordering};

use super::{apic, interrupts, paging, percpu};

static REQUESTED: AtomicU64 = AtomicU64::new(0);

/// Carries out requests from other processors.
pub fn poll() {
    let requested = REQUESTED.load(Ordering::SeqCst);
    // Before the first request there may be no processor data yet.
    if requested == 0 {
        return;
    }
    let interrupts_were_on = interrupts::disable();
    let cpu = percpu::this();
    if cpu.flushed.load(Ordering::Relaxed) < requested {
        paging::flush();
        cpu.flushed.fetch_max(requested, Ordering::SeqCst);
    }
    if interrupts_were_on {
        interrupts::enable();
    }
}

/// Returns when no processor remembers any mapping removed before the call.
pub fn flush_everywhere() {
    if percpu::all().count() <= 1 {
        paging::flush();
        return;
    }
    let request = REQUESTED.fetch_add(1, Ordering::SeqCst) + 1;
    poll();
    apic::interrupt_others(interrupts::FLUSH);
    for cpu in percpu::all() {
        while cpu.flushed.load(Ordering::SeqCst) < request {
            // Others may be waiting for this processor in turn.
            poll();
            core::hint::spin_loop();
        }
    }
}
