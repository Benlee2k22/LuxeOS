//! Shared memory, messages between programs, and the screen.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_abi::{self as abi, Error, Info, InputEvent, LONGEST_MESSAGE, NO_HANDLE, Screen};

use crate::files::Handle;
use crate::programs::Program;
use crate::streams::Stream;
use crate::{call, harmless};

/// Pixels in memory that other programs can see as well.
///
/// They may change at any time, so there are no references to them, only copies.
pub struct SharedPixels {
    handle: Handle,
    address: *mut u32,
    pixels: usize,
}

impl SharedPixels {
    pub fn new(pixels: usize) -> Result<Self, Error> {
        let bytes = pixels.checked_mul(4).ok_or(Error::TooLarge)?;
        let number = harmless(abi::SHARE, [bytes as u64, 0, 0, 0])?;
        Self::open(Handle::from_number(number))
    }

    /// Opens shared memory that came with a message.
    pub fn open(handle: Handle) -> Result<Self, Error> {
        let mut info = [0; Info::SIZE];
        let number = handle.number();
        // SAFETY: the kernel only writes an `Info` into the buffer.
        unsafe { call(abi::INFO, [number, info.as_mut_ptr() as u64, 0, 0]) }?;
        let address = harmless(abi::MAP_SHARED, [number, 0, 0, 0])? as *mut u32;
        Ok(Self { handle, address, pixels: Info::from_bytes(&info).size as usize / 4 })
    }

    /// Shares a text instead, four bytes per pixel.
    pub fn from_text(text: &str) -> Result<Self, Error> {
        let mut words = Vec::with_capacity(text.len().div_ceil(4));
        for bytes in text.as_bytes().chunks(4) {
            let mut word = [0; 4];
            word[..bytes.len()].copy_from_slice(bytes);
            words.push(u32::from_le_bytes(word));
        }
        let shared = Self::new(words.len().max(1))?;
        shared.copy_in(0, &words);
        Ok(shared)
    }

    /// Reads a text of this many bytes. Returns `None` if it is not one.
    pub fn text(&self, bytes: usize) -> Option<String> {
        let mut words = vec![0; bytes.div_ceil(4)];
        if words.len() > self.pixels {
            return None;
        }
        self.copy_out(0, &mut words);
        let mut all: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        all.truncate(bytes);
        String::from_utf8(all).ok()
    }

    /// How many pixels there is room for.
    pub fn len(&self) -> usize {
        self.pixels
    }

    pub fn is_empty(&self) -> bool {
        self.pixels == 0
    }

    pub fn copy_in(&self, start: usize, from: &[u32]) {
        assert!(start <= self.pixels && from.len() <= self.pixels - start, "outside of memory");
        // SAFETY: the range was checked and stays mapped as long as `self`
        // exists. Only copies are made, and every bit pattern is a pixel, so
        // changes by others at the same time can only mix up the picture.
        unsafe { self.address.add(start).copy_from(from.as_ptr(), from.len()) };
    }

    pub fn copy_out(&self, start: usize, into: &mut [u32]) {
        assert!(start <= self.pixels && into.len() <= self.pixels - start, "outside of memory");
        // SAFETY: as in `copy_in`.
        unsafe { self.address.add(start).copy_to(into.as_mut_ptr(), into.len()) };
    }
}

impl Drop for SharedPixels {
    fn drop(&mut self) {
        // SAFETY: nothing outside of this type knows the address.
        let _ = unsafe { call(abi::UNMAP, [self.address as u64, 0, 0, 0]) };
    }
}

/// A service that other programs can connect to.
pub struct Listener(Handle);

impl Listener {
    pub fn new(name: &str) -> Result<Self, Error> {
        let number = harmless(abi::SERVE, [name.as_ptr() as u64, name.len() as u64, 0, 0])?;
        Ok(Self(Handle::from_number(number)))
    }

    /// Accepts the next connection, if there is one.
    pub fn accept(&self) -> Result<Channel, Error> {
        let number = harmless(abi::ACCEPT, [self.0.number(), 0, 0, 0])?;
        Ok(Channel(Handle::from_number(number)))
    }
}

/// Carries messages to and from another program.
pub struct Channel(Handle);

impl Channel {
    pub fn connect(service: &str) -> Result<Self, Error> {
        let values = [service.as_ptr() as u64, service.len() as u64, 0, 0];
        Ok(Self(Handle::from_number(harmless(abi::CONNECT, values)?)))
    }

    /// Never waits. `Error::NotReady` means that the other side has too much to
    /// do.
    pub fn send(&self, message: &[u8], shared: Option<&SharedPixels>) -> Result<(), Error> {
        let shared = shared.map_or(NO_HANDLE, |shared| shared.handle.number());
        let values = [self.0.number(), message.as_ptr() as u64, message.len() as u64, shared];
        harmless(abi::SEND, values).map(|_| ())
    }

