//! Turning the computer off and restarting it.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use luxe_abi::Error;
use luxe_acpi::Power;

use crate::arch::port::{self, Port};
use crate::arch::{cpu, interrupts};
use crate::sched::{self, Priority};
use crate::sync::SpinLock;
use crate::{console, files, kinfo, kwarn, process, screen, timer, watchdog};

static POWER: SpinLock<Power> = SpinLock::new(Power { off: None, restart: None });

static STOPPING: AtomicBool = AtomicBool::new(false);

/// Whether the computer is about to turn off, so that nothing new may start.
pub fn is_stopping() -> bool {
    STOPPING.load(Ordering::SeqCst)
}

/// 0 while the computer is awake. While it sleeps, the time from which a key or a
/// mouse button wakes it.
static WAKES_FROM: AtomicU64 = AtomicU64::new(0);

pub fn is_asleep() -> bool {
    WAKES_FROM.load(Ordering::Acquire) != 0
}

/// Lets all programs stand still with a black screen, until somebody presses a key or
/// a mouse button. Processors without work halt, so little power is used. Returns
/// afterwards.
pub fn sleep() -> Result<(), Error> {
    /// The hand may still be on the mouse.
    const PAUSE: u64 = 700_000;
    if watchdog::is_on() || is_stopping() {
        return Err(Error::NotReady);
    }
    let until = timer::now() + PAUSE;
    if WAKES_FROM.compare_exchange(0, until, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return Err(Error::NotReady);
    }
    kinfo!("sleep: starts");
    // This thread belongs to a program, so it stands still as well.
    sched::spawn(Priority::High, || {
        sched::set_frozen(true);
        // Nobody draws any more after that.
        sched::sleep(20_000);
        if is_asleep() {
            screen::darken();
        }
    });
    while is_asleep() {
        sched::sleep(5_000);
    }
    Ok(())
}

/// Called for all input. Returns whether the computer slept, so that the input had no
/// other meaning. `wakes`: it is enough to end the sleep.
pub fn on_input(wakes: bool) -> bool {
    let from = WAKES_FROM.load(Ordering::Acquire);
    if from == 0 {
        return false;
    }
    if wakes && timer::now() >= from {
        WAKES_FROM.store(0, Ordering::Release);
        screen::light_up();
        sched::set_frozen(false);
        kinfo!("sleep: over");
    }
    true
}

/// Remembers what the firmware says about it.
pub fn init(power: Power) {
    kinfo!("power: {power:x?}");
    *POWER.lock() = power;
}

/// Ends all programs, makes sure that all files are safe, and turns the
/// computer off or restarts it. `caller` is the program that asked for it.
pub fn stop_computer(restart: bool, caller: u64) -> ! {
    STOPPING.store(true, Ordering::SeqCst);
    console::say(if restart { "Restarting" } else { "Turning off" });
    process::stop_all_except(caller);
    files::close_for_good();
    kinfo!("all files are safe, {}", if restart { "restarting" } else { "turning off" });
    let power = *POWER.lock();
    if restart {
        restart_now(power)
    }
    if let Some(off) = power.off {
        turn_off(&off);
    }
    kwarn!("the computer did not turn off");
    console::write(b"\nAll files are safe. You can turn off the computer now.\n");
    loop {
        sched::wait(None);
    }
}

fn turn_off(off: &luxe_acpi::PowerOff) {
    const IN_CONTROL: u16 = 1;
    /// Which kind of sleep, and the bit that starts it.
    const SLEEP_BITS: u16 = 0b1111 << 10;
    const START: u16 = 1 << 13;
    let wait = |micros: u64, done: &dyn Fn() -> bool| {
        let limit = timer::now() + micros;
        while !done() && timer::now() < limit {
            sched::sleep(1000);
        }
    };
    let (first, _) = off.control[0];
    if let Some((command, enable)) = off.take_over
        && port::read_16(first) & IN_CONTROL == 0
    {
        // SAFETY: the firmware's tables name this port for this purpose.
        unsafe { Port::new(command) }.write(enable);
        wait(1_000_000, &|| port::read_16(first) & IN_CONTROL != 0);
    }
    // First choose the kind of sleep on every port, then start it.
    for start in [0, START] {
        for (address, value) in off.control.into_iter().filter(|&(address, _)| address != 0) {
            let kept = port::read_16(address) & !(SLEEP_BITS | START);
            // SAFETY: as above. All files are safe and all programs have ended.
            unsafe { port::write_16(address, kept | value & SLEEP_BITS | start) };
        }
    }
    wait(1_000_000, &|| false);
}

fn restart_now(power: Power) -> ! {
    /// Asks the keyboard controller to restart the processor.
    const KEYBOARD_CONTROLLER: (u16, u8) = (0x64, 0xfe);
    interrupts::disable();
    for (address, value) in power.restart.into_iter().chain([KEYBOARD_CONTROLLER]) {
        // SAFETY: these ports are there to restart the computer. All files are
        // safe and all programs have ended.
        unsafe { Port::new(address) }.write(value);
        let start = timer::now();
        while timer::now() - start < 200_000 {
            core::hint::spin_loop();
        }
    }
    // A fault without any handler always restarts the processor.
    let nothing = [0u8; 10];
    // SAFETY: nothing after this point has to work.
    unsafe { asm!("lidt [{}]", "int3", in(reg) &nothing) };
    cpu::halt_forever()
}
