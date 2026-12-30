//! Copies a file or folder: `copy note.txt second.txt`.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec;

use luxe_programs::{child, target, walk};
use luxe_sdk::files::{File, create_folder, info, remove};
use luxe_sdk::{Error, arguments, fail, print};

luxe_sdk::program!(main);

fn main() {
    let mut paths = arguments();
    let (Some(from), Some(to), None) = (paths.next(), paths.next(), paths.next()) else {
        fail!("For example: copy note.txt second.txt")
    };
    let to = target(&from, &to);
    match copy(&from, &to) {
        Ok(0) => print!("Copied {from} to {to}"),
        Ok(files) => print!("Copied {from} to {to}, {files} files"),
        Err(e) => fail!("Cannot copy {from}: {e}"),
    }
}

/// Returns the number of files in a folder, or 0 for a single file.
fn copy(from: &str, to: &str) -> Result<usize, Error> {
    if info(to).is_ok() {
        return Err(Error::AlreadyExists);
    }
    if !info(from)?.is_folder() {
        copy_file(from, to)?;
        return Ok(0);
    }
    // List everything first, in case the copy goes into the original.
    let mut items = vec![];
    walk(from, &mut |folder, name, info| {
        items.push((child(folder, name), info.is_folder()));
        Ok(())
    })?;
    create_folder(to)?;
    let mut files = 0;
    for (path, is_folder) in &items {
        let new = child(to, path[from.len()..].trim_start_matches('/'));
        if *is_folder {
            create_folder(&new)?;
        } else {
            copy_file(path, &new)?;
            files += 1;
        }
    }
    Ok(files)
}

fn copy_file(from: &str, to: &str) -> Result<(), Error> {
    let source = File::open(from)?;
    let new = File::change(to)?;
    let mut buffer = vec![0; 256 * 1024];
    let mut offset = 0;
    let result = loop {
        match source.read(offset, &mut buffer) {
            Ok(0) => break new.close(),
            Ok(read) => {
                if let Err(e) = new.write(offset, &buffer[..read]) {
                    drop(new);
                    break Err(e);
                }
                offset += read as u64;
            }
            Err(e) => {
                drop(new);
                break Err(e);
            }
        }
    };
    // Half a copy is worse than none.
    result.inspect_err(|_| _ = remove(to))
}
