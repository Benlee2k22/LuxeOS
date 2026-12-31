/// The network card at this moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardState {
    /// The address that the card has from its maker.
    pub address: [u8; 6],
    /// Whether a cable is plugged in.
    pub connected: bool,
    /// Bytes since the start.
    pub received: u64,
    pub sent: u64,
}

impl CardState {
    pub const SIZE: usize = 24;

    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let mut bytes = [0; Self::SIZE];
        bytes[..6].copy_from_slice(&self.address);
        bytes[6] = self.connected.into();
        bytes[8..16].copy_from_slice(&self.received.to_le_bytes());
        bytes[16..].copy_from_slice(&self.sent.to_le_bytes());
        bytes
    }

    pub fn from_bytes(bytes: &[u8; Self::SIZE]) -> Self {
        let number = |at: usize| u64::from_le_bytes(core::array::from_fn(|i| bytes[at + i]));
        Self {
            address: core::array::from_fn(|index| bytes[index]),
            connected: bytes[6] != 0,
            received: number(8),
            sent: number(16),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_survive_the_way_to_a_program() {
        let state =
            CardState { address: [1, 2, 3, 4, 5, 6], connected: true, received: 1 << 40, sent: 7 };
        assert_eq!(CardState::from_bytes(&state.to_bytes()), state);
    }
}
