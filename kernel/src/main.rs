//! The Luxe Kernel.
#![no_main]
#![no_std]

extern crate alloc;

mod arch;
mod display;
mod log;
mod memory;
mod panic;
mod process;
mod sched;
mod serial;
mod session;
mod start_screen;
mod sync;
mod syscalls;
mod text;
mod timer;

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

use luxe_acpi::InterruptModel;
use luxe_boot_protocol::archive::Archive;
use luxe_boot_protocol::{BOOT_MAGIC, BootInfo, MemorySummary, PROTOCOL_VERSION};
use luxe_pci::{Category, Device};

use arch::percpu::PerCpu;
use arch::{apic, clock, cpu, gdt, interrupts, paging, pci, percpu, ps2, smp, syscall};
use process::{Ending, Process};
use sched::Priority;
use session::Session;
use start_screen::{Detail, StartScreen, Step};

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
    // SAFETY: this is the first processor at the start of the kernel, with
    // interrupts disabled. All of this happens only here, in this order.
    let task_state = unsafe {
        let segments = gdt::prepare_first();
        let task_state = segments.state;
        gdt::load(segments);
        interrupts::init();
        interrupts::load();
        cpu::init();
        task_state
    };

    assert!(info.magic == BOOT_MAGIC, "started without valid boot information");
    assert!(
        info.version == PROTOCOL_VERSION,
        "bootloader uses protocol {}, kernel uses {PROTOCOL_VERSION}",
        info.version
    );

    // SAFETY: `info` was filled in by the bootloader and passed the checks
    // above. This is the only call.
    let screen_size = unsafe { display::init(&info.framebuffer) };
    let mut screen = StartScreen::new();

    match serial {
        Ok(()) => screen.done(Step::Log, "Serial port, 115,200 baud"),
        Err(e) => screen.failed(Step::Log, e),
    }
    if interrupts::self_test() {
        screen.done(Step::Exceptions, "Test fault caught");
    } else {
        screen.failed(Step::Exceptions, "Test fault was not caught");
    }
    match screen_size {
        Some((width, height)) => {
            screen.done(Step::Display, &line!("{width} × {height}, 32-bit colour"));
        }
        None => screen.failed(Step::Display, "No usable framebuffer"),
    }

    let memory = start_memory(info, &mut screen);
    let cpu = cpu::identify();
    kinfo!("cpu: {} [{}], features: {}", cpu.name(), cpu.vendor(), cpu.features());
    screen.done(Step::Processor, &line!("{}: {}", cpu.vendor(), cpu.features()));
    screen.detail(Detail::Processor, cpu.name());
    describe_firmware(info, &mut screen);

    let interrupts = start_interrupts(info, &mut screen);
    let timer = start_timer(info, kernel_start, interrupts.is_some(), &mut screen);
    let (Some(model), true) = (interrupts, timer) else {
        kwarn!("no interrupts or no timer, so the kernel stops here");
        cpu::halt_forever();
    };

    // From here on the kernel runs in threads. This one becomes the idle thread
    // of the first processor, and another continues the start-up.
    let data = Box::leak(Box::new(PerCpu::new(0, apic::local_id(), task_state)));
    // SAFETY: this is the only call on this processor and for this data. It is
    // still the boot stack, and no thread exists yet.
    unsafe {
        percpu::install(data);
        syscall::init();
        sched::init();
    }
    sched::spawn("main", Priority::High, move || finish_start(info, screen, model, memory));
    sched::run_idle()
}

/// The rest of the start-up, which needs threads.
fn finish_start(
    info: &'static BootInfo,
    mut screen: StartScreen,
    model: InterruptModel,
    memory: Memory,
) {
    start_keyboard(&model, &mut screen);
    find_devices(&mut screen);
    start_processors(info, &model, &mut screen);

    // SAFETY: the archive comes from the bootloader, lies in the direct map and
    // is never written again.
    let programs = unsafe {
        core::slice::from_raw_parts(info.programs as *const u8, info.programs_size as usize)
    };
    let programs = Archive::parse(programs);
    check_programs(programs.as_ref(), &mut screen);
    check_isolation(programs.as_ref(), &mut screen);

    let ready = timer::now();
    kinfo!("timing: kernel {ready} us");
    kinfo!("BOOT COMPLETE: {} of {} steps passed", screen.passed(), Step::ALL.len());
    let failed = Step::ALL.len() - screen.passed();
    if failed == 0 {
        screen.ready(&line!("All checks passed in {}.{} ms", ready / 1000, ready % 1000 / 100));
    } else {
        screen.ready(&line!("{failed} checks failed. See the kernel log"));
    }

    if cfg!(feature = "panic-test") {
        panic!("requested by the panic-test feature");
    }
    if cfg!(feature = "fault-test") {
        // SAFETY: not safe at all. The test checks that this is reported.
        unsafe { core::arch::asm!("mov rax, [0x10]", out("rax") _) };
    }
    if cfg!(feature = "overflow-test") {
        kinfo!("{}", use_up_stack(0));
    }

    let Some(programs) = programs else {
        kwarn!("no programs, so there is nothing more to do");
        return;
    };
    kinfo!("waiting for events");
    let session =
        Session { screen, programs, reserved: memory.reserved, free_at_start: memory.free };
    session.run();
}

