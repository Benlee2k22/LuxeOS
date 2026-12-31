//! The Luxe Kernel.
#![no_main]
#![no_std]

extern crate alloc;

mod arch;
mod channels;
mod console;
mod display;
mod drivers;
mod files;
mod firmware;
mod log;
mod memory;
mod mutex;
mod network;
mod panic;
mod power;
mod process;
mod reports;
mod rights;
mod sched;
mod screen;
mod serial;
mod services;
mod sound;
mod start_screen;
mod streams;
mod sync;
mod syscalls;
mod text;
mod timer;
mod watchdog;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use luxe_acpi::InterruptModel;
use luxe_boot_protocol::{BOOT_MAGIC, BootInfo, MemorySummary, PROTOCOL_VERSION};
use luxe_pci::{Category, Device};
use rights::Owner;

use arch::percpu::PerCpu;
use arch::{apic, clock, cpu, gdt, interrupts, paging, pci, percpu, ps2, smp, syscall};
use console::MemoryAtStart;
use process::{Ending, Handle, Item, Launch, Process, StartError};
use reports::Computer;
use sched::Priority;
use start_screen::{Detail, StartScreen, Step};
use sync::SpinLock;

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
            kinfo!("display: {width} × {height}, 32-bit colour");
        }
        None => kwarn!("display: no usable framebuffer"),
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
    sched::spawn(Priority::High, move || finish_start(info, screen, model, memory));
    sched::run_idle()
}

