//! The time stamp counter and how fast it runs.

use core::arch::x86_64::_rdtsc;

use super::apic;
use super::port::Port;

pub fn ticks() -> u64 {
    // SAFETY: every x86_64 processor has this counter and ring 0 may read it.
    unsafe { _rdtsc() }
}

const PIT_HZ: u64 = 1_193_182;
/// About 5 ms.
const PIT_COUNT: u16 = 5966;
const ATTEMPTS: usize = 3;

/// Counts per second.
#[derive(Clone, Copy)]
pub struct Speed {
    pub time_stamp: u64,
    /// The local APIC timer, after its divider.
    pub apic_timer: u64,
}

/// Measures both counters against the legacy interval timer.
///
/// This waits for about 15 ms in total, once at start-up. Returns `None` if
/// the interval timer is missing.
pub fn measure() -> Option<Speed> {
    let mut samples = [(0, 0); ATTEMPTS];
    for sample in &mut samples {
        *sample = measure_once()?;
    }
    // Interruptions of a virtual machine make single samples wrong, so take
    // the middle one.
    samples.sort_unstable();
    let (time_stamp, apic_timer) = samples[ATTEMPTS / 2];
    (apic_timer > 0).then_some(Speed { time_stamp, apic_timer })
}

fn measure_once() -> Option<(u64, u64)> {
    // SAFETY: these are the standard PC timer ports. Channel 2 only drives the
    // speaker, and nothing else in the kernel uses it.
    let (gate, command, data) = unsafe { (Port::new(0x61), Port::new(0x43), Port::new(0x42)) };
    const OUTPUT: u8 = 1 << 5;
    // Real counters run below 10 GHz, so this limit is at least 100 ms.
    const LIMIT: u64 = 1_000_000_000;

    let saved = gate.read();
    // Speaker off, channel 2 counting.
    gate.write(saved & !0b10 | 1);
    // Channel 2, low byte then high byte, output goes high at zero.
    command.write(0b1011_0000);
    let [low, high] = PIT_COUNT.to_le_bytes();
    data.write(low);
    data.write(high);

    apic::start_counting();
    let start = ticks();
    let mut elapsed = 0;
    while gate.read() & OUTPUT == 0 && elapsed <= LIMIT {
        elapsed = ticks().wrapping_sub(start);
        core::hint::spin_loop();
    }
    let counted = u64::from(apic::counted());
    let elapsed = ticks().wrapping_sub(start);
    gate.write(saved);
    let per_second = |count: u64| count * PIT_HZ / u64::from(PIT_COUNT);
    (elapsed <= LIMIT).then(|| (per_second(elapsed), per_second(counted)))
}
