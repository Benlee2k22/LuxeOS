//! What is plugged into the USB ports: hubs, keyboards, mice and sticks.
//!
//! One thread looks after all of them. Reading and writing a stick happens in
//! whichever thread needs the files.

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use luxe_block::{BlockDevice, DiskError, SECTOR, check_range};
use luxe_mouse::Report;
use luxe_pci::Device as PciDevice;
use luxe_usb::keyboard::Keyboard;
use luxe_usb::pointer::{Layout, Movement};
use luxe_usb::storage::{self, Command, Outcome};
use luxe_usb::{Endpoint, Interface, Request, Transfer, interfaces};

use super::xhci::{self, Controller, Data, Device, Failure, Place};
use super::{Buffer, Disk, Problem, in_parts, wait_until};
use crate::files::Guest;
use crate::sched::{self, Priority, Thread};
use crate::sync::SpinLock;
use crate::{console, files, kinfo, kwarn, timer};

/// Hubs behind hubs, at most.
const DEEPEST: u8 = 5;
/// How often to look at hubs, and at everything if no interrupt comes.
const LOOK: u64 = 250_000;
const LOOK_WITHOUT_INTERRUPTS: u64 = 8_000;
/// Contacts bounce for a moment when something is plugged in.
const SETTLE: u64 = 100_000;

/// Input for the console. Nobody takes more than this many.
const LONGEST_QUEUE: usize = 512;
static KEYS: SpinLock<VecDeque<u8>> = SpinLock::new(VecDeque::new());
static MOVEMENTS: SpinLock<VecDeque<Movement>> = SpinLock::new(VecDeque::new());

/// Disks that were found before anybody asked for them.
static DISKS: SpinLock<Vec<Guest>> = SpinLock::new(Vec::new());
/// Controllers that have not finished their first look.
static UNFINISHED: AtomicUsize = AtomicUsize::new(0);
/// The files of the system are in use, so sticks that come now are guests.
static IS_STARTED: AtomicBool = AtomicBool::new(false);

/// Starts all controllers. Returns how many work. Their devices follow a little
/// later.
pub fn start(devices: &[PciDevice]) -> usize {
    let mut count = 0;
    for device in devices.iter().filter(|device| xhci::is_controller(device)) {
        match xhci::start(device) {
            Ok(controller) => {
                count += 1;
                UNFINISHED.fetch_add(1, Ordering::SeqCst);
                sched::spawn(Priority::High, move || look_after(&controller));
            }
            Err(problem) => kwarn!("USB controller at {}: {problem}", device.address),
        }
    }
    count
}

/// Waits until everything that is plugged in was looked at, and returns the first
/// disk that is right.
pub fn first_disk(is_right: impl Fn(&mut Disk) -> bool) -> Option<Disk> {
    let limit = timer::now() + 10_000_000;
    while UNFINISHED.load(Ordering::SeqCst) > 0 && timer::now() < limit {
        sched::sleep(1_000);
    }
    // Reading takes time, so the lock stays open meanwhile.
    let mut disks = core::mem::take(&mut *DISKS.lock());
    let found = disks.iter_mut().position(|guest| is_right(&mut guest.disk));
    let disk = found.map(|index| disks.swap_remove(index).disk);
    DISKS.lock().extend(disks);
    disk
}

/// From now on, new sticks become guests with their files in `/usb`.
pub fn welcome_guests() {
    IS_STARTED.store(true, Ordering::SeqCst);
    let waiting = core::mem::take(&mut *DISKS.lock());
    waiting.into_iter().for_each(files::add_guest);
}

pub fn next_key_byte() -> Option<u8> {
    KEYS.lock().pop_front()
}

pub fn next_movement() -> Option<Movement> {
    MOVEMENTS.lock().pop_front()
}

pub fn has_input() -> bool {
    !KEYS.lock().is_empty() || !MOVEMENTS.lock().is_empty()
}

fn send_keys(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    let mut keys = KEYS.lock();
    if keys.len() + bytes.len() <= LONGEST_QUEUE {
        keys.extend(bytes);
    }
    drop(keys);
    console::notify();
}

fn send_movement(movement: Movement) {
    let mut movements = MOVEMENTS.lock();
    if movements.len() < LONGEST_QUEUE {
        movements.push_back(movement);
    }
    drop(movements);
    console::notify();
}

