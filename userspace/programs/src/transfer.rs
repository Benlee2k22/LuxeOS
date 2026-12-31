//! Copies files and folders piece by piece, so that a window keeps working and
//! somebody can change their mind.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use luxe_sdk::Error;
use luxe_sdk::files::{self, File};

use crate::settings::free_name;
use crate::{child, walk};

const PIECE: usize = 1024 * 1024;

struct Current {
    source: File,
    new: File,
    to: String,
    offset: u64,
}

pub struct Transfer {
    /// Files that are still to come: from, to and bytes. The next one is last.
    files: Vec<(String, String, u64)>,
    current: Option<Current>,
    pub done: u64,
    pub total: u64,
    buffer: Vec<u8>,
    /// New files and folders in the target folder.
    pub names: Vec<String>,
}

impl Transfer {
    /// Finds out what there is to do and creates the folders. Whatever has the
    /// name of something that is there already gets another one.
    pub fn new(paths: &[String], folder: &str) -> Result<Self, Error> {
        let mut transfer = Self {
            files: Vec::new(),
            current: None,
            done: 0,
            total: 0,
            buffer: Vec::new(),
            names: Vec::new(),
        };
        for from in paths {
            let info = files::info(from)?;
            let name = free_name(folder, from.rsplit('/').next().unwrap_or(from));
            let to = child(folder, &name);
            transfer.names.push(name);
            if !info.is_folder() {
                transfer.add(from.clone(), to, info.size);
                continue;
            }
            // List everything first, in case the copy goes into the original.
            let mut items = vec![];
            walk(from, &mut |folder, name, info| {
                items.push((child(folder, name), *info));
                Ok(())
            })?;
            files::create_folder(&to)?;
            for (path, info) in items {
                let new = child(&to, path[from.len()..].trim_start_matches('/'));
                if info.is_folder() {
                    files::create_folder(&new)?;
                } else {
                    transfer.add(path, new, info.size);
                }
            }
        }
        transfer.files.reverse();
        Ok(transfer)
    }

    fn add(&mut self, from: String, to: String, size: u64) {
        self.files.push((from, to, size));
        self.total += size;
    }

    /// Copies the next piece. Returns whether everything is done.
    pub fn step(&mut self) -> Result<bool, Error> {
        if self.current.is_none() {
            let Some((from, to, _)) = self.files.pop() else { return Ok(true) };
            let (source, new) = (File::open(&from)?, File::change(&to)?);
            self.current = Some(Current { source, new, to, offset: 0 });
        }
        let Some(current) = &mut self.current else { return Ok(true) };
        self.buffer.resize(PIECE, 0);
        let read = current.source.read(current.offset, &mut self.buffer)?;
        current.new.write(current.offset, &self.buffer[..read])?;
        current.offset += read as u64;
        self.done += read as u64;
        if read < PIECE
            && let Some(current) = self.current.take()
        {
            let to = current.to;
            // Half a copy is worse than none.
            current.new.close().inspect_err(|_| _ = files::remove(&to))?;
        }
        Ok(self.current.is_none() && self.files.is_empty())
    }

    /// Gives up. Files that are complete stay.
    pub fn cancel(self) {
        if let Some(Current { new, to, .. }) = self.current {
            drop(new);
            let _ = files::remove(&to);
        }
    }
}

/// Moves files and folders into another folder. Returns their new names.
pub fn move_all(paths: &[String], folder: &str) -> Result<Vec<String>, Error> {
    let mut names = Vec::new();
    for from in paths {
        let (old_folder, name) = from.rsplit_once('/').ok_or(Error::BadName)?;
        let old_folder = if old_folder.is_empty() { "/" } else { old_folder };
        if old_folder == folder {
            names.push(name.to_string());
            continue;
        }
        // A folder cannot be moved into itself.
        if folder == from
            || folder.strip_prefix(from.as_str()).is_some_and(|rest| rest.starts_with('/'))
        {
            return Err(Error::BadValue);
        }
        let name = free_name(folder, name);
        files::rename(from, &child(folder, &name))?;
        names.push(name);
    }
    Ok(names)
}
