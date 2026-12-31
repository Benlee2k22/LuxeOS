//! Saves a file from the web: `download example.com/picture.png`.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use core::cell::RefCell;

use luxe_programs::settings::free_name;
use luxe_programs::{child, size};
use luxe_sdk::files::{self, File};
use luxe_sdk::streams::ERRORS;
use luxe_sdk::{arguments, complain, fail, print, time};
use luxe_web::{Failure, Url, get};

luxe_sdk::program!(main);

/// A file that is not complete yet. It has another name until then.
struct Target {
    folder: String,
    /// The name that somebody chose. Otherwise the address decides.
    name: Option<String>,
    path: String,
    file: Option<File>,
    done: u64,
    length: Option<u64>,
    /// When the progress was shown last.
    shown: u64,
}

impl Target {
    fn show(&mut self, is_last: bool) {
        let now = time();
        if !ERRORS.is_console() || !is_last && now < self.shown + 200_000 {
            return;
        }
        self.shown = now;
        let text = match self.length {
            _ if is_last => String::new(),
            Some(length) if length > 0 => {
                format!("{} of {}, {}%", size(self.done), size(length), self.done * 100 / length)
            }
            _ => size(self.done),
        };
        // Back to the start of the line, and nothing left of the old text.
        let _ = ERRORS.write(format!("\r\x1b[K{text}").as_bytes());
    }
}

fn main() {
    let mut words = arguments();
    let Some(address) = words.next() else {
        fail!("For example: download example.com/picture.png")
    };
    let Some(url) = Url::parse(&address) else { fail!("{address} is not a web address") };
    let (folder, name) = match words.next() {
        None => (String::new(), None),
        Some(path) if files::info(&path).is_ok_and(|info| info.is_folder()) => (path, None),
        Some(path) => match path.rsplit_once('/') {
            Some(("", name)) => ("/".into(), Some(name.to_string())),
            Some((folder, name)) => (folder.into(), Some(name.to_string())),
            None => (String::new(), Some(path)),
        },
    };
    let started = time();
    let target = RefCell::new(Target {
        folder,
        name,
        path: String::new(),
        file: None,
        done: 0,
        length: None,
        shown: 0,
    });
    let disk = |e| Failure::Problem(format!("the file cannot be saved, {e}"));
    let result = get(
        &url,
        |download| {
            let target = &mut *target.borrow_mut();
            let name = target.name.get_or_insert_with(|| download.url.file_name());
            target.path = child(&target.folder, &format!("{name}.part"));
            target.length = download.length;
            let file = File::change(&target.path).map_err(disk)?;
            file.set_size(0).map_err(disk)?;
            target.file = Some(file);
            Ok(())
        },
        |bytes| {
            let target = &mut *target.borrow_mut();
            if let Some(file) = &target.file {
                file.write(target.done, bytes).map_err(disk)?;
            }
            target.done += bytes.len() as u64;
            target.show(false);
            Ok(())
        },
    );
    let mut target = target.into_inner();
    target.show(true);
    let result = result.and_then(|()| finish(&mut target).map_err(disk));
    match result {
        Ok(path) => {
            let tenths = ((time() - started) / 100_000).max(1);
            let speed = size(target.done * 10 / tenths);
            print!(
                "Saved {path}, {} in {}.{} s, {speed}/s",
                size(target.done),
                tenths / 10,
                tenths % 10
            );
        }
        Err(failure) => {
            drop(target.file.take());
            if !target.path.is_empty() {
                let _ = files::remove(&target.path);
            }
            complain!("Cannot download {url}: {failure}");
            luxe_sdk::exit(1);
        }
    }
}

/// Gives the complete file its name.
fn finish(target: &mut Target) -> Result<String, luxe_sdk::Error> {
    if let Some(file) = target.file.take() {
        file.close()?;
    }
    let name = target.name.clone().unwrap_or_default();
    let path = child(&target.folder, &free_name(&target.folder, &name));
    files::rename(&target.path, &path)?;
    Ok(path)
}
