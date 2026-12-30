//! Files and folders.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_abi::{self as abi, Error, Info, LONGEST_ITEM};

use crate::{call, harmless};

/// Something that is open. Closes when it is dropped.
pub struct Handle(u64);

impl Handle {
    pub(crate) fn from_number(number: u64) -> Self {
        Self(number)
    }

    pub(crate) fn number(&self) -> u64 {
        self.0
    }

    fn open(path: &str, options: u64) -> Result<Self, Error> {
        harmless(abi::OPEN, [path.as_ptr() as u64, path.len() as u64, options, 0]).map(Self)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = harmless(abi::CLOSE, [self.0, 0, 0, 0]);
    }
}

pub struct File(Handle);

impl File {
    /// Opens a file for reading.
    pub fn open(path: &str) -> Result<Self, Error> {
        Handle::open(path, 0).map(Self)
    }

    /// Opens a file for reading and writing, and creates it if it is missing.
    /// Old contents stay. [`File::set_size`] removes them.
    pub fn change(path: &str) -> Result<Self, Error> {
        Handle::open(path, abi::OPEN_WRITE | abi::OPEN_CREATE).map(Self)
    }

    /// Opens a file for writing at its end, and creates it if it is missing.
    pub fn append(path: &str) -> Result<Self, Error> {
        let options = abi::OPEN_WRITE | abi::OPEN_CREATE | abi::OPEN_AT_END;
        Handle::open(path, options).map(Self)
    }

    /// The handle, to use the file as a stream.
    pub fn handle(&self) -> &Handle {
        &self.0
    }

    /// Fills `into` from a place in the file. Returns fewer bytes than that only
    /// at the end of the file.
    pub fn read(&self, offset: u64, into: &mut [u8]) -> Result<usize, Error> {
        let mut done = 0;
        while done < into.len() {
            let rest = &mut into[done..];
            let values =
                [self.0.0, offset + done as u64, rest.as_mut_ptr() as u64, rest.len() as u64];
            // SAFETY: the kernel only writes into the rest of the buffer.
            match unsafe { call(abi::READ, values) }? {
                0 => break,
                read => done += read as usize,
            }
        }
        Ok(done)
    }

    pub fn write(&self, offset: u64, from: &[u8]) -> Result<(), Error> {
        let mut done = 0;
        while done < from.len() {
            let rest = &from[done..];
            let values = [self.0.0, offset + done as u64, rest.as_ptr() as u64, rest.len() as u64];
            done += harmless(abi::WRITE, values)? as usize;
        }
        Ok(())
    }

    /// Cuts the file, or makes it longer with zeros.
    pub fn set_size(&self, size: u64) -> Result<(), Error> {
        harmless(abi::SET_SIZE, [self.0.0, size, 0, 0]).map(|_| ())
    }

    pub fn info(&self) -> Result<Info, Error> {
        let mut bytes = [0; Info::SIZE];
        // SAFETY: the kernel only writes an `Info` into the buffer.
        unsafe { call(abi::INFO, [self.0.0, bytes.as_mut_ptr() as u64, 0, 0]) }?;
        Ok(Info::from_bytes(&bytes))
    }

    /// Closes the file. Once this succeeds, all changes are safe on the disk.
    /// Without this call the file closes by itself, but errors stay unseen.
    pub fn close(self) -> Result<(), Error> {
        let number = self.0.0;
        core::mem::forget(self);
        harmless(abi::CLOSE, [number, 0, 0, 0]).map(|_| ())
    }
}

/// Lists a folder: names and descriptions.
pub fn list(path: &str) -> Result<Vec<(String, Info)>, Error> {
    let handle = Handle::open(path, 0)?;
    let mut items = Vec::new();
    let mut buffer = vec![0; LONGEST_ITEM];
    loop {
        let values =
            [handle.0, items.len() as u64, buffer.as_mut_ptr() as u64, buffer.len() as u64];
        // SAFETY: the kernel only writes into the buffer.
        let length = unsafe { call(abi::LIST, values) }? as usize;
        let Some((info, name)) = buffer[..length].split_first_chunk() else { return Ok(items) };
        items.push((String::from_utf8_lossy(name).into_owned(), Info::from_bytes(info)));
    }
}

/// Describes what is at a path.
pub fn info(path: &str) -> Result<Info, Error> {
    File::open(path)?.info()
}

/// Reads a whole file.
pub fn read(path: &str) -> Result<Vec<u8>, Error> {
    let file = File::open(path)?;
    let info = file.info()?;
    if info.is_folder() {
        return Err(Error::WrongKind);
    }
    let mut bytes = vec![0; usize::try_from(info.size).map_err(|_| Error::TooLarge)?];
    let length = file.read(0, &mut bytes)?;
    bytes.truncate(length);
    Ok(bytes)
}

/// The folder where paths without a `/` at the start begin.
pub fn current_folder() -> Result<String, Error> {
    let mut bytes = vec![0; abi::LONGEST_PATH];
    // SAFETY: the kernel only writes into the buffer.
    let length =
        unsafe { call(abi::FOLDER, [bytes.as_mut_ptr() as u64, bytes.len() as u64, 0, 0]) }?;
    bytes.truncate(length as usize);
    String::from_utf8(bytes).map_err(|_| Error::BadName)
}

pub fn set_current_folder(path: &str) -> Result<(), Error> {
    harmless(abi::SET_FOLDER, [path.as_ptr() as u64, path.len() as u64, 0, 0]).map(|_| ())
}

pub fn create_folder(path: &str) -> Result<(), Error> {
    harmless(abi::CREATE_FOLDER, [path.as_ptr() as u64, path.len() as u64, 0, 0]).map(|_| ())
}

/// Deletes a file or an empty folder.
pub fn remove(path: &str) -> Result<(), Error> {
    harmless(abi::REMOVE, [path.as_ptr() as u64, path.len() as u64, 0, 0]).map(|_| ())
}

/// Renames a file or folder, or moves it to another folder.
pub fn rename(from: &str, to: &str) -> Result<(), Error> {
    let values = [from.as_ptr() as u64, from.len() as u64, to.as_ptr() as u64, to.len() as u64];
    harmless(abi::RENAME, values).map(|_| ())
}