    /// Takes the next message and the shared memory that came with it.
    pub fn receive(&self) -> Result<(Vec<u8>, Option<Handle>), Error> {
        let mut bytes = vec![0; LONGEST_MESSAGE];
        let mut shared = NO_HANDLE;
        let place = &raw mut shared as u64;
        let values = [self.0.number(), bytes.as_mut_ptr() as u64, bytes.len() as u64, place];
        // SAFETY: the kernel only writes into the buffer and the number.
        let length = unsafe { call(abi::RECEIVE, values) }? as usize;
        bytes.truncate(length);
        Ok((bytes, (shared != NO_HANDLE).then(|| Handle::from_number(shared))))
    }
}

/// The whole screen, with mouse and keyboard. The console returns when this is
/// dropped.
pub struct OwnScreen {
    handle: Handle,
    pub info: Screen,
}

impl OwnScreen {
    pub fn take() -> Result<Self, Error> {
        let mut bytes = [0; Screen::SIZE];
        // SAFETY: the kernel only writes a `Screen` into the buffer.
        let number = unsafe { call(abi::TAKE_SCREEN, [bytes.as_mut_ptr() as u64, 0, 0, 0]) }?;
        Ok(Self { handle: Handle::from_number(number), info: Screen::from_bytes(&bytes) })
    }

    /// Changes the size. `info` tells what it is afterwards.
    pub fn set_size(&mut self, width: u32, height: u32) -> Result<(), Error> {
        let mut bytes = [0; Screen::SIZE];
        let size = [width.into(), height.into()];
        let values = [self.handle.number(), size[0], size[1], bytes.as_mut_ptr() as u64];
        // SAFETY: the kernel only writes a `Screen` into the buffer. The memory of
        // the screen goes away, but only `show` uses it, with the new address.
        let result = unsafe { call(abi::SET_SCREEN, values) };
        if result.is_err() {
            // Without memory, nothing may be drawn.
            (self.info.width, self.info.height) = (0, 0);
        }
        result?;
        self.info = Screen::from_bytes(&bytes);
        Ok(())
    }

    /// Shows pixels in one row, from `x` on. The format is `0x00RRGGBB`.
    pub fn show(&self, x: usize, y: usize, pixels: &[u32]) {
        let (width, height) = (self.info.width as usize, self.info.height as usize);
        assert!(x <= width && pixels.len() <= width - x && y < height, "outside of the screen");
        let start = y * self.info.stride as usize + x;
        // SAFETY: the range was checked, and the kernel mapped the whole screen
        // for as long as the handle is open.
        let row = unsafe { (self.info.address as *mut u32).add(start) };
        if self.info.red_first {
            for (index, pixel) in pixels.iter().enumerate() {
                // SAFETY: as above.
                unsafe { row.add(index).write_volatile(pixel.swap_bytes() >> 8) };
            }
        } else {
            // SAFETY: as above.
            unsafe { row.copy_from(pixels.as_ptr(), pixels.len()) };
        }
    }

    /// The next thing that the person did, if there is one.
    pub fn next_event(&self) -> Result<InputEvent, Error> {
        let mut bytes = [0; InputEvent::SIZE];
        let values = [self.handle.number(), bytes.as_mut_ptr() as u64, bytes.len() as u64, 0];
        // SAFETY: the kernel only writes into the buffer.
        unsafe { call(abi::RECEIVE, values) }?;
        InputEvent::from_bytes(&bytes).ok_or(Error::BadValue)
    }
}

/// Something that `wait_any` can wait for.
pub trait Source {
    #[doc(hidden)]
    fn number(&self) -> u64;
}

impl Source for Listener {
    fn number(&self) -> u64 {
        self.0.number()
    }
}
impl Source for Channel {
    fn number(&self) -> u64 {
        self.0.number()
    }
}
/// The end of a pipe to read from, or a program whose end matters.
impl Source for Handle {
    fn number(&self) -> u64 {
        Handle::number(self)
    }
}
impl Source for Stream {
    fn number(&self) -> u64 {
        Stream::number(*self)
    }
}
impl Source for Program {
    fn number(&self) -> u64 {
        self.handle().number()
    }
}
impl Source for OwnScreen {
    fn number(&self) -> u64 {
        self.handle.number()
    }
}

/// Whether a source has something right now. For the end of a pipe that means
/// bytes or the end of all, for a program that it is over.
pub fn is_ready(source: &dyn Source) -> bool {
    let number = source.number();
    // A time in the past, so this never waits.
    harmless(abi::WAIT_ANY, [&raw const number as u64, 1, 0, 0]).is_ok()
}

/// Waits until one of the sources has something, or until [`crate::time`]
/// reaches `until`.
pub fn wait_any(sources: &[&dyn Source], until: Option<u64>) -> Result<(), Error> {
    let numbers: Vec<u64> = sources.iter().map(|source| source.number()).collect();
    let until = until.unwrap_or(abi::FOREVER);
    let values = [numbers.as_ptr() as u64, numbers.len() as u64, until, 0];
    match harmless(abi::WAIT_ANY, values) {
        Ok(_) | Err(Error::NotReady) => Ok(()),
        Err(e) => Err(e),
    }
}
