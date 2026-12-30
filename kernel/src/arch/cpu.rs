//! Processor identification and idling.

use core::arch::asm;
use core::arch::x86_64::__cpuid;

use crate::text::Line;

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
pub fn platform(acpi_maker: Option<[u8; 6]>) -> &'static str {
    if acpi_maker == Some(*b"VBOX  ") {
        return "Virtual machine, VirtualBox";
    }
    const HYPERVISOR: u32 = 1 << 31;
    if __cpuid(1).ecx & HYPERVISOR == 0 {
        return "No virtual machine detected";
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
