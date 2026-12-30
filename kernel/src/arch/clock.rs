//! Time stamp counter, used to measure start-up.

use core::arch::x86_64::_rdtsc;

use super::port::Port;

pub fn ticks() -> u64 {
    // SAFETY: every x86_64 processor has this counter and ring 0 may read it.
    unsafe { _rdtsc() }
}

const PIT_HZ: u64 = 1_193_182;
/// About 5 ms.
const PIT_COUNT: u16 = 5966;
const ATTEMPTS: usize = 3;

/// Measures the counter against the legacy interval timer.
///
/// Waits for about 15 ms in total. That is acceptable once at start-up. Phase 2
/// replaces it with timer interrupts. Returns `None` if the timer is missing.
pub fn measure_frequency() -> Option<u64> {
    let mut samples = [0; ATTEMPTS];
    for sample in &mut samples {
        *sample = measure_once()?;
    }
    // Anything that interrupts a virtual machine only makes a sample longer or
    // shorter by chance, so take the middle one.
    samples.sort_unstable();
    Some(samples[ATTEMPTS / 2])
}

fn measure_once() -> Option<u64> {
    // SAFETY: these are the standard PC timer ports. Channel 2 only drives the
    // speaker, and nothing else in the kernel uses it.
    let (gate, command, data) = unsafe { (Port::new(0x61), Port::new(0x43), Port::new(0x42)) };
    const OUTPUT: u8 = 1 << 5;

    let saved = gate.read();
    // Speaker off, channel 2 counting.
    gate.write(saved & !0b10 | 1);
    // Channel 2, low byte then high byte, output goes high at zero.
    command.write(0b1011_0000);
    let [low, high] = PIT_COUNT.to_le_bytes();
    data.write(low);
    data.write(high);

    let start = ticks();
    // Real counters run below 10 GHz, so this limit is at least 100 ms.
    let limit = 1_000_000_000;
    let mut elapsed = 0;
    while gate.read() & OUTPUT == 0 {
        elapsed = ticks().wrapping_sub(start);
        if elapsed > limit {
            break;
        }
        core::hint::spin_loop();
    }
    if elapsed <= limit {
        elapsed = ticks().wrapping_sub(start);
    }
    gate.write(saved);
    (elapsed > 0 && elapsed <= limit).then(|| elapsed * PIT_HZ / u64::from(PIT_COUNT))
}
