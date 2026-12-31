//! Input and output of programs.

use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use luxe_abi::{self as abi, Error, Info, Kind};

use crate::files::Handle;
use crate::{call, exit, harmless};

/// Something to read from or write to, from its current place on.
#[derive(Clone, Copy)]
pub struct Stream(u64);

pub const INPUT: Stream = Stream(abi::INPUT);
pub const OUTPUT: Stream = Stream(abi::OUTPUT);
pub const ERRORS: Stream = Stream(abi::ERRORS);

impl Stream {
    pub(crate) fn number(self) -> u64 {
        self.0
    }

    /// Waits for bytes. Returns 0 at the end.
    pub fn read(self, into: &mut [u8]) -> Result<usize, Error> {
        let values = [self.0, abi::CONTINUE, into.as_mut_ptr() as u64, into.len() as u64];
        // SAFETY: the kernel only writes into the buffer.
        unsafe { call(abi::READ, values) }.map(|read| read as usize)
    }

    pub fn read_to_end(self) -> Result<Vec<u8>, Error> {
        let mut all = Vec::new();
        let mut piece = vec![0; 32 * 1024];
        loop {
            match self.read(&mut piece)? {
                0 => return Ok(all),
                read => all.extend_from_slice(&piece[..read]),
            }
        }
    }

    pub fn write(self, from: &[u8]) -> Result<(), Error> {
        let mut rest = from;
        while !rest.is_empty() {
            let values = [self.0, abi::CONTINUE, rest.as_ptr() as u64, rest.len() as u64];
            rest = &rest[harmless(abi::WRITE, values)? as usize..];
        }
        Ok(())
    }

    pub fn kind(self) -> Kind {
        let mut bytes = [0; Info::SIZE];
        // SAFETY: the kernel only writes an `Info` into the buffer.
        let result = unsafe { call(abi::INFO, [self.0, bytes.as_mut_ptr() as u64, 0, 0]) };
        result.map_or(Kind::Pipe, |_| Info::from_bytes(&bytes).kind)
    }

    /// Whether `read` returns without waiting. Only pipes know that.
    pub fn is_ready(self) -> bool {
        crate::messages::is_ready(&self)
    }

    pub fn is_console(self) -> bool {
        self.kind() == Kind::Console
    }
}

/// Collects text and writes it in large pieces.
///
/// If nobody reads the output any more, the program ends quietly.
pub struct Writer {
    stream: Stream,
    bytes: Vec<u8>,
}

impl Writer {
    pub fn new(stream: Stream) -> Self {
        Self { stream, bytes: Vec::new() }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        if self.bytes.len() >= 16 * 1024 {
            self.flush();
        }
    }

    pub fn flush(&mut self) {
        match self.stream.write(&self.bytes) {
            Ok(()) => {}
            Err(Error::Closed) => exit(0),
            Err(e) => {
                let _ = ERRORS.write(alloc::format!("Cannot write the output: {e}\n").as_bytes());
                exit(1)
            }
        }
        self.bytes.clear();
    }
}

impl fmt::Write for Writer {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push(text.as_bytes());
        Ok(())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if !self.bytes.is_empty() {
            self.flush();
        }
    }
}

#[doc(hidden)]
pub fn print_line(stream: Stream, text: fmt::Arguments) {
    let mut writer = Writer::new(stream);
    let _ = fmt::write(&mut writer, text);
    writer.push(b"\n");
}

/// Creates a pipe: what is written to the second end can be read from the first.
pub fn pipe() -> Result<(Handle, Handle), Error> {
    let mut numbers = [0u64; 2];
    // SAFETY: the kernel only writes two numbers.
    unsafe { call(abi::PIPE, [numbers.as_mut_ptr() as u64, 0, 0, 0]) }?;
    let [reader, writer] = numbers.map(Handle::from_number);
    Ok((reader, writer))
}

impl Handle {
    /// The stream behind this handle. Works as long as the handle is open.
    pub fn stream(&self) -> Stream {
        Stream(self.number())
    }
}
