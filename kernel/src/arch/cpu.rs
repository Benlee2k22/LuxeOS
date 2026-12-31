//! Processor identification and idling.

use core::arch::asm;
use core::arch::x86_64::__cpuid;

use crate::text::Line;

pub fn read_msr(register: u32) -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: the kernel only names registers that exist on every x86_64
    // processor, or that it has checked for. Reading them has no side effects.
    unsafe {
        asm!("rdmsr", in("ecx") register, out("eax") low, out("edx") high,
            options(nomem, nostack, preserves_flags));
    }
    u64::from(high) << 32 | u64::from(low)
}

/// # Safety
///
/// The value must be valid for the register and must not break memory safety.
pub unsafe fn write_msr(register: u32, value: u64) {
    // SAFETY: guaranteed by the caller.
    unsafe {
        asm!("wrmsr", in("ecx") register, in("eax") value as u32, in("edx") (value >> 32) as u32,
            options(nostack, preserves_flags));
    }
}

/// How many bits a physical address has.
pub fn physical_bits() -> u32 {
    const SIZES: u32 = 0x8000_0008;
    if __cpuid(0x8000_0000).eax < SIZES { 36 } else { (__cpuid(SIZES).eax & 0xff).min(52) }
}

/// Puts the current processor into the mode the kernel expects.
pub fn init() {
    // PAT entry 4 is write-combining, as the bootloader set it on the first
    // processor. All processors must agree on it.
    const PAT: u32 = 0x277;
    let pat = read_msr(PAT) & !(0xff << 32) | 1 << 32;

    let (mut cr0, mut cr4): (u64, u64);
    // SAFETY: reading control registers has no side effects.
    unsafe {
        asm!("mov {}, cr0", "mov {}, cr4", out(reg) cr0, out(reg) cr4,
            options(nomem, nostack, preserves_flags));
    }
    // Floating point on, without emulation and without traps for lazy saving.
    cr0 = cr0 & !(1 << 2 | 1 << 3) | 1 << 1 | 1 << 5;
    // FXSAVE and SSE exceptions on. Off: AVX, whose registers the kernel does
    // not save yet, and access to the FS and GS base from programs.
    cr4 = cr4 & !(1 << 18 | 1 << 16) | 1 << 9 | 1 << 10;
    if __cpuid(0).eax >= 7 {
        let features = __cpuid(7);
        // The kernel cannot run program code (SMEP), cannot touch program
        // memory by accident (SMAP), and programs cannot read the addresses of
        // kernel tables (UMIP).
        cr4 |= u64::from(features.ebx >> 7 & 1) << 20;
        cr4 |= u64::from(features.ebx >> 20 & 1) << 21;
        cr4 |= u64::from(features.ecx >> 2 & 1) << 11;
    }
    // SAFETY: every bit was checked or exists on all x86_64 processors. The
    // kernel never uses program addresses, so the protections change nothing
    // for it.
    unsafe {
        write_msr(PAT, pat);
        asm!("mov cr0, {}", "mov cr4, {}", in(reg) cr0, in(reg) cr4, options(nostack));
    }
}

/// A random number from the processor. `None` if it has no source of chance.
pub fn random() -> Option<u64> {
    const HAS_RANDOM: u32 = 1 << 30;
    if __cpuid(1).ecx & HAS_RANDOM == 0 {
        return None;
    }
    // It can run dry for a moment. Intel recommends ten tries.
    for _ in 0..10 {
        let (value, is_good): (u64, u8);
        // SAFETY: the instruction exists and only changes these registers.
        unsafe {
            asm!("rdrand {}", "setc {}", out(reg) value, out(reg_byte) is_good,
                options(nomem, nostack));
        }
        // Some processors have been seen to answer only ones after a fault.
        if is_good != 0 && value != u64::MAX {
            return Some(value);
        }
    }
    None
}

pub struct Cpu {
    vendor: [u8; 12],
    brand: [u8; 48],
    features: Line,
}

