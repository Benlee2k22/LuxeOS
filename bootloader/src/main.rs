//! The Luxe OS bootloader.
//!
//! A UEFI application that loads the kernel, builds its address space, leaves
//! UEFI Boot Services and jumps to the kernel. It never returns after that.
#![no_main]
#![no_std]

extern crate alloc;

mod display;
mod handoff;
mod paging;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use luxe_boot_protocol::choice::Choice;
use luxe_boot_protocol::elf::Elf;
use luxe_boot_protocol::memory::push_region;
use luxe_boot_protocol::{
    BOOT_MAGIC, BootInfo, DIRECT_MAP_BASE, DIRECT_MAP_MAX, KERNEL_BASE, KERNEL_STACK_SIZE,
    KERNEL_STACK_TOP, MemoryKind, MemoryRegion, PAGE_SIZE, PROTOCOL_VERSION,
};
use uefi::boot::{self, AllocateType};
use uefi::mem::memory_map::{MemoryMap, MemoryType};
use uefi::prelude::*;
use uefi::proto::loaded_image::LoadedImage;
use uefi::table::cfg::ConfigTableEntry;
use uefi::{CStr16, cstr16, println, system};

use paging::{Access, AddressSpace};

/// Marks memory the kernel keeps after start-up.
///
/// UEFI sets aside types from 0x8000_0000 for this purpose, but they must not
/// be used: the firmware of VirtualBox 7.2 treats them as negative numbers and
/// crashes. The few small leftovers of the bootloader also have this type.
const KERNEL_MEMORY: MemoryType = MemoryType::LOADER_DATA;

/// For memory maps, which nobody needs after start-up.
const TEMPORARY_MEMORY: MemoryType = MemoryType::BOOT_SERVICES_DATA;

type Result<T> = core::result::Result<T, String>;

#[entry]
fn main() -> Status {
    let start = handoff::time_stamp();
    let Err(message) = start_kernel(start);
    println!("\r\nLuxe OS could not start.\r\n{message}\r\n");
    // The chooser goes on from here, or the firmware.
    boot::stall(Duration::from_secs(5));
    Status::LOAD_ERROR
}

/// Whether another copy is the one that starts normally.
fn is_trial(copy: usize) -> bool {
    let read = |path| Choice::parse(&read_file(path).ok()?);
    let choices = [cstr16!("\\luxe\\choice-1"), cstr16!("\\luxe\\choice-2")].map(read);
    choices.iter().any(Option::is_some) && Choice::newest(choices).0.normal != copy
}

fn start_kernel(loader_start_tsc: u64) -> Result<core::convert::Infallible> {
    handoff::check_processor()?;

    let copy = which_copy();
    let path = [cstr16!("\\luxe\\a\\kernel.elf"), cstr16!("\\luxe\\b\\kernel.elf")][copy];
    let file = read_file(path)?;
    let elf = Elf::parse(&file).map_err(|e| format!("The kernel file is damaged ({e:?})."))?;
    if elf.start != KERNEL_BASE {
        return Err(format!("The kernel is linked at {:#x}, not {KERNEL_BASE:#x}.", elf.start));
    }

    let (memory_top, region_capacity) = survey_memory()?;
    let mut space = AddressSpace::new()?;

    let screen = display::set_up()?;
    let framebuffer_range = screen.map(|s| s.physical_range());
    space.map_physical_memory(memory_top, framebuffer_range)?;
    let framebuffer = match screen {
        Some(screen) => screen.map(&mut space)?,
        None => luxe_boot_protocol::FramebufferInfo::NONE,
    };

    load_kernel(&elf, &mut space)?;

    let stack = allocate(KERNEL_STACK_SIZE)?;
    space.map(KERNEL_STACK_TOP - KERNEL_STACK_SIZE, stack, KERNEL_STACK_SIZE, Access::Data)?;

    let regions_phys = allocate(region_capacity as u64 * size_of::<MemoryRegion>() as u64)?;
    let info_phys = allocate(size_of::<BootInfo>() as u64)?;
    let uefi = system::uefi_revision();
    let mut info = BootInfo {
        magic: BOOT_MAGIC,
        version: PROTOCOL_VERSION,
        memory_region_count: 0,
        memory_regions: DIRECT_MAP_BASE + regions_phys,
        direct_map_size: memory_top,
        framebuffer,
        rsdp: find_rsdp(),
        kernel_size: elf.end - elf.start,
        loader_start_tsc,
        uefi_major: uefi.major(),
        uefi_minor: uefi.minor(),
        firmware_revision: system::firmware_revision(),
        firmware_vendor: firmware_vendor(),
        copy: copy as u32,
        is_trial: is_trial(copy).into(),
    };
    let entry = elf.entry;
    drop(file);

    // SAFETY: `allocate` returned zeroed, page-aligned memory for this many
    // entries, identity-mapped by the firmware and used by nothing else.
    let regions = unsafe {
        core::slice::from_raw_parts_mut(regions_phys as *mut MemoryRegion, region_capacity)
    };

    // SAFETY: no protocol, allocation or other boot services object is used
    // past this point. The file was dropped above, `display` closed its protocol.
    let memory_map = unsafe { boot::exit_boot_services(Some(TEMPORARY_MEMORY)) };

    let mut count = 0;
    for entry in memory_map.entries() {
        let region = MemoryRegion::new(entry.phys_start, entry.page_count, memory_kind(entry.ty));
        // `region_capacity` leaves plenty of room. If a firmware still exceeds
        // it, the rest of the map is dropped, which only hides free memory.
        let Some(next) = push_region(regions, count, region) else { break };
        count = next;
    }
    info.memory_region_count = count as u32;

    // The map is in memory the kernel will reuse. Freeing it here would need
    // boot services.
    core::mem::forget(memory_map);

    // SAFETY: `info_phys` is a zeroed page owned by this function, large enough
    // and aligned for `BootInfo`.
    unsafe { (info_phys as *mut BootInfo).write(info) };

    // SAFETY: boot services have ended. `space` maps this code at its current
    // address, the kernel image, the stack and the boot information, and
    // `check_processor` confirmed the required CPU features.
    unsafe { handoff::enter_kernel(space.root(), entry, DIRECT_MAP_BASE + info_phys) }
}