fn start_processors(info: &BootInfo, model: &InterruptModel, screen: &mut StartScreen) {
    // SAFETY: this is the only call, from a thread, with the bootloader's map.
    let running = unsafe { smp::start_all(model, memory::boot_regions(info)) };
    let found = model.processors as usize;
    let text = line!("{running} of {found} running");
    if running == found.min(percpu::MAX) {
        screen.done(Step::Cores, &text);
    } else {
        screen.failed(Step::Cores, &text);
    }
    screen.detail(Detail::Cores, &line!("{running} of {found} in use"));
}

/// Waits for a program to end, for two seconds at most.
fn wait_for(process: &Process) -> Option<Ending> {
    let limit = timer::now() + 2_000_000;
    loop {
        if let Some(ending) = process.ending() {
            return Some(ending);
        }
        if timer::now() > limit {
            process.stop(Ending::Stopped);
            return None;
        }
        sched::sleep(200);
    }
}

/// Runs several copies of a program that tests the kernel from its side.
fn check_programs(programs: Option<&Archive>, screen: &mut StartScreen) {
    const COPIES: u64 = 4;
    let Some(file) = programs.and_then(|p| p.find("check")) else {
        return screen.failed(Step::Programs, "Not found on the disk");
    };
    let copies: Vec<_> =
        (1..=COPIES).filter_map(|value| Process::start("check", file, value).ok()).collect();
    let good = copies.iter().filter(|p| wait_for(p) == Some(Ending::Finished(0))).count();
    if good as u64 == COPIES {
        screen.done(Step::Programs, &line!("{good} copies ran side by side"));
    } else {
        for process in copies {
            kwarn!("check: {:?}, {}", process.ending(), process.output());
        }
        screen.failed(Step::Programs, &line!("Only {good} of {COPIES} copies passed"));
    }
}

/// Runs a program that breaks one rule after another. Each time the kernel must
/// end it, and all memory must come back.
fn check_isolation(programs: Option<&Archive>, screen: &mut StartScreen) {
    const RULES: u64 = 13;
    let Some(file) = programs.and_then(|p| p.find("crash")) else {
        return screen.failed(Step::Isolation, "Not found on the disk");
    };
    let mut stopped = 0;
    let mut free = 0;
    for rule in 0..RULES {
        let Ok(process) = Process::start("crash", file, rule) else { break };
        match wait_for(&process) {
            Some(Ending::Fault(_)) => stopped += 1,
            other => kwarn!("crash {rule}: {other:?}, {}", process.output()),
        }
        // The last thread lets go of the program a moment after its end, and
        // then the cleaner frees both.
        let limit = timer::now() + 1_000_000;
        let gone = || Arc::strong_count(&process) == 1 && sched::is_clean();
        while !gone() && timer::now() < limit {
            sched::sleep(200);
        }
        drop(process);
        // The first rounds may still add memory that stays, such as slabs.
        if rule == 3 {
            free = memory::usage().free;
        }
    }
    let lost = free.saturating_sub(memory::usage().free);
    kinfo!("isolation: {stopped} of {RULES} stopped, {lost} bytes of memory not returned");
    if stopped == RULES && lost == 0 {
        screen.done(Step::Isolation, &line!("{stopped} forbidden actions stopped"));
    } else {
        screen.failed(Step::Isolation, &line!("{stopped} of {RULES} stopped, {lost} bytes lost"));
    }
}

/// Calls itself until the stack is full. The limit is never reached.
fn use_up_stack(depth: u64) -> u64 {
    if depth == u64::MAX {
        return 0;
    }
    let block = core::hint::black_box([depth; 32]);
    use_up_stack(depth + 1) + block[7]
}

struct Memory {
    /// What the bootloader set aside for the kernel, and the page map.
    reserved: u64,
    free: u64,
}

fn start_memory(info: &BootInfo, screen: &mut StartScreen) -> Memory {
    // SAFETY: this code runs from the kernel mapping on the boot stack, and
    // `info` points into the direct map, so nothing uses the identity map.
    // The segments and the interrupt table are the kernel's own by now.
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
    screen.done(Step::Protection, "Memory is writable or executable, never both");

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
    kinfo!("memory: total {} KiB, kernel {} KiB", summary.total >> 10, summary.kernel >> 10);

    // SAFETY: this is the only call, with the bootloader's map. Nothing of the
    // firmware or the identity map is in use any more.
    let started = unsafe { memory::init(regions) };
    // Nothing works without memory, so there is no point in going on.
    started.expect("the firmware reported no usable memory");
    let free = memory::usage().free;
    screen.done(Step::Memory, &line!("{} free in {} pages", Size(free), free / 4096));
    screen.detail(Detail::Memory, &line!("{}", Size(summary.total)));

    if memory::self_test() {
        screen.done(Step::Heap, "Tested, all memory returned");
    } else {
        screen.failed(Step::Heap, "The self-test found a mistake");
    }
    Memory { reserved: summary.kernel, free }
}