enum Listener {
    Keyboard(Keyboard),
    Pointer(Layout),
}

/// A keyboard or mouse, or one half of a device that is both.
struct Input {
    endpoint: Endpoint,
    page: Option<Buffer>,
    listener: Listener,
    failures: u32,
}

struct Hub {
    is_fast: bool,
    /// What is in each port.
    ports: Vec<Option<Attached>>,
}

enum Kind {
    Hub(Hub),
    /// The thread for input has it.
    Inputs,
    /// The disk has the device. This is its slot.
    Disk(Arc<AtomicBool>),
    /// Nothing that Luxe OS can use.
    Unknown,
}

/// Something in a port.
struct Attached {
    slot: u8,
    /// Missing if somebody else has it, or if it could not be opened.
    device: Option<Device>,
    kind: Kind,
}

/// What the functions that look after the ports need.
struct Bus {
    controller: Arc<Controller>,
    inputs: Arc<Inputs>,
    listener: Arc<Thread>,
}

/// Keyboards and mice of one controller.
struct Inputs {
    controller: Arc<Controller>,
    new: SpinLock<Vec<(Device, Vec<Input>)>>,
    /// The thread that looks after the ports.
    manager: Arc<Thread>,
}

/// Passes on what keyboards and mice say. This thread never waits for anything
/// else, so that a broken stick cannot stop the keyboard.
fn listen(inputs: &Inputs) {
    let controller = &inputs.controller;
    if let Some(index) = controller.interrupt {
        super::wake_on_interrupt(index, sched::current());
    }
    let mut devices: Vec<(Device, Vec<Input>)> = Vec::new();
    loop {
        controller.look();
        super::lines::rearm(controller.interrupt);
        if controller.are_ports_changed() {
            sched::wake(&inputs.manager);
        }
        devices.append(&mut inputs.new.lock());
        let mut until = timer::now() + 1_000_000;
        for (device, inputs) in &mut devices {
            inputs.iter_mut().for_each(|input| serve_input(device, input, &mut until));
        }
        devices.retain_mut(|(device, inputs)| {
            let stays = !device.is_gone();
            if !stays {
                inputs.iter_mut().for_each(Input::release);
            }
            stays
        });
        if controller.interrupt.is_none() {
            until = until.min(timer::now() + LOOK_WITHOUT_INTERRUPTS);
        }
        sched::wait(Some(until));
    }
}

fn look_after(controller: &Arc<Controller>) {
    let inputs = Arc::new(Inputs {
        controller: controller.clone(),
        new: SpinLock::new(Vec::new()),
        manager: sched::current(),
    });
    let listener = {
        let inputs = inputs.clone();
        sched::spawn(Priority::High, move || listen(&inputs))
    };
    let bus = &Bus { controller: controller.clone(), inputs, listener };
    controller.ports().for_each(|port| controller.turn_on(port));
    // After a reset, devices need a moment to show up.
    let _ = wait_until(|| {
        timer::now() > SETTLE && controller.ports().any(|p| controller.is_connected(p))
    });
    let mut ports: Vec<Option<Attached>> = controller.ports().map(|_| None).collect();
    let mut is_first = true;
    loop {
        controller.look();
        if controller.have_ports_changed() || is_first {
            for port in controller.ports() {
                let has_changed = controller.has_connection_changed(port);
                let place = &mut ports[usize::from(port) - 1];
                if place.is_some() && (has_changed || !controller.is_connected(port)) {
                    detach(bus, place.take());
                }
                if place.is_none() && controller.is_connected(port) {
                    sched::sleep(SETTLE);
                    *place = Some(attach_to_root(bus, port));
                }
            }
        }
        // Hubs tell nobody else about their ports, so ask them.
        let mut has_hub = false;
        for attached in ports.iter_mut().flatten() {
            has_hub |= look_at_hubs(bus, attached);
        }
        if core::mem::take(&mut is_first) {
            UNFINISHED.fetch_sub(1, Ordering::SeqCst);
        }
        let pause = if has_hub { LOOK } else { 5_000_000 };
        sched::wait(Some(timer::now() + pause));
    }
}

