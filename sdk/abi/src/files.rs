#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    File = 0,
    Folder = 1,
    Console = 2,
    Pipe = 3,
    Program = 4,
    /// Shared memory.
    Memory = 5,
    /// Something that gives messages.
    Channel = 6,
}

/// Describes a file, a folder or something else that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// In bytes. 0 for everything but files and shared memory.
    pub size: u64,
    /// Seconds since the start of 1970, in local time. See [`crate::Date`].
    pub modified: u64,
    pub kind: Kind,
}

impl Info {
    pub fn is_folder(&self) -> bool {
        self.kind == Kind::Folder
    }

    pub const SIZE: usize = 24;

    /// The form in which the kernel hands it to programs.
    pub fn to_bytes(self) -> [u8; Self::SIZE] {
        let mut bytes = [0; Self::SIZE];
        bytes[..8].copy_from_slice(&self.size.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.modified.to_le_bytes());
        bytes[16] = self.kind as u8;
        bytes
    }

    pub fn from_bytes(bytes: &[u8; Self::SIZE]) -> Self {
        let (numbers, _) = bytes.as_chunks::<8>();
        let [size, modified, kind] = [0, 1, 2].map(|i: usize| u64::from_le_bytes(numbers[i]));
        let kind = match kind {
            0 => Kind::File,
            1 => Kind::Folder,
            2 => Kind::Console,
            3 => Kind::Pipe,
            4 => Kind::Program,
            5 => Kind::Memory,
            _ => Kind::Channel,
        };
        Self { size, modified, kind }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_survives_the_way_through_memory() {
        use Kind::*;
        for kind in [File, Folder, Console, Pipe, Program, Memory, Channel] {
            let info = Info { size: 1 << 40, modified: 77, kind };
            assert_eq!(Info::from_bytes(&info.to_bytes()), info);
        }
    }
}
