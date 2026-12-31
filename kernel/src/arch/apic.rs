//! Interrupt controllers: the local APIC in each processor, the I/O APICs that
//! collect device interrupts, and the old PICs, which are only turned off.

use core::sync::atomic::{AtomicU64, Ordering};

use luxe_acpi::{InterruptModel, Line};

use super::cpu::{read_msr, write_msr};
use super::interrupts::{self, APIC_ERROR, SPURIOUS, TIMER};
use super::percpu;
use super::port::Port;
use crate::memory;
use crate::sync::SpinLock;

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
const COMMAND_LOW: u32 = 0x300;
const COMMAND_HIGH: u32 = 0x310;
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

/// Finds the registers and prepares the APIC of the first processor. Returns
/// `None` if they cannot be mapped.
pub fn init(model: &InterruptModel) -> Option<()> {
    disable_pics();
    let base = read_msr(APIC_BASE);
    if base & X2APIC == 0 {
        let address = if model.local_apic != 0 { model.local_apic } else { base & 0xf_ffff_f000 };
        REGISTERS.store(memory::map_device(address, 4096)?, Ordering::Relaxed);
    }
    init_processor();
    Some(())
}

/// Prepares the local APIC of the current processor. The registers are at the
/// same address on all of them.
pub fn init_processor() {
    let mode = if uses_x2apic() { ENABLED | X2APIC } else { ENABLED };
    // SAFETY: this only sets the enable bits and keeps the address.
    unsafe { write_msr(APIC_BASE, read_msr(APIC_BASE) | mode) };

    write(LINE0_ENTRY, MASKED);
    write(TIMER_ENTRY, MASKED);
    write(TIMER_DIVIDE, DIVIDE_BY_16);
    write(ERROR_ENTRY, u32::from(APIC_ERROR));
    write(PRIORITY, 0);
    // Bit 8 switches the APIC on.
    write(SPURIOUS_VECTOR, 1 << 8 | u32::from(SPURIOUS));
    end_of_interrupt();
}

/// Sends a command to other processors. `target` is an APIC number.
fn send(target: u32, command: u32) {
    const PENDING: u32 = 1 << 12;
    // The two halves must not be separated by an interrupt that sends as well.
    let interrupts_were_on = interrupts::disable();
    if uses_x2apic() {
        let value = u64::from(target) << 32 | u64::from(command);
        // SAFETY: the command only interrupts processors, and every vector has
        // a handler. Start commands come from `smp`, which prepares the code.
        unsafe { write_msr(X2APIC_FIRST + (COMMAND_LOW >> 4), value) };
    } else {
        while read(COMMAND_LOW) & PENDING != 0 {
            core::hint::spin_loop();
        }
        write(COMMAND_HIGH, target << 24);
        write(COMMAND_LOW, command);
    }
    if interrupts_were_on {
        interrupts::enable();
    }
}

const ASSERT: u32 = 1 << 14;
const ALL_OTHERS: u32 = 0b11 << 18;

pub fn interrupt(cpu: &percpu::PerCpu, vector: u8) {
    send(cpu.apic_id, ASSERT | u32::from(vector));
}

pub fn interrupt_others(vector: u8) {
    send(0, ALL_OTHERS | ASSERT | u32::from(vector));
}

/// Interrupts the other processors even if they have interrupts turned off.
pub fn stop_others() {
    if percpu::all().count() > 1 {
        send(0, ALL_OTHERS | ASSERT | 0b100 << 8);
    }
}

pub fn send_init(target: u32) {
    send(target, ASSERT | 0b101 << 8);
}

/// Starts a processor at the given page below 1 MB.
pub fn send_start(target: u32, page: u8) {
    send(target, ASSERT | 0b110 << 8 | u32::from(page));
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

pub fn local_id() -> u32 {
    let id = read(ID);
    if uses_x2apic() { id } else { id >> 24 }
}

/// An I/O APIC, with its first input and how many it has.
#[derive(Clone, Copy)]
struct IoApic {
    registers: IoRegisters,
    first: u32,
    inputs: u32,
}

static IO_APICS: SpinLock<[Option<IoApic>; luxe_acpi::MAX_IO_APICS]> =
    SpinLock::new([None; luxe_acpi::MAX_IO_APICS]);

/// Connects an old PC interrupt line to a vector on this processor.
pub fn connect(model: &InterruptModel, line: usize, vector: u8) -> Option<()> {
    let Line { input, active_low, level_triggered } = *model.legacy.get(line)?;
    let entry = u32::from(vector) | u32::from(active_low) << 13 | u32::from(level_triggered) << 15;
    write_entry(input, entry, true)
}

/// Lets a wire that devices share send interrupts with a vector.
///
/// A muted wire keeps its vector. The controller compares it with the end of the
/// last interrupt, and would never let the wire speak again otherwise.
pub fn set_wire(input: u32, vector: u8, active_low: bool, is_muted: bool) {
    const LEVEL: u32 = 1 << 15;
    let entry = u32::from(vector) | u32::from(active_low) << 13 | LEVEL;
    let _ = write_entry(input, if is_muted { entry | MASKED } else { entry }, !is_muted);
}

/// Turns an input off for good.
pub fn mask_input(input: u32) {
    let _ = write_entry(input, MASKED, false);
}

/// Makes an input send signals that processors cannot turn off (NMI).
pub fn send_unstoppable(input: u32) -> Option<()> {
    write_entry(input, 0b100 << 8, true)
}

pub fn has_input(input: u32) -> bool {
    find_input(input).is_some()
}

/// The controller of an input, and its number there.
fn find_input(input: u32) -> Option<(IoApic, u32)> {
    IO_APICS.lock().iter().flatten().find_map(|io_apic| {
        let own = input.checked_sub(io_apic.first).filter(|&own| own < io_apic.inputs)?;
        Some((*io_apic, own))
    })
}

fn write_entry(input: u32, entry: u32, with_target: bool) -> Option<()> {
    let (io_apic, own) = find_input(input)?;
    // Both parts of an access belong together.
    let guard = IO_APICS.lock();
    if with_target {
        // The target goes in first. The second write also removes the mask.
        io_apic.registers.write(0x10 + own * 2 + 1, first_id() << 24);
    }
    io_apic.registers.write(0x10 + own * 2, entry);
    drop(guard);
    Some(())
}

/// The processor that started first gets all interrupts of devices.
fn first_id() -> u32 {
    percpu::all().next().map_or_else(local_id, |cpu| cpu.apic_id)
}

/// Finds all I/O APICs and masks their inputs. Returns the number of inputs.
pub fn mask_all(model: &InterruptModel) -> Option<u32> {
    let mut total = 0;
    for (index, io_apic) in model.io_apics.iter().flatten().enumerate() {
        let registers = IoRegisters { base: memory::map_device(io_apic.address, 32)? };
        let inputs = (registers.read(1) >> 16 & 0xff) + 1;
        for input in 0..inputs {
            registers.write(0x10 + input * 2, MASKED);
        }
        total += inputs;
        IO_APICS.lock()[index] = Some(IoApic { registers, first: io_apic.first_input, inputs });
    }
    Some(total)
}

/// An I/O APIC shows one register at a time through a window. After start-up,
/// only the holder of the lock on `IO_APICS` may use it.
#[derive(Clone, Copy)]
struct IoRegisters {
    base: u64,
}

impl IoRegisters {
    fn select(&self, register: u32) -> *mut u32 {
        // SAFETY: `base` comes from `map_device` with room for both registers.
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