fn attach_to_root(bus: &Bus, port: u8) -> Attached {
    let mut last = Failure::Broken;
    // Some devices need a second try.
    for _ in 0..3 {
        let result = bus.controller.reset_port(port).and_then(|speed| {
            let place = Place { root: port, speed, ..Place::default() };
            attach(bus, place)
        });
        match result {
            Ok(attached) => return attached,
            Err(failure) => last = failure,
        }
        if !bus.controller.is_connected(port) {
            break;
        }
        sched::sleep(SETTLE);
    }
    kwarn!("USB port {port}: {}", Problem::from(last));
    Attached { slot: 0, device: None, kind: Kind::Unknown }
}

/// Finds out what a device is and makes it work.
fn attach(bus: &Bus, place: Place) -> Result<Attached, Failure> {
    let mut device = Device::open(&bus.controller, place)?;
    let mut start = [0; 8];
    device.request(Request::descriptor(1, 8), &mut start)?;
    device.set_first_packet(start[7])?;
    let mut description = [0; 18];
    device.request(Request::descriptor(1, 18), &mut description)?;
    let [_, _, _, _, class, _, _, _, a, b, c, d, ..] = description;
    let (vendor, product) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));

    let mut start = [0; 9];
    device.request(Request::descriptor(2, 9), &mut start)?;
    let length = u16::from_le_bytes([start[2], start[3]]).clamp(9, 4096);
    let mut configuration = vec![0; usize::from(length)];
    device.request(Request::descriptor(2, length), &mut configuration)?;
    let (number, interfaces) = interfaces(&configuration).ok_or(Failure::Broken)?;
    device.request(Request::choose_configuration(number), &mut [])?;

    let slot = device.slot;
    let speed = ["?", "12 Mbit/s", "1.5 Mbit/s", "480 Mbit/s", "5 Gbit/s"]
        .get(usize::from(place.speed))
        .copied()
        .unwrap_or("10 Gbit/s or more");
    let say = |what: &str| {
        kinfo!(
            "usb: {what}, {vendor:04x}:{product:04x}, {speed}, port {}/{:x}",
            place.root,
            place.route
        );
    };
    if class == 9 {
        let hub = open_hub(&mut device)?;
        device.is_new = false;
        say("hub");
        return Ok(Attached { slot, device: Some(device), kind: Kind::Hub(hub) });
    }
    if let Some(interface) = interfaces.iter().find(|interface| interface.is_storage()) {
        return Ok(match open_disk(device, interface) {
            Ok(disk) => {
                say("disk");
                let is_gone = disk.is_gone.clone();
                offer_disk(disk);
                Attached { slot, device: None, kind: Kind::Disk(is_gone) }
            }
            Err(_) if bus.controller.is_gone(slot) => return Err(Failure::Gone),
            Err(problem) => {
                kwarn!("USB disk {vendor:04x}:{product:04x}: {problem}");
                Attached { slot: 0, device: None, kind: Kind::Unknown }
            }
        });
    }
    let inputs = open_inputs(&mut device, &interfaces)?;
    if inputs.is_empty() {
        say("nothing that Luxe OS knows");
        return Ok(Attached { slot, device: Some(device), kind: Kind::Unknown });
    }
    for input in &inputs {
        say(match input.listener {
            Listener::Keyboard(_) => "keyboard",
            Listener::Pointer(_) => "mouse",
        });
    }
    device.is_new = false;
    bus.inputs.new.lock().push((device, inputs));
    sched::wake(&bus.listener);
    Ok(Attached { slot, device: None, kind: Kind::Inputs })
}

/// Lets go of something that was pulled out, and of everything behind it.
fn detach(bus: &Bus, attached: Option<Attached>) {
    let Some(Attached { slot, device, kind }) = attached else { return };
    if slot != 0 {
        bus.controller.forget(slot);
    }
    match kind {
        Kind::Hub(hub) => hub.ports.into_iter().for_each(|port| detach(bus, port)),
        Kind::Inputs => sched::wake(&bus.listener),
        Kind::Disk(is_gone) => {
            is_gone.store(true, Ordering::Release);
            files::remove_guests();
        }
        Kind::Unknown => return,
    }
    kinfo!("usb: slot {slot} was pulled out");
    drop(device);
}

/// Looks at a hub and everything behind it. Returns whether it is one.
fn look_at_hubs(bus: &Bus, attached: &mut Attached) -> bool {
    let (Some(device), Kind::Hub(hub)) = (&mut attached.device, &mut attached.kind) else {
        return false;
    };
    look_at_hub(bus, device, hub);
    for port in hub.ports.iter_mut().flatten() {
        look_at_hubs(bus, port);
    }
    true
}

