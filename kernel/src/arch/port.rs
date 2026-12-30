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
