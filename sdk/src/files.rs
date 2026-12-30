//! Files and folders.

use luxe_abi::{self as abi, Error, Info, LONGEST_ITEM};

use crate::{call, harmless};

struct Handle(u64);

impl Handle {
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

/// The contents of a folder at the moment it was opened.
pub struct Folder {
    handle: Handle,
    next: u64,
    buffer: [u8; LONGEST_ITEM],
}

impl Folder {
    pub fn open(path: &str) -> Result<Self, Error> {
        Ok(Self { handle: Handle::open(path, 0)?, next: 0, buffer: [0; LONGEST_ITEM] })
    }

    /// Returns the next item, or `None` after the last one.
    pub fn next_item(&mut self) -> Result<Option<(&str, Info)>, Error> {
        let values =
            [self.handle.0, self.next, self.buffer.as_mut_ptr() as u64, LONGEST_ITEM as u64];
        // SAFETY: the kernel only writes into the buffer.
        let length = unsafe { call(abi::LIST, values) }? as usize;
        self.next += 1;
        let Some((info, rest)) = self.buffer.split_first_chunk() else { return Ok(None) };
        let Some(name_length) = length.checked_sub(Info::SIZE) else { return Ok(None) };
        let name = rest.get(..name_length).ok_or(Error::BadValue)?;
        Ok(Some((core::str::from_utf8(name).unwrap_or("?"), Info::from_bytes(info))))
    }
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
