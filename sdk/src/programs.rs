//! Starting other programs and waiting for them.

use alloc::string::String;
use alloc::vec;

use luxe_abi::{self as abi, Error, LONGEST_ENDING, Start};

use crate::files::Handle;
use crate::streams::Stream;
use crate::{call, harmless};

/// How a program ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    Finished(i32),
    /// It broke a rule. The text says which.
    Crashed(String),
    Stopped,
}

/// A program that was started. It goes on if this is dropped.
pub struct Program(Handle);

impl Program {
    /// Starts the program in a file. The streams are its input, output and
    /// errors.
    pub fn start(
        path: &str,
        arguments: &str,
        streams: [Stream; 3],
        background: bool,
    ) -> Result<Self, Error> {
        let text = |text: &str| [text.as_ptr() as u64, text.len() as u64];
        let request = Start {
            path: text(path),
            arguments: text(arguments),
            streams: streams.map(Stream::number),
            options: if background { abi::START_IN_BACKGROUND } else { 0 },
        };
        let request = request.to_bytes();
        let number = harmless(abi::START, [request.as_ptr() as u64, 0, 0, 0])?;
        Ok(Self(Handle::from_number(number)))
    }

    pub(crate) fn handle(&self) -> &Handle {
        &self.0
    }

    /// The number that [`stop`] needs.
    pub fn number(&self) -> Result<u64, Error> {
        harmless(abi::NUMBER, [self.0.number(), 0, 0, 0])
    }

    pub fn is_over(&self) -> bool {
        crate::messages::is_ready(self)
    }

    /// Waits until the program has ended.
    pub fn wait(&self) -> Result<Ending, Error> {
        let mut bytes = vec![0; LONGEST_ENDING];
        let values = [self.0.number(), bytes.as_mut_ptr() as u64, bytes.len() as u64, 0];
        // SAFETY: the kernel only writes into the buffer.
        let length = unsafe { call(abi::WAIT, values) }? as usize;
        let &[kind, a, b, c, d, ref reason @ ..] = &bytes[..length] else {
            return Err(Error::BadValue);
        };
        Ok(match kind {
            abi::FINISHED => Ending::Finished(i32::from_le_bytes([a, b, c, d])),
            abi::CRASHED => Ending::Crashed(String::from_utf8_lossy(reason).into_owned()),
            _ => Ending::Stopped,
        })
    }
}

/// Ends a program by its number.
pub fn stop(number: u64) -> Result<(), Error> {
    harmless(abi::STOP, [number, 0, 0, 0]).map(|_| ())
}
