//! Connects the network card with the TCP/IP library.

use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::time::Instant;

pub const LONGEST_FRAME: usize = 1514;

/// Sends and receives Ethernet frames. Never waits.
pub trait Card {
    fn receive(&mut self, into: &mut [u8; LONGEST_FRAME]) -> Option<usize>;
    /// A frame that cannot be sent is lost. TCP sends it again.
    fn send(&mut self, frame: &[u8]);
}

pub(crate) struct Frames<'a, C>(pub &'a mut C);

pub(crate) struct Incoming {
    frame: [u8; LONGEST_FRAME],
    length: usize,
}

pub(crate) struct Outgoing<'a, C>(&'a mut C);

impl<C: Card> Device for Frames<'_, C> {
    type RxToken<'b>
        = Incoming
    where
        Self: 'b;
    type TxToken<'b>
        = Outgoing<'b, C>
    where
        Self: 'b;

    fn receive(&mut self, _now: Instant) -> Option<(Incoming, Outgoing<'_, C>)> {
        let mut frame = [0; LONGEST_FRAME];
        let length = self.0.receive(&mut frame)?;
        Some((Incoming { frame, length: length.min(LONGEST_FRAME) }, Outgoing(self.0)))
    }

    fn transmit(&mut self, _now: Instant) -> Option<Outgoing<'_, C>> {
        Some(Outgoing(self.0))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabilities = DeviceCapabilities::default();
        capabilities.medium = Medium::Ethernet;
        capabilities.max_transmission_unit = LONGEST_FRAME;
        capabilities
    }
}

impl RxToken for Incoming {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, action: F) -> R {
        action(&self.frame[..self.length])
    }
}

impl<C: Card> TxToken for Outgoing<'_, C> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, length: usize, action: F) -> R {
        let mut frame = [0; LONGEST_FRAME];
        let result = action(&mut frame[..length]);
        self.0.send(&frame[..length]);
        result
    }
}