// Hubs.

const PORT_POWER: u16 = 8;
const PORT_RESET: u16 = 4;
const CHANGED_CONNECTION: u16 = 16;
const CHANGED_ENABLE: u16 = 17;
const CHANGED_RESET: u16 = 20;

fn open_hub(device: &mut Device) -> Result<Hub, Failure> {
    let place = device.place;
    let is_fast = place.speed >= 4;
    let mut description = [0; 12];
    let length = if is_fast { 12 } else { 9 };
    let request = Request::hub_descriptor(is_fast, length);
    device.request(request, &mut description[..usize::from(length)])?;
    let count = description[2].min(15);
    // How long its translator needs, and whether it has several.
    let think = if place.speed == 3 { description[3] >> 5 & 0b11 } else { 0 };
    device.configure(&[], Some((count, think)))?;
    if is_fast {
        device.request(Request::hub_depth(place.depth.into()), &mut [])?;
    }
    for port in 1..=count {
        device.request(Request::set_port(port, PORT_POWER), &mut [])?;
    }
    // In steps of 2 ms, until the power is stable.
    sched::sleep(u64::from(description[5]) * 2_000 + SETTLE);
    Ok(Hub { is_fast, ports: (0..count).map(|_| None).collect() })
}

fn look_at_hub(bus: &Bus, device: &mut Device, hub: &mut Hub) {
    for port in 1..=hub.ports.len() as u8 {
        let mut status = [0; 4];
        if device.request(Request::port_status(port), &mut status).is_err() {
            return;
        }
        let [low, _, changes, _] = status;
        let is_connected = low & 1 != 0;
        let index = usize::from(port) - 1;
        if changes & 1 != 0 {
            let _ = device.request(Request::clear_port(port, CHANGED_CONNECTION), &mut []);
        }
        if hub.ports[index].is_some() && (changes & 1 != 0 || !is_connected) {
            detach(bus, hub.ports[index].take());
        }
        if hub.ports[index].is_none() && is_connected {
            sched::sleep(SETTLE);
            let new = attach_to_hub(bus, device, hub.is_fast, port);
            hub.ports[index] = Some(new.unwrap_or_else(|failure| {
                kwarn!("USB hub, port {port}: {}", Problem::from(failure));
                Attached { slot: 0, device: None, kind: Kind::Unknown }
            }));
        }
    }
}

fn attach_to_hub(
    bus: &Bus,
    device: &mut Device,
    is_fast: bool,
    port: u8,
) -> Result<Attached, Failure> {
    let above = device.place;
    if above.depth >= DEEPEST {
        return Err(Failure::Refused);
    }
    device.request(Request::set_port(port, PORT_RESET), &mut [])?;
    let limit = timer::now() + 1_000_000;
    let status = loop {
        sched::sleep(10_000);
        let mut status = [0; 4];
        device.request(Request::port_status(port), &mut status)?;
        let [low, high, changes, more] = status;
        let is_done = u16::from_le_bytes([changes, more]) & 1 << 4 != 0;
        if is_done && low & 1 << 1 != 0 {
            break u16::from_le_bytes([low, high]);
        }
        if timer::now() > limit {
            return Err(Failure::Broken);
        }
    };
    for change in [CHANGED_RESET, CHANGED_ENABLE] {
        // Hubs for USB 3 do not know the second one.
        let _ = device.request(Request::clear_port(port, change), &mut []);
    }
    sched::sleep(10_000);
    let speed = match status {
        _ if is_fast => above.speed,
        status if status & 1 << 9 != 0 => 2,
        status if status & 1 << 10 != 0 => 3,
        _ => 1,
    };
    // Slow devices behind a fast hub talk to its translator.
    let translator = match (above.speed, speed) {
        (3, 1 | 2) => Some((device.slot, port)),
        _ => above.translator,
    };
    let place = Place {
        root: above.root,
        route: above.route | u32::from(port) << (4 * above.depth),
        depth: above.depth + 1,
        speed,
        translator,
    };
    attach(bus, place)
}

// Keyboards and mice.

impl Input {
    /// Lets go of all keys and buttons.
    fn release(&mut self) {
        match &mut self.listener {
            Listener::Keyboard(keyboard) => send_keys(&keyboard.release()),
            Listener::Pointer(_) => send_movement(Movement::Relative(Report::default())),
        }
    }
}

