//! Sticks and drives: SCSI commands in small envelopes.

pub const COMMAND: usize = 31;
pub const STATUS: usize = 13;

/// A command and what goes with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    bytes: [u8; 10],
    length: u8,
    /// Bytes of data that follow, and their direction.
    pub data: u32,
    pub is_input: bool,
}

impl Command {
    const fn new(bytes: [u8; 10], length: u8, data: u32, is_input: bool) -> Self {
        Self { bytes, length, data, is_input }
    }

    pub const fn is_ready() -> Self {
        Self::new([0; 10], 6, 0, false)
    }

    /// Asks why the last command failed. That also clears the reason.
    pub const fn ask_why() -> Self {
        Self::new([0x03, 0, 0, 0, 18, 0, 0, 0, 0, 0], 6, 18, true)
    }

    pub const fn describe() -> Self {
        Self::new([0x12, 0, 0, 0, 36, 0, 0, 0, 0, 0], 6, 36, true)
    }

    pub const fn capacity() -> Self {
        Self::new([0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], 10, 8, true)
    }

    /// Returns once everything is safe.
    pub const fn flush() -> Self {
        Self::new([0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0], 10, 0, false)
    }

    /// Reads or writes sectors of 512 bytes.
    pub fn transfer(first: u32, sectors: u16, is_write: bool) -> Self {
        let [a, b, c, d] = first.to_be_bytes();
        let [high, low] = sectors.to_be_bytes();
        let code = if is_write { 0x2a } else { 0x28 };
        Self::new([code, 0, a, b, c, d, 0, high, low, 0], 10, u32::from(sectors) * 512, !is_write)
    }

    /// The envelope around the command.
    pub fn wrap(&self, tag: u32) -> [u8; COMMAND] {
        let mut all = [0; COMMAND];
        all[..4].copy_from_slice(b"USBC");
        all[4..8].copy_from_slice(&tag.to_le_bytes());
        all[8..12].copy_from_slice(&self.data.to_le_bytes());
        all[12] = if self.is_input { 0x80 } else { 0 };
        all[14] = self.length;
        all[15..25].copy_from_slice(&self.bytes);
        all
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The command did not work. `Command::ask_why` tells more.
    Failed,
    /// The device has lost its way and needs a reset.
    Confused,
}

/// Reads the answer to the command with this tag.
pub fn outcome(bytes: &[u8], tag: u32) -> Outcome {
    let Some(bytes) = bytes.first_chunk::<STATUS>() else { return Outcome::Confused };
    let is_answer = bytes.starts_with(b"USBS") && bytes[4..8] == tag.to_le_bytes();
    match bytes[12] {
        0 if is_answer => Outcome::Done,
        1 if is_answer => Outcome::Failed,
        _ => Outcome::Confused,
    }
}

/// Sectors of a drive, or why it cannot be used.
pub fn sectors(capacity: &[u8; 8]) -> Result<u64, &'static str> {
    let [a, b, c, d, e, f, g, h] = *capacity;
    let (last, size) = (u32::from_be_bytes([a, b, c, d]), u32::from_be_bytes([e, f, g, h]));
    match (last, size) {
        (_, size) if size != 512 => Err("its sectors do not have 512 bytes"),
        (u32::MAX, _) => Err("it is larger than 2 TB"),
        (last, _) => Ok(u64::from(last) + 1),
    }
}

/// Whether the answer to `Command::describe` is from a disk.
pub fn is_disk(description: &[u8]) -> bool {
    description.first().is_some_and(|kind| kind & 0x1f == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelopes_have_the_layout_of_the_standard() {
        let command = Command::transfer(0x0102_0304, 0x20, false);
        let bytes = command.wrap(9);
        assert_eq!(bytes[..15], *b"USBC\x09\0\0\0\0\x40\0\0\x80\0\x0a");
        assert_eq!(bytes[15..25], [0x28, 0, 1, 2, 3, 4, 0, 0, 0x20, 0]);
        assert_eq!(Command::transfer(0, 1, true).wrap(1)[12], 0);
    }

    #[test]
    fn answers_must_fit() {
        let mut answer = *b"USBS\x09\0\0\0\0\0\0\0\0";
        assert_eq!(outcome(&answer, 9), Outcome::Done);
        assert_eq!(outcome(&answer, 8), Outcome::Confused);
        assert_eq!(outcome(&answer[..12], 9), Outcome::Confused);
        answer[12] = 1;
        assert_eq!(outcome(&answer, 9), Outcome::Failed);
        answer[12] = 2;
        assert_eq!(outcome(&answer, 9), Outcome::Confused);
        assert_eq!(sectors(&[0, 0, 1, 0xff, 0, 0, 2, 0]), Ok(512));
        assert!(sectors(&[0, 0, 1, 0xff, 0, 0, 0x10, 0]).is_err());
        assert!(sectors(&[255, 255, 255, 255, 0, 0, 2, 0]).is_err());
    }
}