/// The chooser says which copy of the system this is. Each copy has its own
/// bootloader, so that an update can replace that as well.
fn which_copy() -> usize {
    let Ok(image) = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle()) else {
        return 0;
    };
    match image.load_options_as_bytes() {
        Some(b"b") => 1,
        _ => 0,
    }
}

fn read_file(path: &CStr16) -> Result<Vec<u8>> {
    let volume = boot::get_image_file_system(boot::image_handle())
        .map_err(|e| format!("Cannot open the boot volume ({e})."))?;
    uefi::fs::FileSystem::new(volume).read(path).map_err(|e| format!("Cannot read {path} ({e})."))
}

/// Finds the end of physical memory and how many map entries to make room for.
fn survey_memory() -> Result<(u64, usize)> {
    let map = boot::memory_map(TEMPORARY_MEMORY)
        .map_err(|e| format!("Cannot read the memory map ({e})."))?;
    let top = map
        .entries()
        .filter(|entry| memory_kind(entry.ty).is_ram())
        .map(|entry| entry.phys_start + entry.page_count * PAGE_SIZE)
        .max()
        .unwrap_or(0);
    // Devices and ACPI tables sit below 4 GiB, so always include that range.
    let top = top.max(4 << 30).next_multiple_of(1 << 30).min(DIRECT_MAP_MAX);
    Ok((top, map.len() + 128))
}

/// Allocates zeroed pages that stay reserved for the kernel.
fn allocate(bytes: u64) -> Result<u64> {
    let pages = bytes.div_ceil(PAGE_SIZE) as usize;
    let memory =
        boot::allocate_pages(AllocateType::MaxAddress(DIRECT_MAP_MAX - 1), KERNEL_MEMORY, pages)
            .map_err(|e| format!("Not enough memory: {pages} pages requested ({e})."))?;
    // SAFETY: the firmware just gave us exactly this many writable pages.
    unsafe { memory.write_bytes(0, pages * PAGE_SIZE as usize) };
    Ok(memory.as_ptr() as u64)
}

fn load_kernel(elf: &Elf, space: &mut AddressSpace) -> Result<()> {
    let image = allocate(elf.end - elf.start)?;
    for segment in elf.segments() {
        let target = image + (segment.address - elf.start);
        // SAFETY: `Elf::parse` guarantees that the segment lies inside
        // `start..end` and that `data` is no longer than the segment, so the
        // copy stays inside the fresh allocation.
        unsafe {
            core::ptr::copy_nonoverlapping(
                segment.data.as_ptr(),
                target as *mut u8,
                segment.data.len(),
            );
        }
        let access = match (segment.executable, segment.writable) {
            (true, _) => Access::Code,
            (false, true) => Access::Data,
            (false, false) => Access::ReadOnly,
        };
        space.map(segment.address, target, segment.memory_size, access)?;
    }
    Ok(())
}

fn memory_kind(ty: MemoryType) -> MemoryKind {
    match ty {
        MemoryType::CONVENTIONAL
        | MemoryType::BOOT_SERVICES_CODE
        | MemoryType::BOOT_SERVICES_DATA => MemoryKind::USABLE,
        MemoryType::LOADER_CODE => MemoryKind::LOADER,
        MemoryType::ACPI_RECLAIM => MemoryKind::ACPI_TABLES,
        MemoryType::ACPI_NON_VOLATILE => MemoryKind::ACPI_NVS,
        MemoryType::RUNTIME_SERVICES_CODE | MemoryType::RUNTIME_SERVICES_DATA => {
            MemoryKind::FIRMWARE_RUNTIME
        }
        MemoryType::MMIO | MemoryType::MMIO_PORT_SPACE => MemoryKind::MMIO,
        MemoryType::UNUSABLE => MemoryKind::FAULTY,
        KERNEL_MEMORY => MemoryKind::KERNEL,
        _ => MemoryKind::RESERVED,
    }
}

fn find_rsdp() -> u64 {
    system::with_config_table(|tables| {
        [ConfigTableEntry::ACPI2_GUID, ConfigTableEntry::ACPI_GUID]
            .iter()
            .find_map(|guid| tables.iter().find(|table| table.guid == *guid))
            .map_or(0, |table| table.address as u64)
    })
}

fn firmware_vendor() -> [u8; 64] {
    let mut vendor = [0; 64];
    let text = system::firmware_vendor();
    // Keep one zero at the end.
    for (slot, c) in vendor[..63].iter_mut().zip(text.iter()) {
        let c = char::from(*c);
        *slot = if c.is_ascii_graphic() || c == ' ' { c as u8 } else { b'?' };
    }
    vendor
}
