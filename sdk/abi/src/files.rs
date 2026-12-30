/// Describes a file or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// In bytes. 0 for folders.
    pub size: u64,
    /// Seconds since the start of 1970, in local time. See [`crate::Date`].
    pub modified: u64,
    pub folder: bool,
}

impl Info {
    pub const SIZE: usize = 24;

    /// The form in which the kernel hands it to programs.
    pub fn to_bytes(self) -> [u8; Self::SIZE] {
        let mut bytes = [0; Self::SIZE];
        bytes[..8].copy_from_slice(&self.size.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.modified.to_le_bytes());
        bytes[16] = self.folder.into();
        bytes
    }

    pub fn from_bytes(bytes: &[u8; Self::SIZE]) -> Self {
        let (numbers, _) = bytes.as_chunks::<8>();
        let [size, modified, kind] = [0, 1, 2].map(|i: usize| u64::from_le_bytes(numbers[i]));
        Self { size, modified, folder: kind != 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_survives_the_way_through_memory() {
        let info = Info { size: 1 << 40, modified: 77, folder: true };
        assert_eq!(Info::from_bytes(&info.to_bytes()), info);
    }
}
