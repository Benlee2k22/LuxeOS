//! The Luxe Kernel.
#![no_main]
#![no_std]

mod arch;
mod boot_screen;
mod display;
mod log;
mod memory;
mod panic;
mod serial;
mod sync;
mod text;

use luxe_boot_protocol::{BOOT_MAGIC, BootInfo, MemorySummary, PROTOCOL_VERSION};

use arch::{clock, cpu, paging};
use boot_screen::{BootScreen, Detail, Step};
use text::Line;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Called by the bootloader with interrupts disabled, on the boot stack, in
/// the address space described by the boot protocol.
///
/// # Safety
///
/// Only the bootloader may call this, once, with the address of a `BootInfo`
/// that stays mapped and unchanged.
#[unsafe(no_mangle)]
unsafe extern "sysv64" fn _start(info: &'static BootInfo) -> ! {
    let kernel_start = clock::ticks();
    let serial = serial::init();
    kinfo!("Luxe Kernel {VERSION} (x86_64)");

    assert!(info.magic == BOOT_MAGIC, "started without valid boot information");
    assert!(
        info.version == PROTOCOL_VERSION,
        "bootloader uses protocol {}, kernel uses {PROTOCOL_VERSION}",
        info.version
    );

    // SAFETY: `info` was filled in by the bootloader and passed the checks
    // above. This is the only call.
    let screen_size = unsafe { display::init(&info.framebuffer) };
    let mut screen = BootScreen::new();

    match serial {
        Ok(()) => screen.done(Step::Log, "Serial port, 115,200 baud"),
        Err(e) => screen.failed(Step::Log, e),
    }
    match screen_size {
        Some((width, height)) => {
            let text = line!("{width} × {height}, 32-bit colour");
            screen.done(Step::Display, &text);
            screen.detail(Detail::Display, &line!("{width} × {height}"));
        }
        None => screen.failed(Step::Display, "No usable framebuffer"),
    }

    start_memory(info, &mut screen);
    start_processor(info, &mut screen);
    describe_firmware(info, &mut screen);

    match clock::measure_frequency() {
        Some(hz) => {
            screen.done(Step::Clock, &line!("Time stamp counter, {} MHz", hz / 1_000_000));
            report_timing(info, kernel_start, hz, &mut screen);
        }
        None => {
            screen.failed(Step::Clock, "Reference timer did not respond");
            screen.ready("Kernel ready");
        }
    }

    kinfo!("BOOT COMPLETE: {} of {} steps passed", screen.passed(), Step::ALL.len());

    #[cfg(feature = "panic-test")]
    panic!("requested by the panic-test feature");

    #[cfg(not(feature = "panic-test"))]
    {
        kinfo!("idle, processor halted");
        cpu::halt_forever()
    }
}

fn start_memory(info: &BootInfo, screen: &mut BootScreen) {
    // SAFETY: this code runs from the kernel mapping on the boot stack, and
    // `info` points into the direct map, so nothing uses the identity map.
    unsafe { paging::remove_identity_map() };

    // SAFETY: the bootloader maps all page tables in the direct map, and no
    // other code changes them.
    let audit = unsafe { paging::audit() };
    assert!(
        audit.writable_and_executable == 0,
        "{} pages are both writable and executable",
        audit.writable_and_executable
    );
    kinfo!(
        "paging: {} small pages, {} large pages, none writable and executable",
        audit.small_pages,
        audit.large_pages
    );
    screen.done(Step::Protection, "No memory is both writable and executable");

    // SAFETY: the array comes from the bootloader, lies in the direct map and
    // is never written again.
    let regions = unsafe { memory::boot_regions(info) };
    for region in regions {
        kinfo!(
            "memory: {:#014x}..{:#014x} {}",
            region.start,
            region.end(),
            memory::kind_name(region.kind)
        );
    }
    let summary = MemorySummary::from_regions(regions);
    kinfo!(
        "memory: total {} KiB, available {} KiB, kernel {} KiB, largest free {} KiB",
        summary.total >> 10,
        summary.available >> 10,
        summary.kernel >> 10,
        summary.largest_free >> 10
    );
    if summary.total == 0 {
        screen.failed(Step::Memory, "The firmware reported no memory");
        return;
    }
    screen.done(
        Step::Memory,
        &line!("{} regions, {} for the kernel", regions.len(), Size(summary.kernel)),
    );
    screen.detail(
        Detail::Memory,
        &line!("{} detected, {} available", Size(summary.total), Size(summary.available)),
    );
}