/// The rest of the start-up, which needs threads.
fn finish_start(
    info: &'static BootInfo,
    mut screen: StartScreen,
    model: InterruptModel,
    memory: MemoryAtStart,
) {
    let devices = find_devices(&mut screen);
    drivers::graphics::init(&devices);
    drivers::lines::init(&model, &devices);
    let usb = drivers::usb::start(&devices);
    let has_wheel = start_keyboard(&model, usb, &mut screen);
    if let Some(name) = drivers::find_mouse(&devices) {
        kinfo!("mouse: {name} tells its position");
    }
    start_files(&devices, info.copy as usize, &mut screen);
    let network = drivers::find_network_card(&devices).map(network::init);
    let sound = drivers::find_sound_card(&devices).map(sound::init);
    start_processors(info, &model, &mut screen);

    check_programs(&mut screen);
    check_isolation(&mut screen);

    let ready = timer::now();
    kinfo!("timing: kernel {ready} us");
    kinfo!("BOOT COMPLETE: {} of {} steps passed", screen.passed(), Step::ALL.len());
    let failed = Step::ALL.len() - screen.passed();
    if failed == 0 {
        screen.ready(&line!("All checks passed in {}.{} ms", ready / 1000, ready % 1000 / 100));
    } else {
        screen.ready(&line!("{failed} checks failed. See the kernel log"));
    }

    if cfg!(feature = "hang-test") {
        // Nothing can interrupt this.
        arch::interrupts::disable();
        kinfo!("HANGS NOW");
        loop {
            core::hint::spin_loop();
        }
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

    let mut details = screen.take_details();
    details.push(("Network", network.unwrap_or("No supported card".into())));
    details.push(("Sound", sound.unwrap_or("No supported card".into())));
    reports::init(Computer {
        details,
        devices,
        memory,
        checks: (screen.passed(), Step::ALL.len()),
        ready,
    });
    console::start(memory, has_wheel);
    network::start_service();
    // Asks for batteries and temperatures. Most desktop computers have none.
    services::keep_running("firmware", false);
    kinfo!("waiting for events");
    run_shell();
}

/// Runs the shell, and a new one whenever it ends.
fn run_shell() {
    const NAME: &str = "shell";
    let mut early_ends = 0;
    while early_ends < 3 {
        let started = timer::now();
        let console = Handle::new(Item::Console, true);
        let streams = [console.clone(), console.clone(), console];
        match start_program(NAME, "", streams) {
            Ok(shell) => {
                process::set_shell(&shell);
                let ending = shell.wait();
                if power::is_stopping() {
                    return;
                }
                kwarn!("the shell has ended: {ending:?}");
                console::say("The shell has ended. Starting it again.");
            }
            Err(e) => {
                kwarn!("the shell did not start: {e:?}");
                console::say("The shell could not start.");
            }
        }
        if timer::now() - started < 2_000_000 {
            early_ends += 1;
        }
    }
    console::say("Luxe OS needs a working disk with its programs. Restart the computer.");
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

/// Waits for a program to end, for ten seconds at most.
fn wait_for(process: &Process) -> Option<Ending> {
    let limit = timer::now() + 60_000_000;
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

/// Reads a program from the disk and starts it.
fn start_program(
    name: &str,
    arguments: &str,
    streams: [Arc<Handle>; 3],
) -> Result<Arc<Process>, StartError> {
    launch(name, arguments, streams, true)
}

/// Starts a program that Ctrl+C does not stop.
fn start_background(name: &str, streams: [Arc<Handle>; 3]) -> Result<Arc<Process>, StartError> {
    launch(name, "", streams, false)
}

fn launch(
    name: &str,
    arguments: &str,
    streams: [Arc<Handle>; 3],
    foreground: bool,
) -> Result<Arc<Process>, StartError> {
    let path = format!("/system/programs/{name}");
    let file = files::read(&path, luxe_abi::MEMORY_LIMIT).map_err(StartError::File)?;
    let (folder, owner) = ("/".into(), Owner::of(&path));
    Process::start(Launch { name, file: &file, owner, arguments, streams, folder, foreground })
}

/// A program that tests the kernel, and what it writes.
struct Test {
    process: Arc<Process>,
    output: Arc<Handle>,
}

impl Test {
    fn start(name: &str, value: u64) -> Result<Self, StartError> {
        let output = Handle::new(Item::Text(SpinLock::new(String::new())), true);
        let streams = [output.clone(), output.clone(), output.clone()];
        Ok(Self { process: start_program(name, &format!("{value}"), streams)?, output })
    }

    /// Says what happened if it was not what it should be.
    fn warn(&self, ending: Option<Ending>) {
        let text = match &self.output.item {
            Item::Text(text) => text.lock().clone(),
            _ => String::new(),
        };
        kwarn!("{} {}: {ending:?}, {}", self.process.name, self.process.arguments, text.trim());
    }
}

/// Runs several copies of a program that tests the kernel from its side.
fn check_programs(screen: &mut StartScreen) {
    const COPIES: u64 = 4;
    let copies: Vec<_> =
        (1..=COPIES).filter_map(|value| Test::start("check", value).ok()).collect();
    let good =
        copies.iter().filter(|test| wait_for(&test.process) == Some(Ending::Finished(0))).count();
    // Each copy leaves an open file behind. It must be closed by now.
    let leftovers = files::clear_temporary();
    if good as u64 == COPIES && leftovers.is_ok() {
        screen.done(Step::Programs, &line!("{good} copies ran side by side"));
    } else {
        copies.iter().for_each(|test| test.warn(test.process.ending()));
        kwarn!("temporary files: {leftovers:?}");
        screen.failed(Step::Programs, &line!("Only {good} of {COPIES} copies passed"));
    }
}

const RULES: u64 = 13;

/// Lets a program break some of the rules. Returns how often the kernel has
/// ended it, and how much memory did not come back.
fn break_rules(rules: core::ops::Range<u64>) -> (u64, u64) {
    let free = memory::usage().free;
    let mut stopped = 0;
    for rule in rules {
        let Ok(test) = Test::start("crash", rule) else { break };
        match wait_for(&test.process) {
            Some(Ending::Fault(_)) => stopped += 1,
            other => test.warn(other),
        }
        let process = test.process;
        // The last thread lets go of the program a moment after its end, and
        // then the cleaner frees both. Tries are counted instead of time, because
        // a virtual machine can stand still while its clock goes on.
        drop(test.output);
        let gone = || Arc::strong_count(&process) == 1 && sched::is_clean();
        for _ in 0..5000 {
            if gone() {
                break;
            }
            sched::sleep(200);
        }
    }
    (stopped, free.saturating_sub(memory::usage().free))
}

/// Runs a program that breaks one rule after another. Each time the kernel must
/// end it, and all memory must come back.
fn check_isolation(screen: &mut StartScreen) {
    // The first rounds may still add memory that stays, such as slabs.
    const WARM_UP: u64 = 4;
    let (first, _) = break_rules(0..WARM_UP);
    let (second, mut lost) = break_rules(WARM_UP..RULES);
    let mut is_good = first + second == RULES;
    // A device that is found meanwhile takes memory as well. Only a real loss
    // happens every time.
    for _ in 0..3 {
        if lost == 0 {
            break;
        }
        kinfo!("isolation: {lost} bytes of memory not returned, once more");
        let (stopped, now) = break_rules(WARM_UP..RULES);
        is_good &= stopped == RULES - WARM_UP;
        lost = now;
    }
    let stopped = first + second;
    kinfo!("isolation: {stopped} of {RULES} stopped, {lost} bytes of memory not returned");
    if is_good && lost == 0 {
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

fn start_memory(info: &BootInfo, screen: &mut StartScreen) -> MemoryAtStart {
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
    MemoryAtStart { reserved: summary.kernel, free }
}

fn start_interrupts(info: &BootInfo, screen: &mut StartScreen) -> Option<InterruptModel> {
    let tables = memory::DirectMap::new(info);
    power::init(luxe_acpi::power(&tables, info.rsdp));
    firmware::init(info);
    let platform = cpu::platform(luxe_acpi::maker(&tables, info.rsdp));
    arch::temperature::init(platform == cpu::REAL);
    screen.detail(Detail::Platform, platform);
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
    if info.is_trial != 0 {
        watchdog::start(&model, &luxe_acpi::power(&tables, info.rsdp));
    }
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
    // A virtual machine can stand still in the middle of either, so try again.
    const TRIES: usize = 5;
    let Some(speed) = (0..TRIES).find_map(|_| clock::measure()) else {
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
    let Some(late) = (0..TRIES).find_map(|_| timer::self_test()) else {
        screen.failed(Step::Timer, "The timer interrupt did not arrive");
        return false;
    };
    kinfo!("timer: test interrupt was {late} us late");
    screen.done(Step::Timer, &line!("{} MHz clock, no regular tick", speed.time_stamp / 1_000_000));
    true
}

/// Starts keyboard and mouse. Returns whether the mouse has a wheel, or `None`
/// if there is no mouse.
fn start_keyboard(model: &InterruptModel, usb: usize, screen: &mut StartScreen) -> Option<bool> {
    const KEYBOARD_LINE: usize = 1;
    const MOUSE_LINE: usize = 12;
    if ps2::init().is_none() {
        // New computers have none. Their keyboards are USB devices.
        if usb > 0 {
            screen.done(Step::Input, "UK keyboard and mouse over USB");
        } else {
            screen.failed(Step::Input, "No PS/2 keyboard and no USB 3 controller");
        }
        return None;
    }
    let has_wheel = ps2::init_mouse();
    if apic::connect(model, KEYBOARD_LINE, interrupts::KEYBOARD).is_none() {
        screen.failed(Step::Input, "The keyboard interrupt is not connected");
        return None;
    }
    let mouse = has_wheel.filter(|_| apic::connect(model, MOUSE_LINE, interrupts::MOUSE).is_some());
    let text = match mouse {
        Some(true) => "UK keyboard, mouse with a wheel",
        Some(false) => "UK keyboard, mouse",
        None => "UK keyboard, no mouse",
    };
    screen.done(Step::Input, text);
    mouse
}

fn find_devices(screen: &mut StartScreen) -> Vec<Device> {
    let mut devices: Vec<Device> = Vec::new();
    luxe_pci::scan(&mut pci::PciPorts, |device| devices.push(device));
    for d in &devices {
        let maker = d.maker().unwrap_or("unknown maker");
        kinfo!("pci: {} {:04x}:{:04x} {}, {maker}", d.address, d.vendor, d.id, d.kind());
    }
    if devices.is_empty() {
        screen.failed(Step::Devices, "No PCI devices found");
        return devices;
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
    devices
}

/// Starts the disk drivers and makes the files on the disk available.
fn start_files(devices: &[Device], copy: usize, screen: &mut StartScreen) {
    let describe =
        |disk: &drivers::Disk| line!("{} disk, {}", disk.kind, Size(disk.device.sectors() * 512));
    let disks = drivers::find_disks(devices);
    let mut text = disks.first().map(describe);
    let mut result = files::start(disks, copy);
    if result.is_err() {
        // Perhaps Luxe OS is on a USB stick. Those take longer to answer.
        if let Some(disk) = drivers::usb::first_disk(files::is_ours) {
            text = Some(describe(&disk));
            result = files::start(alloc::vec![disk], copy);
        }
    }
    match text {
        Some(text) => {
            screen.done(Step::Disk, &text);
            screen.detail(Detail::Storage, &text);
        }
        None => {
            screen.failed(Step::Disk, "No supported disk found");
            screen.detail(Detail::Storage, "Not found");
        }
    }
    drivers::usb::welcome_guests();
    if let Err(problem) = result {
        return screen.failed(Step::Files, problem);
    }
    match files::clear_temporary().and_then(|()| files::self_test()) {
        Ok(true) => screen.done(Step::Files, "Written, read back and deleted"),
        Ok(false) => screen.failed(Step::Files, "The disk returned something else"),
        Err(e) => screen.failed(Step::Files, &line!("Not usable: {e}")),
    }
    match files::count_start() {
        Ok(number) => screen.detail(Detail::Starts, &line!("{number} from this disk")),
        Err(e) => screen.detail(Detail::Starts, &line!("Not counted: {e}")),
    }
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
