//! Interrupt controllers: the local APIC in each processor, the I/O APICs that
//! collect device interrupts, and the old PICs, which are only turned off.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use luxe_acpi::{InterruptModel, Line};

use super::interrupts::{APIC_ERROR, SPURIOUS, TIMER};
use super::port::Port;
use crate::memory;

const APIC_BASE: u32 = 0x1b;
const X2APIC_FIRST: u32 = 0x800;
const ENABLED: u64 = 1 << 11;
const X2APIC: u64 = 1 << 10;

/// Registers, as offsets in the memory-mapped layout.
const ID: u32 = 0x20;
const PRIORITY: u32 = 0x80;
const END_OF_INTERRUPT: u32 = 0xb0;
const SPURIOUS_VECTOR: u32 = 0xf0;
const ERROR_STATUS: u32 = 0x280;
const TIMER_ENTRY: u32 = 0x320;
const LINE0_ENTRY: u32 = 0x350;
const ERROR_ENTRY: u32 = 0x370;
const TIMER_START: u32 = 0x380;
const TIMER_NOW: u32 = 0x390;
const TIMER_DIVIDE: u32 = 0x3e0;

const MASKED: u32 = 1 << 16;
const DIVIDE_BY_16: u32 = 0b0011;

/// Virtual address of the registers, or 0 in x2APIC mode, where they are
/// processor registers.
static REGISTERS: AtomicU64 = AtomicU64::new(0);

fn read_msr(register: u32) -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: only used for the APIC registers above, which exist on every
    // x86_64 processor and can be read without side effects.
    unsafe {
        asm!("rdmsr", in("ecx") register, out("eax") low, out("edx") high,
            options(nomem, nostack, preserves_flags));
    }
    u64::from(high) << 32 | u64::from(low)
}

/// # Safety
///
/// The value must be valid for the register and must not break memory safety.
unsafe fn write_msr(register: u32, value: u64) {
    // SAFETY: guaranteed by the caller.
    unsafe {
        asm!("wrmsr", in("ecx") register, in("eax") value as u32, in("edx") (value >> 32) as u32,
            options(nostack, preserves_flags));
    }
}

fn read(register: u32) -> u32 {
    match REGISTERS.load(Ordering::Relaxed) {
        0 => read_msr(X2APIC_FIRST + (register >> 4)) as u32,
        // SAFETY: `init` mapped the register page here for good.
        base => unsafe { ((base + u64::from(register)) as *const u32).read_volatile() },
    }
}

fn write(register: u32, value: u32) {
    match REGISTERS.load(Ordering::Relaxed) {
        // SAFETY: this module only writes valid values. They control when
        // interrupts arrive, and every vector has a handler.
        0 => unsafe { write_msr(X2APIC_FIRST + (register >> 4), u64::from(value)) },
        // SAFETY: as above, and `init` mapped the register page here for good.
        base => unsafe { ((base + u64::from(register)) as *mut u32).write_volatile(value) },
    }
}

/// Masks every input of the old interrupt controllers.
fn disable_pics() {
    // SAFETY: these are the standard ports of the two PICs, which nothing else
    // uses. All chipsets with an APIC still have them or ignore the writes.
    let ports = unsafe { [0x20, 0x21, 0xa0, 0xa1].map(|port| Port::new(port)) };
    let [command1, data1, command2, data2] = ports;
    // Move their vectors away from the exceptions first. A PIC can still send
    // a spurious interrupt while masked.
    command1.write(0x11);
    command2.write(0x11);
    data1.write(0xe0);
    data2.write(0xe8);
    data1.write(4);
    data2.write(2);
    data1.write(1);
    data2.write(1);
    data1.write(0xff);
    data2.write(0xff);
}

