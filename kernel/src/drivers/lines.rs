//! Interrupts over the old wires, for chipsets without messages.
//!
//! Several devices share a wire, and only the firmware's own programs know which
//! device is on which one. So the kernel listens to all of them. When one speaks,
//! it gets muted, and everybody who could be meant looks at their device. Each of
//! them then calls `rearm`, and after the last one the wire may speak again. If it
//! opened earlier, an important thread could keep a less important one from ever
//! calming its device.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use alloc::vec::Vec;

use luxe_acpi::InterruptModel;
use luxe_pci::Device;

use super::{PciPorts, Problem, VECTORS, WAITING, read_config};
use crate::arch::{apic, interrupts};
use crate::sync::SpinLock;
use crate::{kinfo, kwarn, sched, timer};

struct Wire {
    /// Input of the interrupt controllers.
    input: u32,
    active_low: bool,
    is_muted: bool,
    /// Who was woken and has not looked yet, one bit for each number in `WAITING`.
    asked: usize,
    muted_at: u64,
    /// Nobody could calm it, so it stays muted for a while.
    is_broken: bool,
    /// Since when it was counted how often it spoke.
    since: u64,
    count: u32,
}

impl Wire {
    fn apply(&self, number: usize) {
        let vector = interrupts::WIRE_FIRST + number as u8;
        apic::set_wire(self.input, vector, self.active_low, self.is_muted);
    }
}

static WIRES: SpinLock<Vec<Wire>> = SpinLock::new(Vec::new());
/// All devices, to find out who speaks.
static DEVICES: SpinLock<Vec<Device>> = SpinLock::new(Vec::new());
static HAS_SPOKEN: AtomicBool = AtomicBool::new(false);
static HAS_MUTED: AtomicBool = AtomicBool::new(false);
/// Which numbers in `WAITING` belong to devices on wires, one bit for each.
static USERS: AtomicUsize = AtomicUsize::new(0);

/// Finds the wires. Nothing speaks before the first device is added.
pub fn init(model: &InterruptModel, devices: &[Device]) {
    *DEVICES.lock() = devices.to_vec();
    let mut wires = WIRES.lock();
    let mut add = |input: u32, active_low: bool| {
        let is_new = wires.iter().all(|wire| wire.input != input);
        if is_new && wires.len() < usize::from(interrupts::WIRE_COUNT) && apic::has_input(input) {
            wires.push(Wire {
                input,
                active_low,
                is_muted: true,
                asked: 0,
                muted_at: 0,
                is_broken: false,
                since: 0,
                count: 0,
            });
        }
    };
    // Behind the 16 lines of the first PCs come those for PCI.
    (16..24).for_each(|input| add(input, true));
    // Very old chipsets lead them to lines of the first PCs. The firmware has
    // written down which, but these belong to other parts.
    const TAKEN: [u32; 9] = [0, 1, 2, 3, 4, 8, 12, 14, 15];
    for device in devices {
        let line = read_config(device, 0x3c) & 0xff;
        if (1..16).contains(&line) && !TAKEN.contains(&line) {
            let line = model.legacy[line as usize];
            add(line.input, line.active_low);
        }
    }
}

/// Lets a device use its wire. Its driver must calm the device after every
/// interrupt and then call `rearm`.
pub fn add(device: &Device) -> Result<usize, Problem> {
    if WIRES.lock().is_empty() {
        return Err("there are no interrupt lines");
    }
    let index = super::NEXT_VECTOR.fetch_add(1, Ordering::Relaxed);
    if index >= VECTORS {
        return Err("too many devices");
    }
    device.use_line(&mut PciPorts);
    if USERS.fetch_or(1 << index, Ordering::Relaxed) == 0 {
        kinfo!("interrupts: listening to {} shared lines", WIRES.lock().len());
    }
    HAS_MUTED.store(true, Ordering::Release);
    Ok(index)
}

/// Whether a device is on a shared wire.
pub fn is_user(index: usize) -> bool {
    USERS.load(Ordering::Relaxed) >> index & 1 != 0
}

/// Whether a device has to be asked often, because it is on a wire and none has
/// ever spoken.
pub fn is_doubtful(index: usize) -> bool {
    is_user(index) && !HAS_SPOKEN.load(Ordering::Relaxed)
}

/// Called by the interrupt handler.
pub fn on_interrupt(number: usize) {
    /// A device that nobody calms would keep a processor busy forever.
    const MOST: u32 = 5_000;
    const PERIOD: u64 = 100_000;
    let users = USERS.load(Ordering::Relaxed);
    let mut asked = 0;
    for index in (0..VECTORS).filter(|index| users >> index & 1 != 0) {
        if WAITING[index].lock().is_some() {
            asked |= 1 << index;
        }
    }
    if let Some(wire) = WIRES.lock().get_mut(number) {
        wire.is_muted = true;
        wire.asked = asked;
        wire.muted_at = timer::now();
        wire.apply(number);
        let now = timer::now();
        if now - wire.since > PERIOD {
            (wire.since, wire.count) = (now, 0);
        }
        wire.count += 1;
        wire.is_broken |= wire.count > MOST;
        HAS_MUTED.store(true, Ordering::Release);
    }
    HAS_SPOKEN.store(true, Ordering::Relaxed);
    super::INTERRUPTS.fetch_add(1, Ordering::Relaxed);
    for index in (0..VECTORS).filter(|index| asked >> index & 1 != 0) {
        if let Some(thread) = &*WAITING[index].lock() {
            sched::wake(thread);
        }
    }
}

/// Says that the device with this number was looked at. Listens again to wires where
/// that was the last one.
pub fn rearm(index: Option<usize>) {
    /// Somebody who has not looked after this time will not do so.
    const LONGEST: u64 = 10_000;
    if !HAS_MUTED.load(Ordering::Acquire) || USERS.load(Ordering::Relaxed) == 0 {
        return;
    }
    /// How long to leave a wire alone that nobody could calm.
    const PAUSE: u64 = 5_000_000;
    let mut broken = None;
    {
        let mut wires = WIRES.lock();
        HAS_MUTED.store(false, Ordering::Release);
        for (number, wire) in wires.iter_mut().enumerate().filter(|(_, wire)| wire.is_muted) {
            if wire.is_broken {
                if wire.count > 0 {
                    wire.count = 0;
                    broken = Some(wire.input);
                }
                // Perhaps somebody has calmed the device meanwhile.
                if timer::now() - wire.since < PAUSE {
                    HAS_MUTED.store(true, Ordering::Release);
                    continue;
                }
                wire.is_broken = false;
            }
            wire.asked &= !index.map_or(0, |index| 1 << index);
            if wire.asked != 0 && timer::now() - wire.muted_at < LONGEST {
                HAS_MUTED.store(true, Ordering::Release);
                continue;
            }
            wire.is_muted = false;
            wire.apply(number);
        }
    }
    if let Some(input) = broken {
        kwarn!("interrupts: nobody could calm line {input}, so it is ignored for a while");
        const SPEAKS: u32 = 1 << 19;
        for device in DEVICES.lock().iter().filter(|d| read_config(d, 0x04) & SPEAKS != 0) {
            kwarn!("interrupts: {} at {} speaks", device.kind(), device.address);
        }
    }
}