fn start_interrupts(info: &BootInfo, screen: &mut StartScreen) -> Option<InterruptModel> {
    let tables = memory::DirectMap::new(info);
    screen.detail(Detail::Platform, cpu::platform(luxe_acpi::maker(&tables, info.rsdp)));
    let model = match luxe_acpi::interrupt_model(&tables, info.rsdp) {
        Ok(model) => model,
        Err(e) => {
            screen.failed(Step::Interrupts, &line!("No ACPI tables ({e:?})"));
            return None;
        }
    };
    kinfo!("acpi: {} logical processors", model.processors);

    let inputs = apic::init(&model).and_then(|()| apic::mask_all(&model));
    let Some(inputs) = inputs else {
        screen.failed(Step::Interrupts, "Out of memory");
        return None;
    };
    interrupts::enable();
    let mode = if apic::uses_x2apic() { "x2APIC" } else { "APIC" };
    screen.done(Step::Interrupts, &line!("{mode} with {inputs} device inputs"));
    Some(model)
}

fn start_timer(
    info: &BootInfo,
    kernel_start: u64,
    interrupts: bool,
    screen: &mut StartScreen,
) -> bool {
    if !interrupts {
        screen.failed(Step::Timer, "Needs interrupts");
        return false;
    }
    let Some(speed) = clock::measure() else {
        screen.failed(Step::Timer, "Reference timer did not respond");
        return false;
    };
    timer::init(kernel_start, speed);
    kinfo!("clock: time stamp {} Hz, APIC timer {} Hz", speed.time_stamp, speed.apic_timer);
    kinfo!(
        "timing: firmware {} us, bootloader {} us",
        timer::micros(info.loader_start_tsc),
        timer::micros(kernel_start.saturating_sub(info.loader_start_tsc))
    );
    let Some(late) = timer::self_test() else {
        screen.failed(Step::Timer, "The timer interrupt did not arrive");
        return false;
    };
    kinfo!("timer: test interrupt was {late} us late");
    screen.done(Step::Timer, &line!("{} MHz clock, no regular tick", speed.time_stamp / 1_000_000));
    true
}

fn start_keyboard(model: &InterruptModel, screen: &mut StartScreen) {
    const KEYBOARD_LINE: usize = 1;
    if ps2::init().is_none() {
        return screen.failed(Step::Keyboard, "No PS/2 keyboard found");
    }
    match apic::connect(model, KEYBOARD_LINE, interrupts::KEYBOARD) {
        Some(()) => screen.done(Step::Keyboard, "PS/2, United Kingdom layout"),
        None => screen.failed(Step::Keyboard, "Its interrupt is not connected"),
    }
}

fn find_devices(screen: &mut StartScreen) {
    let mut devices: Vec<Device> = Vec::new();
    luxe_pci::scan(&mut pci::PciPorts, |device| devices.push(device));
    for d in &devices {
        let maker = d.maker().unwrap_or("unknown maker");
        kinfo!("pci: {} {:04x}:{:04x} {}, {maker}", d.address, d.vendor, d.id, d.kind());
    }
    if devices.is_empty() {
        return screen.failed(Step::Devices, "No PCI devices found");
    }
    screen.done(Step::Devices, &line!("{} found on PCI", devices.len()));

    let first = |category| devices.iter().find(|d| d.category() == category);
    match first(Category::Graphics) {
        Some(d) => {
            let maker = d.maker().unwrap_or("Unknown maker");
            screen.detail(Detail::Graphics, &line!("{maker} ({:04x}:{:04x})", d.vendor, d.id));
        }
        None => screen.detail(Detail::Graphics, "Not found"),
    }
    screen.detail(Detail::Storage, first(Category::Storage).map_or("Not found", Device::kind));
}

fn describe_firmware(info: &BootInfo, screen: &mut StartScreen) {
    // UEFI 2.7 is stored as 2 and 70, UEFI 2.3.1 as 2 and 31.
    let (minor, patch) = (info.uefi_minor / 10, info.uefi_minor % 10);
    let mut version = line!("UEFI {}.{minor}", info.uefi_major);
    if patch != 0 {
        version.push(format_args!(".{patch}"));
    }
    kinfo!("firmware: revision {:#x}", info.firmware_revision);
    screen.detail(Detail::Firmware, &line!("{}, {}", info.firmware_vendor(), &*version));
}

/// Shows a byte count in MB or GB, using the 1024-based units people expect
/// from memory sizes.
struct Size(u64);

impl Size {
    /// Shows tenths of a megabyte as well, for small amounts.
    fn exact(bytes: u64) -> text::Line {
        let tenths = (bytes * 10 + (1 << 19)) >> 20;
        line!("{}.{} MB", tenths / 10, tenths % 10)
    }
}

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

/// Formats into a [`text::Line`], since the kernel cannot allocate strings yet.
#[macro_export]
macro_rules! line {
    ($($arg:tt)*) => {{
        let mut line = $crate::text::Line::new();
        line.push(format_args!($($arg)*));
        line
    }};
}
