//! The temperature that the processor itself measures.
//!
//! Only on real computers: virtual machines have no such sensor, and some of them
//! stop at registers they do not know.

use core::arch::x86_64::__cpuid;
use core::sync::atomic::{AtomicBool, Ordering};

use luxe_pci::{Address, ConfigSpace};

use super::cpu;
use super::pci::PciPorts;
use crate::sync::SpinLock;

static IS_REAL: AtomicBool = AtomicBool::new(false);

/// `is_real`: this is certainly no virtual machine.
pub fn init(is_real: bool) {
    IS_REAL.store(is_real, Ordering::Relaxed);
}

/// In degrees Celsius. `None` if there is no sensor that the kernel knows.
pub fn read() -> Option<i32> {
    if !IS_REAL.load(Ordering::Relaxed) {
        return None;
    }
    let basic = __cpuid(0);
    let degrees = match (basic.ebx, basic.edx, basic.ecx) {
        (0x756e_6547, 0x4965_6e69, 0x6c65_746e) if basic.eax >= 6 => intel(),
        (0x6874_7541, 0x6974_6e65, 0x444d_4163) => amd(),
        _ => None,
    };
    degrees.filter(|degrees| (1..150).contains(degrees))
}

/// Intel's processors tell how far they are from their limit.
fn intel() -> Option<i32> {
    const LIMIT: u32 = 0x1a2;
    const CORE: u32 = 0x19c;
    const WHOLE: u32 = 0x1b1;
    const IS_VALID: u64 = 1 << 31;
    let features = __cpuid(6).eax;
    let (has_core, has_whole) = (features & 1 != 0, features & 1 << 6 != 0);
    // Only with the second sensor is it certain that the limit can be read.
    if !has_core || !has_whole {
        return None;
    }
    let limit = (cpu::read_msr(LIMIT) >> 16 & 0xff) as i32;
    let state = [WHOLE, CORE].map(cpu::read_msr).into_iter().find(|v| v & IS_VALID != 0);
    let state = state.unwrap_or_else(|| cpu::read_msr(WHOLE));
    Some(limit - (state >> 16 & 0x7f) as i32)
}

/// AMD's processors since the first Ryzen show a register behind the first PCI device.
fn amd() -> Option<i32> {
    const PLACE: u8 = 0x60;
    const VALUE: u8 = 0x64;
    const SENSOR: u32 = 0x0005_9800;
    /// The value starts at -49 degrees.
    const IS_SHIFTED: u32 = 1 << 19;
    const IS_SHIFTED_TOO: u32 = 0b11 << 16;
    static LOCK: SpinLock<()> = SpinLock::new(());
    let family = {
        let id = __cpuid(1).eax;
        (id >> 8 & 0xf) + (id >> 20 & 0xff)
    };
    let bridge = Address { bus: 0, device: 0, function: 0 };
    if !matches!(family, 0x17 | 0x19 | 0x1a) || PciPorts.read(bridge, 0) & 0xffff != 0x1022 {
        return None;
    }
    let _guard = LOCK.lock();
    PciPorts.write(bridge, PLACE, SENSOR);
    let value = PciPorts.read(bridge, VALUE);
    let shift = value & IS_SHIFTED != 0 || value & IS_SHIFTED_TOO == IS_SHIFTED_TOO;
    Some((value >> 21) as i32 / 8 - if shift { 49 } else { 0 })
}
