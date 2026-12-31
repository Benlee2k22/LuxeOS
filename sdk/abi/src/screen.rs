/// The screen memory of a program that has taken the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Address of the first pixel. Reading from there is very slow.
    pub address: u64,
    pub width: u32,
    pub height: u32,
    /// Pixels from one row to the next.
    pub stride: u32,
    /// The lowest byte of a pixel is red, not blue.
    pub red_first: bool,
    /// 2 on screens with very small pixels, otherwise 1.
    pub scale: u32,
}

impl Screen {
    pub const SIZE: usize = 32;

    pub fn to_bytes(self) -> [u8; Self::SIZE] {
        let mut bytes = [0; Self::SIZE];
        bytes[..8].copy_from_slice(&self.address.to_le_bytes());
        let numbers = [self.width, self.height, self.stride, self.red_first.into(), self.scale];
        for (slot, number) in bytes[8..].as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
            *slot = number.to_le_bytes();
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8; Self::SIZE]) -> Self {
        let number = |index: usize| u32::from_le_bytes(bytes.as_chunks().0[index]);
        Self {
            address: u64::from(number(0)) | u64::from(number(1)) << 32,
            width: number(2),
            height: number(3),
            stride: number(4),
            red_first: number(5) != 0,
            scale: number(6),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_survive_the_way_through_memory() {
        let address = 0x1000_2000_3000;
        let screen = Screen { address, width: 1, height: 2, stride: 3, red_first: true, scale: 2 };
        assert_eq!(Screen::from_bytes(&screen.to_bytes()), screen);
    }
}
