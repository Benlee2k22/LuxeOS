//! Deletes files and folders: `delete note.txt` or `delete Notes --all`.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

use luxe_programs::{child, walk};
use luxe_sdk::files::{list, remove};
use luxe_sdk::{Error, arguments, complain, exit, fail, print};

luxe_sdk::program!(main);

fn main() {
    let (options, paths): (Vec<String>, Vec<String>) =
        arguments().partition(|word| word.starts_with("--"));
    let all = match options.first().map(String::as_str) {
        None => false,
        Some("--all") => true,
        Some(other) => fail!("Unknown option {other}. There is only --all"),
    };
    if paths.is_empty() {
        fail!("For example: delete note.txt");
    }
    let mut failed = false;
    for path in &paths {
        match if all { remove_all(path) } else { remove(path) } {
            Ok(()) => print!("Deleted {path}"),
            Err(Error::NotEmpty) => {
                complain!("{path} is not empty. To delete everything in it: delete {path} --all");
                failed = true;
            }
            Err(e) => {
                complain!("Cannot delete {path}: {e}");
                failed = true;
            }
        }
    }
    if failed {
        exit(1);
    }
}

fn remove_all(path: &str) -> Result<(), Error> {
    let mut folders = Vec::new();
    match list(path) {
        Err(Error::WrongKind) => return remove(path),
        Err(e) => return Err(e),
        Ok(_) => walk(path, &mut |folder, name, info| {
            let path = child(folder, name);
            if info.is_folder() {
                folders.push(path);
                Ok(())
            } else {
                remove(&path)
            }
        })?,
    }
    // Folders come before their contents, so go backwards.
    folders.iter().rev().try_for_each(|folder| remove(folder))?;
    remove(path)
}
