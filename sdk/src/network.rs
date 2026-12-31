//! The network card itself. Only one program at a time can use it, and that is
//! the network service. Others talk to that service.

use luxe_abi::{self as abi, CardState, Error, LONGEST_FRAME};

use crate::files::Handle;
use crate::messages::Source;
use crate::{call, harmless};

pub struct Card(Handle);

impl Card {
    pub fn take() -> Result<Self, Error> {
        harmless(abi::TAKE_NETWORK, [0; 4]).map(|number| Self(Handle::from_number(number)))
    }

    pub fn state(&self) -> Result<CardState, Error> {
        let mut bytes = [0; CardState::SIZE];
        // SAFETY: the kernel only writes a `CardState` into the buffer.
        unsafe { call(abi::NETWORK_STATE, [self.0.number(), bytes.as_mut_ptr() as u64, 0, 0]) }?;
        Ok(CardState::from_bytes(&bytes))
    }

    /// Takes the next frame, if there is one, and returns its length.
    pub fn receive(&self, into: &mut [u8; LONGEST_FRAME]) -> Result<usize, Error> {
        let values = [self.0.number(), into.as_mut_ptr() as u64, into.len() as u64, 0];
        // SAFETY: the kernel only writes into the buffer.
        unsafe { call(abi::RECEIVE, values) }.map(|length| length as usize)
    }

    pub fn send(&self, frame: &[u8]) -> Result<(), Error> {
        let values = [self.0.number(), frame.as_ptr() as u64, frame.len() as u64, abi::NO_HANDLE];
        harmless(abi::SEND, values).map(|_| ())
    }
}

impl Source for Card {
    fn number(&self) -> u64 {
        self.0.number()
    }
}