fn start_processor(info: &BootInfo, screen: &mut BootScreen) {
    let cpu = cpu::identify();
    kinfo!("cpu: {} [{}], features: {}", cpu.name(), cpu.vendor(), cpu.features());
    screen.done(Step::Processor, &line!("{}: {}", cpu.vendor(), cpu.features()));
    screen.detail(Detail::Processor, cpu.name());

    let tables = memory::DirectMap::new(info);
    screen.detail(Detail::Platform, cpu::platform(luxe_acpi::maker(&tables, info.rsdp)));
    match luxe_acpi::processors(&tables, info.rsdp) {
        Ok(found) => {
            kinfo!("acpi: {} logical processors, {} I/O APICs", found.enabled, found.io_apics);
            screen.done(Step::Acpi, "Tables verified");
            let plural = if found.enabled == 1 { "" } else { "s" };
            screen.detail(
                Detail::Cores,
                &line!("{} logical processor{plural}, 1 in use", found.enabled),
            );
        }
        Err(e) => {
            kwarn!("acpi: {e:?}");
            screen.failed(Step::Acpi, &line!("Not available ({e:?})"));
        }
    }
}

fn describe_firmware(info: &BootInfo, screen: &mut BootScreen) {
    // UEFI 2.7 is stored as 2 and 70, UEFI 2.3.1 as 2 and 31.
    let (minor, patch) = (info.uefi_minor / 10, info.uefi_minor % 10);
    let mut version = line!("UEFI {}.{minor}", info.uefi_major);
    if patch != 0 {
        version.push(format_args!(".{patch}"));
    }
    kinfo!(
        "firmware: {} revision {:#x}, {}",
        info.firmware_vendor(),
        info.firmware_revision,
        &*version
    );
    screen.detail(Detail::Firmware, &line!("{}, {}", info.firmware_vendor(), &*version));
}

fn report_timing(info: &BootInfo, kernel_start: u64, hz: u64, screen: &mut BootScreen) {
    let micros = |ticks: u64| (u128::from(ticks) * 1_000_000 / u128::from(hz)) as u64;
    let now = clock::ticks();
    let kernel = micros(now.saturating_sub(kernel_start));
    let loader = micros(kernel_start.saturating_sub(info.loader_start_tsc));
    let firmware = micros(info.loader_start_tsc);
    kinfo!("timing: firmware {firmware} us, bootloader {loader} us, kernel {kernel} us");
    screen.ready(&line!("Kernel ready in {}.{} ms", kernel / 1000, kernel % 1000 / 100));
}

/// Shows a byte count in MB or GB, using the 1024-based units people expect
/// from memory sizes.
struct Size(u64);

impl core::fmt::Display for Size {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let tenths_of_gb = (self.0 * 10 + (1 << 29)) >> 30;
        if self.0 < 1 << 30 {
            write!(f, "{} MB", (self.0 + (1 << 19)) >> 20)
        } else if tenths_of_gb.is_multiple_of(10) {
            write!(f, "{} GB", tenths_of_gb / 10)
        } else {
            write!(f, "{}.{} GB", tenths_of_gb / 10, tenths_of_gb % 10)
        }
    }
}

/// Formats into a [`Line`], since the kernel cannot allocate strings yet.
#[macro_export]
macro_rules! line {
    ($($arg:tt)*) => {{
        let mut line = Line::new();
        line.push(format_args!($($arg)*));
        line
    }};
}
