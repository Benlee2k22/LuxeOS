use core::arch::asm;

/// One 8-bit x86 I/O port.
#[derive(Clone, Copy)]
pub struct Port(u16);

impl Port {
    /// # Safety
    ///
    /// Reading or writing this port must not break memory safety, and no other
    /// code may depend on the device behind it at the same time.
    pub const unsafe fn new(address: u16) -> Self {
        Self(address)
    }

    pub fn read(self) -> u8 {
        let value;
        // SAFETY: the kernel runs in ring 0, and `new` requires a harmless port.
        unsafe {
            asm!("in al, dx", in("dx") self.0, out("al") value,
                options(nomem, nostack, preserves_flags));
        }
        value
    }

    pub fn write(self, value: u8) {
        // SAFETY: as in `read`.
        unsafe {
            asm!("out dx, al", in("dx") self.0, in("al") value,
                options(nomem, nostack, preserves_flags));
        }
    }
}

/// Reads a 16-bit port, which must be one of the power management ports.
pub fn read_16(address: u16) -> u16 {
    let value;
    // SAFETY: the kernel runs in ring 0. Reading these ports has no side
    // effects.
    unsafe {
        asm!("in ax, dx", in("dx") address, out("ax") value,
            options(nomem, nostack, preserves_flags));
    }
    value
}

/// Writes to a 16-bit port.
///
/// # Safety
///
/// Writing this value must not break memory safety.
pub unsafe fn write_16(address: u16, value: u16) {
    // SAFETY: guaranteed by the caller.
    unsafe {
        asm!("out dx, ax", in("dx") address, in("ax") value,
            options(nomem, nostack, preserves_flags));
    }
}

/// Reads a 32-bit port, which must be one without side effects.
pub fn read_32(address: u16) -> u32 {
    let value;
    // SAFETY: the kernel runs in ring 0, and the caller names a harmless port.
    unsafe {
        asm!("in eax, dx", in("dx") address, out("eax") value,
            options(nomem, nostack, preserves_flags));
    }
    value
}

/// Writes to a 32-bit port.
///
/// # Safety
///
/// Writing this value must not break memory safety. If it makes a device use
/// memory, that memory must be there for it.
pub unsafe fn write_32(address: u16, value: u32) {
    // SAFETY: guaranteed by the caller. The device may change memory, which the
    // options do not rule out.
    unsafe {
        asm!("out dx, eax", in("dx") address, in("eax") value, options(nostack, preserves_flags));
    }
}

/// Writes a 32-bit PCI configuration register.
///
/// # Safety
///
/// Changing the settings of a device must not break memory safety. The caller
/// must hold a lock, because this takes two steps.
pub unsafe fn write_pci(selector: u32, value: u32) {
    // SAFETY: guaranteed by the caller.
    unsafe {
        asm!(
            "out dx, eax",
            "mov dx, 0xcfc",
            "mov eax, {value:e}",
            "out dx, eax",
            value = in(reg) value,
            inout("dx") 0xcf8u16 => _,
            inout("eax") selector => _,
            options(nomem, nostack, preserves_flags)
        );
    }
}

/// Reads a 32-bit PCI configuration register through ports 0xCF8 and 0xCFC.
///
/// The caller must hold a lock, because this takes two steps.
pub fn read_pci(selector: u32) -> u32 {
    let value;
    // SAFETY: the kernel runs in ring 0. Reading configuration registers of
    // the standard header has no side effects.
    unsafe {
        asm!(
            "out dx, eax",
            "mov dx, 0xcfc",
            "in eax, dx",
            inout("dx") 0xcf8u16 => _,
            inout("eax") selector => value,
            options(nomem, nostack, preserves_flags)
        );
    }
    value
}
