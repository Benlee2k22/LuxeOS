/// What the kernel needs to start a program. Texts are address and length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Start {
    pub path: [u64; 2],
    /// Everything that follows the name.
    pub arguments: [u64; 2],
    /// Handles that become its input, output and errors.
    pub streams: [u64; 3],
    /// A sum of `START_` values.
    pub options: u64,
}

impl Start {
    pub const SIZE: usize = 64;

    /// The form in which programs hand it to the kernel.
    pub fn to_bytes(self) -> [u8; Self::SIZE] {
        let ([a, b], [c, d], [e, f, g]) = (self.path, self.arguments, self.streams);
        let mut bytes = [0; Self::SIZE];
        let numbers = [a, b, c, d, e, f, g, self.options];
        for (slot, number) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(numbers) {
            *slot = number.to_le_bytes();
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8; Self::SIZE]) -> Self {
        let number = |index: usize| u64::from_le_bytes(bytes.as_chunks().0[index]);
        Self {
            path: [number(0), number(1)],
            arguments: [number(2), number(3)],
            streams: [number(4), number(5), number(6)],
            options: number(7),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_survive_the_way_through_memory() {
        let start = Start { path: [1, 2], arguments: [3, 4], streams: [5, 6, 7], options: 8 };
        assert_eq!(Start::from_bytes(&start.to_bytes()), start);
    }
}