fn open_inputs(device: &mut Device, interfaces: &[Interface]) -> Result<Vec<Input>, Failure> {
    let mut inputs = Vec::new();
    let mut endpoints = Vec::new();
    for interface in interfaces {
        let Some(endpoint) = interface.endpoint(Transfer::Interrupt, true) else { continue };
        let listener = if interface.is_keyboard() {
            device.request(Request::simple_reports(interface.number), &mut [])?;
            Listener::Keyboard(Keyboard::default())
        } else if interface.is_pointer() && (1..=4096).contains(&interface.report_length) {
            let length = interface.report_length;
            let mut description = vec![0; usize::from(length)];
            device
                .request(Request::report_descriptor(interface.number, length), &mut description)?;
            let Some(layout) = Layout::parse(&description) else { continue };
            Listener::Pointer(layout)
        } else {
            continue;
        };
        // Not every device knows this one, and it is not important.
        let _ = device.request(Request::no_repeats(interface.number), &mut []);
        endpoints.push(endpoint);
        inputs.push(Input { endpoint, page: Some(device.page()?), listener, failures: 0 });
    }
    if !inputs.is_empty() {
        device.configure(&endpoints, None)?;
        for input in &inputs {
            if let Some(page) = &input.page {
                device.ask_for_report(&input.endpoint, page)?;
            }
        }
    }
    Ok(inputs)
}

fn serve_input(device: &mut Device, input: &mut Input, until: &mut u64) {
    const MOST_FAILURES: u32 = 10;
    let Some(page) = &input.page else { return };
    while let Some(result) = device.take_report(&input.endpoint) {
        match result {
            Ok(length) => {
                input.failures = 0;
                let mut report = [0; 64];
                let report = &mut report[..length.min(64)];
                page.copy_to(report);
                match &mut input.listener {
                    Listener::Keyboard(keyboard) => {
                        send_keys(&keyboard.push(report, timer::now()));
                    }
                    Listener::Pointer(layout) => {
                        layout.read(report).into_iter().for_each(send_movement);
                    }
                }
            }
            Err(Failure::Gone) => return,
            Err(_) => input.failures += 1,
        }
        if input.failures > MOST_FAILURES || device.ask_for_report(&input.endpoint, page).is_err() {
            kwarn!("usb: a keyboard or mouse has stopped working");
            if let Some(page) = input.page.take() {
                device.return_page(page);
            }
            return;
        }
    }
    if let Listener::Keyboard(keyboard) = &mut input.listener {
        send_keys(&keyboard.repeat(timer::now()));
        *until = (*until).min(keyboard.next_repeat().unwrap_or(u64::MAX));
    }
}

// Sticks.

struct UsbDisk {
    // First, so that the controller has let go of the memory before others use it.
    device: Device,
    interface: u8,
    input: Endpoint,
    output: Endpoint,
    data: Data,
    tag: u32,
    sectors: u64,
    is_gone: Arc<AtomicBool>,
}

fn open_disk(mut device: Device, interface: &Interface) -> Result<UsbDisk, Problem> {
    let find = |is_input| interface.endpoint(Transfer::Bulk, is_input);
    let (input, output) = find(true).zip(find(false)).ok_or("it has no way for data")?;
    device.configure(&[input, output], None)?;
    let data = Data::new(&device)?;
    let is_gone = Arc::new(AtomicBool::new(false));
    let interface = interface.number;
    let mut disk = UsbDisk { device, interface, input, output, data, tag: 0, sectors: 0, is_gone };
    let mut description = [0; 36];
    disk.run(Command::describe())?;
    disk.data.copy_to(&mut description);
    if !storage::is_disk(&description) {
        return Err("it is no disk");
    }
    // Drives with a motor take a while, and new sticks complain once.
    let mut tries = 0;
    while let Err(failure) = disk.run(Command::is_ready()) {
        tries += 1;
        if tries > 30 {
            return Err(failure.into());
        }
        disk.run(Command::ask_why())?;
        sched::sleep(100_000);
    }
    disk.run(Command::capacity())?;
    let mut capacity = [0; 8];
    disk.data.copy_to(&mut capacity);
    disk.sectors = storage::sectors(&capacity)?;
    disk.device.is_new = false;
    Ok(disk)
}