fn ascii(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    core::str::from_utf8(&bytes[..end]).unwrap_or("").trim()
}

pub fn identify() -> Cpu {
    let basic = __cpuid(0);
    let mut vendor = [0; 12];
    for (slot, register) in
        vendor.as_chunks_mut::<4>().0.iter_mut().zip([basic.ebx, basic.edx, basic.ecx])
    {
        slot.copy_from_slice(&register.to_le_bytes());
    }

    let mut brand = [0; 48];
    if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
        for (slot, leaf) in brand.as_chunks_mut::<16>().0.iter_mut().zip(0x8000_0002..) {
            let r = __cpuid(leaf);
            for (part, register) in
                slot.as_chunks_mut::<4>().0.iter_mut().zip([r.eax, r.ebx, r.ecx, r.edx])
            {
                part.copy_from_slice(&register.to_le_bytes());
            }
        }
    }

    let one = __cpuid(1);
    let seven = if basic.eax >= 7 { __cpuid(7).ebx } else { 0 };
    let mut features = Line::new();
    let mut separator = "";
    for (present, name) in [
        (one.ecx & 1 << 20 != 0, "SSE4.2"),
        (one.ecx & 1 << 28 != 0, "AVX"),
        (seven & 1 << 5 != 0, "AVX2"),
        (one.ecx & 1 << 25 != 0, "AES"),
        (one.ecx & 1 << 21 != 0, "x2APIC"),
        (seven & 1 << 20 != 0, "SMAP"),
    ] {
        if present {
            features.push(format_args!("{separator}{name}"));
            separator = ", ";
        }
    }
    if separator.is_empty() {
        features.push(format_args!("baseline features"));
    }

    Cpu { vendor, brand, features }
}

/// Names the virtual machine this runs in.
///
/// Some hide themselves from the processor's feature list. VirtualBox does so
/// for unknown systems, but the maker's name in its ACPI tables gives it away.
pub const REAL: &str = "No virtual machine detected";

pub fn platform(acpi_maker: Option<[u8; 6]>) -> &'static str {
    if acpi_maker == Some(*b"VBOX  ") {
        return "Virtual machine, VirtualBox";
    }
    const HYPERVISOR: u32 = 1 << 31;
    if __cpuid(1).ecx & HYPERVISOR == 0 {
        return REAL;
    }
    let r = __cpuid(0x4000_0000);
    let mut id = [0; 12];
    for (slot, register) in id.as_chunks_mut::<4>().0.iter_mut().zip([r.ebx, r.ecx, r.edx]) {
        slot.copy_from_slice(&register.to_le_bytes());
    }
    match &id {
        b"TCGTCGTCGTCG" => "Virtual machine, QEMU emulation",
        b"KVMKVMKVM\0\0\0" => "Virtual machine, KVM",
        b"Microsoft Hv" => "Virtual machine, Hyper-V",
        b"VMwareVMware" => "Virtual machine, VMware",
        b"VBoxVBoxVBox" => "Virtual machine, VirtualBox",
        _ => "Virtual machine",
    }
}

impl Cpu {
    pub fn vendor(&self) -> &str {
        match &self.vendor {
            b"GenuineIntel" => "Intel",
            b"AuthenticAMD" => "AMD",
            other => ascii(other),
        }
    }

    /// The marketing name, or the vendor if the processor has no name.
    pub fn name(&self) -> &str {
        match ascii(&self.brand) {
            "" => self.vendor(),
            name => name,
        }
    }

    pub fn features(&self) -> &str {
        &self.features
    }
}

/// Stops this processor in its low-power halt state for good.
pub fn halt_forever() -> ! {
    loop {
        // SAFETY: halting with interrupts disabled only stops this processor.
        // The loop covers wake-ups that cannot be masked.
        unsafe { asm!("cli", "hlt", options(nomem, nostack)) };
    }
}