/// Prepares the local APIC of this processor. Returns `None` if its registers
/// cannot be mapped.
pub fn init(model: &InterruptModel) -> Option<()> {
    disable_pics();
    let base = read_msr(APIC_BASE);
    if base & X2APIC == 0 {
        let address = if model.local_apic != 0 { model.local_apic } else { base & 0xf_ffff_f000 };
        REGISTERS.store(memory::map_device(address, 4096)?, Ordering::Relaxed);
    }
    // SAFETY: this only sets the enable bit and keeps the address and mode.
    unsafe { write_msr(APIC_BASE, base | ENABLED) };

    write(LINE0_ENTRY, MASKED);
    write(TIMER_ENTRY, MASKED);
    write(TIMER_DIVIDE, DIVIDE_BY_16);
    write(ERROR_ENTRY, u32::from(APIC_ERROR));
    write(PRIORITY, 0);
    // Bit 8 switches the APIC on.
    write(SPURIOUS_VECTOR, 1 << 8 | u32::from(SPURIOUS));
    end_of_interrupt();
    Some(())
}

pub fn uses_x2apic() -> bool {
    REGISTERS.load(Ordering::Relaxed) == 0
}

pub fn end_of_interrupt() {
    write(END_OF_INTERRUPT, 0);
}

pub fn error_status() -> u32 {
    // The register shows new errors only after a write.
    write(ERROR_STATUS, 0);
    read(ERROR_STATUS)
}

/// Lets the timer count down without interrupts, to measure its speed.
pub fn start_counting() {
    write(TIMER_ENTRY, MASKED);
    write(TIMER_START, u32::MAX);
}

pub fn counted() -> u32 {
    u32::MAX - read(TIMER_NOW)
}

/// Sends one timer interrupt after `count` steps. 0 stops the timer.
pub fn set_timer(count: u32) {
    write(TIMER_ENTRY, u32::from(TIMER));
    write(TIMER_START, count);
}

fn local_id() -> u32 {
    let id = read(ID);
    if uses_x2apic() { id } else { id >> 24 }
}

/// Connects an old PC interrupt line to a vector on this processor.
pub fn connect(model: &InterruptModel, line: usize, vector: u8) -> Option<()> {
    let Line { input, active_low, level_triggered } = *model.legacy.get(line)?;
    for io_apic in model.io_apics.iter().flatten() {
        let registers = IoRegisters { base: memory::map_device(io_apic.address, 32)? };
        let inputs = (registers.read(1) >> 16 & 0xff) + 1;
        let Some(input) = input.checked_sub(io_apic.first_input).filter(|&i| i < inputs) else {
            continue;
        };
        let entry =
            u32::from(vector) | u32::from(active_low) << 13 | u32::from(level_triggered) << 15;
        // The target goes in first. The second write also removes the mask.
        registers.write(0x10 + input * 2 + 1, local_id() << 24);
        registers.write(0x10 + input * 2, entry);
        return Some(());
    }
    None
}

/// Masks every input of every I/O APIC. Returns the number of inputs.
pub fn mask_all(model: &InterruptModel) -> Option<u32> {
    let mut total = 0;
    for io_apic in model.io_apics.iter().flatten() {
        let registers = IoRegisters { base: memory::map_device(io_apic.address, 32)? };
        let inputs = (registers.read(1) >> 16 & 0xff) + 1;
        for input in 0..inputs {
            registers.write(0x10 + input * 2, MASKED);
        }
        total += inputs;
    }
    Some(total)
}

/// An I/O APIC shows one register at a time through a window.
struct IoRegisters {
    base: u64,
}

impl IoRegisters {
    fn select(&self, register: u32) -> *mut u32 {
        // SAFETY: `base` comes from `map_device` with room for both registers.
        // Only start-up code on the first processor uses them.
        unsafe { (self.base as *mut u32).write_volatile(register) };
        (self.base + 0x10) as *mut u32
    }

    fn read(&self, register: u32) -> u32 {
        // SAFETY: as in `select`.
        unsafe { self.select(register).read_volatile() }
    }

    fn write(&self, register: u32, value: u32) {
        // SAFETY: as in `select`. Every vector has a handler.
        unsafe { self.select(register).write_volatile(value) };
    }
}