fn offer_disk(disk: UsbDisk) {
    kinfo!("disk: USB, {} MB", disk.sectors >> 11);
    let is_gone = disk.is_gone.clone();
    let disk = Guest { disk: Disk { kind: "USB", device: Box::new(disk) }, is_gone };
    if IS_STARTED.load(Ordering::SeqCst) {
        // Keyboards go on while somebody looks at the files.
        sched::spawn(Priority::Normal, move || files::add_guest(disk));
    } else {
        DISKS.lock().push(disk);
    }
}

impl UsbDisk {
    /// Carries out a command. Its data goes from or to `self.data`.
    fn run(&mut self, command: Command) -> Result<(), Failure> {
        let mut result = self.try_run(command);
        if result == Err(Failure::Broken) {
            // Start over, as the standard describes it.
            self.device.request(Request::reset_storage(self.interface), &mut [])?;
            self.device.clear_halt(self.input)?;
            self.device.clear_halt(self.output)?;
            result = self.try_run(command);
        }
        result
    }

    fn try_run(&mut self, command: Command) -> Result<(), Failure> {
        self.tag = self.tag.wrapping_add(1);
        // The envelope shares the memory with the data, so data to write waits.
        let length = command.data as usize;
        let mut kept = Vec::new();
        if !command.is_input && length > 0 {
            kept = files::buffer(length).map_err(|_| Failure::Refused)?;
            self.data.copy_to(&mut kept);
        }
        self.data.copy_from(&command.wrap(self.tag));
        let sent = self.device.transfer(self.output.index(), &self.data, storage::COMMAND)?;
        if sent != storage::COMMAND {
            return Err(Failure::Broken);
        }
        let mut answer = Vec::new();
        let mut moved = 0;
        if length > 0 {
            let endpoint = if command.is_input { self.input } else { self.output };
            self.data.copy_from(&kept);
            match self.device.transfer(endpoint.index(), &self.data, length) {
                Ok(count) => moved = count,
                // The reason is in the answer.
                Err(Failure::Refused) => self.device.clear_halt(endpoint)?,
                Err(failure) => return Err(failure),
            }
            if command.is_input {
                answer = files::buffer(length).map_err(|_| Failure::Refused)?;
                self.data.copy_to(&mut answer);
            }
        }
        let mut status = self.device.transfer(self.input.index(), &self.data, storage::STATUS);
        if status == Err(Failure::Refused) {
            self.device.clear_halt(self.input)?;
            status = self.device.transfer(self.input.index(), &self.data, storage::STATUS);
        }
        let mut bytes = [0; storage::STATUS];
        let count = status?.min(storage::STATUS);
        self.data.copy_to(&mut bytes[..count]);
        match storage::outcome(&bytes[..count], self.tag) {
            Outcome::Done if moved < length && length >= SECTOR => Err(Failure::Broken),
            Outcome::Done => {
                self.data.copy_from(&answer);
                Ok(())
            }
            Outcome::Failed => Err(Failure::Refused),
            Outcome::Confused => Err(Failure::Broken),
        }
    }

    fn sectors_command(first: u64, bytes: usize, is_write: bool) -> Result<Command, DiskError> {
        let first = u32::try_from(first).map_err(|_| DiskError::OutOfRange)?;
        Ok(Command::transfer(first, (bytes / SECTOR) as u16, is_write))
    }
}

impl BlockDevice for UsbDisk {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<(), DiskError> {
        check_range(self.sectors, first, into.len())?;
        in_parts(first, into.len(), Data::SIZE, |sector, start, size| {
            let command = Self::sectors_command(sector, size, false)?;
            self.run(command).map_err(|_| DiskError::Failed)?;
            self.data.copy_to(&mut into[start..start + size]);
            Ok(())
        })
    }

    fn write(&mut self, first: u64, from: &[u8]) -> Result<(), DiskError> {
        check_range(self.sectors, first, from.len())?;
        in_parts(first, from.len(), Data::SIZE, |sector, start, size| {
            let command = Self::sectors_command(sector, size, true)?;
            self.data.copy_from(&from[start..start + size]);
            self.run(command).map_err(|_| DiskError::Failed)
        })
    }

    fn flush(&mut self) -> Result<(), DiskError> {
        match self.run(Command::flush()) {
            // Many sticks have nothing to flush and do not know the command.
            Ok(()) | Err(Failure::Refused) => Ok(()),
            Err(_) => Err(DiskError::Failed),
        }
    }
}
