//! Starts one of the two copies of Luxe OS on the boot partition.
//!
//! The firmware starts this program, and no update ever replaces it. So it only
//! does what is needed: read the choice, count the tries of a new copy, and
//! start the bootloader of that copy. If that comes back, the other one starts.
#![no_main]
#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use core::time::Duration;

use luxe_boot_protocol::choice::{Choice, Other, SIZE};
use uefi::boot::{self, LoadImageSource};
use uefi::prelude::*;
use uefi::proto::BootPolicy;
use uefi::proto::device_path::{DevicePath, build};
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::media::file::{Directory, File, FileAttribute, FileMode, RegularFile};
use uefi::{CStr16, cstr16, println};

const CHOICES: [&CStr16; 2] = [cstr16!("\\luxe\\choice-1"), cstr16!("\\luxe\\choice-2")];
const LOADERS: [&CStr16; 2] = [cstr16!("\\luxe\\a\\boot.efi"), cstr16!("\\luxe\\b\\boot.efi")];
/// What each bootloader is told. It must stay in memory.
static NAMES: [&[u8]; 2] = [b"a", b"b"];

#[entry]
fn main() -> Status {
    let (choice, place) = Choice::newest([read(0), read(1)]);
    let (mut copy, change) = choice.start();
    if let Some(change) = change
        && write(place, &change).is_err()
        && copy != choice.normal
    {
        // Without counting, a copy that does not work would start for ever.
        println!("The start cannot be counted, so the update has to wait.");
        copy = choice.normal;
    }
    start(copy);

    // Only a bootloader that did not work comes back.
    let is_new = copy != choice.normal;
    if is_new {
        let _ = write(place, &choice.with(Other::Failed));
    }
    if is_new || choice.other == Other::Ready {
        println!("Starting the other copy of Luxe OS.");
        start(1 - copy);
    }
    println!("No copy of Luxe OS could start.");
    boot::stall(Duration::from_secs(10));
    Status::LOAD_ERROR
}

fn start(copy: usize) {
    if let Err(e) = try_start(copy) {
        println!("Luxe OS ({}) did not start: {e}", LOADERS[copy]);
    }
}

fn try_start(copy: usize) -> uefi::Result {
    let own = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle())?;
    let device = own.device().ok_or(Status::NOT_FOUND)?;
    drop(own);
    let device = boot::open_protocol_exclusive::<DevicePath>(device)?;
    // The path of the partition, and then the file on it.
    let mut buffer = Vec::new();
    let mut path = build::DevicePathBuilder::with_vec(&mut buffer);
    let wrong = |_| uefi::Error::from(Status::BAD_BUFFER_SIZE);
    for node in device.node_iter() {
        path = path.push(&node).map_err(wrong)?;
    }
    let path = path
        .push(&build::media::FilePath { path_name: LOADERS[copy] })
        .and_then(build::DevicePathBuilder::finalize)
        .map_err(wrong)?;
    let source =
        LoadImageSource::FromDevicePath { device_path: path, boot_policy: BootPolicy::ExactMatch };
    drop(device);
    let image = boot::load_image(boot::image_handle(), source)?;
    {
        let mut loaded = boot::open_protocol_exclusive::<LoadedImage>(image)?;
        let name = NAMES[copy];
        // SAFETY: the name is a static of this size.
        unsafe { loaded.set_load_options(name.as_ptr(), name.len() as u32) };
    }
    boot::start_image(image)
}

fn open(place: usize, mode: FileMode) -> uefi::Result<RegularFile> {
    let mut volume = boot::get_image_file_system(boot::image_handle())?;
    let mut root: Directory = volume.open_volume()?;
    let file = root.open(CHOICES[place], mode, FileAttribute::empty())?;
    file.into_regular_file().ok_or(Status::NOT_FOUND.into())
}

fn read(place: usize) -> Option<Choice> {
    let mut data = [0; SIZE];
    let length = open(place, FileMode::Read).ok()?.read(&mut data).ok()?;
    Choice::parse(&data[..length])
}

/// Replaces the contents of a file in place. That is one sector, so it happens
/// completely or not at all.
fn write(place: usize, choice: &Choice) -> uefi::Result {
    let mut file = open(place, FileMode::ReadWrite)?;
    file.write(&choice.write()).map_err(|e| e.to_err_without_payload())?;
    file.flush()?;
    drop(file);
    // Believe it only once it can be read back.
    if read(place).as_ref() == Some(choice) { Ok(()) } else { Err(Status::DEVICE_ERROR.into()) }
}
