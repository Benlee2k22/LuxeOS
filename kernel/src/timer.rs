//! Time since start-up and timed wake-ups.
//!
//! There is no regular tick. The timer is set for the next moment something
//! has to happen, and the scheduler lets the processor sleep until then.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::arch::apic;
use crate::arch::clock::{self, Speed};

static START: AtomicU64 = AtomicU64::new(0);
static TICKS_PER_SECOND: AtomicU64 = AtomicU64::new(0);
static TIMER_PER_SECOND: AtomicU64 = AtomicU64::new(0);

static INTERRUPTS: AtomicU64 = AtomicU64::new(0);

pub fn init(start: u64, speed: Speed) {
    START.store(start, Ordering::Relaxed);
    TICKS_PER_SECOND.store(speed.time_stamp, Ordering::Relaxed);
    TIMER_PER_SECOND.store(speed.apic_timer, Ordering::Relaxed);
}

pub fn on_interrupt() {
    INTERRUPTS.fetch_add(1, Ordering::Relaxed);
}

/// Converts time stamp counts to microseconds. Returns 0 before `init`.
pub fn micros(ticks: u64) -> u64 {
    let speed = TICKS_PER_SECOND.load(Ordering::Relaxed);
    (u128::from(ticks) * 1_000_000).checked_div(u128::from(speed)).unwrap_or(0) as u64
}

/// Microseconds since the kernel started.
pub fn now() -> u64 {
    micros(clock::ticks().saturating_sub(START.load(Ordering::Relaxed)))
}

/// Sets the timer of this processor for `at`, replacing any earlier setting.
pub fn wake_at(at: u64) {
    let wait = u128::from(at.saturating_sub(now()));
    let count = wait * u128::from(TIMER_PER_SECOND.load(Ordering::Relaxed)) / 1_000_000;
    // The two clocks differ slightly. Waking a little late saves a second
    // wake-up for the rest of the time.
    let count = count + count / 1000;
    // At least 1, because 0 would stop the timer. Very long waits end early,
    // and the scheduler then simply sets it again.
    apic::set_timer(count.clamp(1, u128::from(u32::MAX)) as u32);
}

/// Turns the timer of this processor off.
pub fn stop() {
    apic::set_timer(0);
}

/// Waits for one real timer interrupt. Returns how late it was in
/// microseconds, or `None` if it did not come. Interrupts must be on.
pub fn self_test() -> Option<u64> {
    const DELAY: u64 = 2_000;
    const LIMIT: u64 = 200_000;
    let before = INTERRUPTS.load(Ordering::Relaxed);
    let start = now();
    wake_at(start + DELAY);
    while INTERRUPTS.load(Ordering::Relaxed) == before {
        if now() - start > LIMIT {
            return None;
        }
        core::hint::spin_loop();
    }
    // Slightly early is possible, since the two counters are measured apart.
    let took = now() - start;
    (took >= DELAY * 9 / 10).then(|| took.saturating_sub(DELAY))
}
