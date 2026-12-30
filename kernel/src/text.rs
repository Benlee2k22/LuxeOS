use core::fmt::{self, Write};
use core::ops::Deref;

/// A short piece of text on the stack. Text that does not fit is cut off.
pub struct Line {
    bytes: [u8; 160],
    len: usize,
}

impl Line {
    pub const fn new() -> Self {
        Self { bytes: [0; 160], len: 0 }
    }

    pub fn push(&mut self, arguments: fmt::Arguments) {
        // The only possible error is a full line, which is cut off on purpose.
        let _ = self.write_fmt(arguments);
    }
}

impl Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for c in text.chars() {
            let end = self.len + c.len_utf8();
            let slot = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
            c.encode_utf8(slot);
            self.len = end;
        }
        Ok(())
    }
}

impl Deref for Line {
    type Target = str;
    fn deref(&self) -> &str {
        // Only whole characters are ever stored, so this always succeeds.
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}
