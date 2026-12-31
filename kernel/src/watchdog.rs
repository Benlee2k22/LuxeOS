//! Restarts the computer if a new version of Luxe OS hangs.
//!
//! This only happens during the first start of an update, until the shell or the
//! desktop says that it works. After the restart, the old version comes back.
//!
//! The old timer of the mainboard sends signals that no code can turn off, not
//! even a kernel that waits for a lock forever. Their handler uses no locks and
//! nothing that belongs to a processor.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use luxe_acpi::{InterruptModel, Power};

use crate::arch::apic;
use crate::arch::port::Port;
use crate::kinfo;

/// How long the start may take. The desktop says after ten seconds that it works.
const LIMIT: u32 = if cfg!(feature = "hang-test") { 15 } else { 180 };
/// The slowest that the timer can do: 1,193,182 Hz, divided by 65,536.
const PER_SECOND: u32 = 18;

static IS_ON: AtomicBool = AtomicBool::new(false);
static LEFT: AtomicU32 = AtomicU32::new(0);
static INPUT: AtomicU32 = AtomicU32::new(0);
/// Port and value for a restart, or 0.
static RESTART: AtomicU32 = AtomicU32::new(0);

/// Starts to wait. `power` is what the firmware says about restarting.
pub fn start(model: &InterruptModel, power: &Power) {
    let restart = power.restart.map_or(0, |(port, value)| u32::from(port) << 8 | u32::from(value));
    RESTART.store(restart, Ordering::Relaxed);
    LEFT.store(LIMIT * PER_SECOND, Ordering::Relaxed);
    let line = model.legacy[0];
    INPUT.store(line.input, Ordering::Relaxed);
    IS_ON.store(true, Ordering::Release);
    // SAFETY: nothing else uses the first channel of this timer. Its signal has a
    // handler, which counts.
    let (command, data) = unsafe { (Port::new(0x43), Port::new(0x40)) };
    // First channel, both bytes, again and again. 0 stands for 65,536.
    command.write(0b0011_0100);
    data.write(0);
    data.write(0);
    match apic::send_unstoppable(line.input) {
        Some(()) => kinfo!("watchdog: this version has {LIMIT} seconds to start"),
        None => IS_ON.store(false, Ordering::Release),
    }
}

pub fn is_on() -> bool {
    IS_ON.load(Ordering::Acquire)
}

/// This version works.
pub fn stop() {
    if IS_ON.swap(false, Ordering::AcqRel) {
        apic::mask_input(INPUT.load(Ordering::Relaxed));
        kinfo!("watchdog: this version works");
    }
}

/// Called for every signal that cannot be turned off. Returns whether it came
/// from the timer, as far as one can know.
pub fn count() -> bool {
    if !IS_ON.load(Ordering::Acquire) {
        return false;
    }
    if LEFT.fetch_sub(1, Ordering::Relaxed) > 1 {
        return true;
    }
    // SAFETY: only writes to the serial port and to ports that restart the
    // computer. Nothing has to work after that.
    let serial = unsafe { Port::new(0x3f8) };
    b"\r\n[warn] watchdog: this version hangs, restarting\r\n"
        .iter()
        .for_each(|&b| serial.write(b));
    let restart = RESTART.load(Ordering::Relaxed);
    if restart != 0 {
        // SAFETY: as above.
        unsafe { Port::new((restart >> 8) as u16) }.write(restart as u8);
    }
    // SAFETY: as above. This asks the keyboard controller.
    unsafe { Port::new(0x64) }.write(0xfe);
    (0..100_000_000).for_each(|_| core::hint::spin_loop());
    let nothing = [0u8; 10];
    // SAFETY: a fault without any handler restarts the processor.
    unsafe { asm!("lidt [{}]", "int3", in(reg) &nothing) };
    true
}
