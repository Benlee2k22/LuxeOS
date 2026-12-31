//! Controllers for USB 3, which also handle all older devices. Every PC since
//! about 2013 has one, and VirtualBox offers one as well.
//!
//! Computer and controller talk through rings of small blocks. A bit in each
//! block, the cycle, tells whose turn it is.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use luxe_pci::Device as PciDevice;
use luxe_usb::{Endpoint, Request, Transfer};

use super::{Buffer, Problem, Registers, Signal, wait_until};
use crate::mutex::Mutex;
use crate::sync::SpinLock;

/// Registers of the running controller, behind the fixed ones.
const COMMAND: u64 = 0x00;
const STATUS: u64 = 0x04;
const COMMAND_RING: u64 = 0x18;
const CONTEXTS: u64 = 0x30;
const CONFIGURE: u64 = 0x38;
const PORTS: u64 = 0x400;

const RUN: u32 = 1;
const RESET: u32 = 1 << 1;
const INTERRUPTS_ON: u32 = 1 << 2;
const HALTED: u32 = 1;
const NOT_READY: u32 = 1 << 11;

/// Bits of a port.
const CONNECTED: u32 = 1;
const ENABLED: u32 = 1 << 1;
const PORT_RESET: u32 = 1 << 4;
const POWER: u32 = 1 << 9;
/// Writing a one clears these.
const CHANGES: u32 = 0b111_1111 << 17;

const PAGE: usize = 4096;
/// Blocks in a ring. The last one leads back to the first.
const RING: usize = PAGE / 16;
const MOST_SLOTS: usize = 64;
const DATA: usize = 64 * 1024;

/// Kinds of blocks.
const NORMAL: u32 = 1;
const SETUP: u32 = 2;
const DATA_STAGE: u32 = 3;
const STATUS_STAGE: u32 = 4;
const LINK: u32 = 6;
const ENABLE_SLOT: u32 = 9;
const DISABLE_SLOT: u32 = 10;
const ADDRESS_DEVICE: u32 = 11;
const CONFIGURE_ENDPOINTS: u32 = 12;
const EVALUATE: u32 = 13;
const RESET_ENDPOINT: u32 = 14;
const STOP_ENDPOINT: u32 = 15;
const SET_PLACE: u32 = 16;
const TRANSFER_EVENT: u32 = 32;
const COMMAND_EVENT: u32 = 33;
const PORT_EVENT: u32 = 34;

const SUCCESS: u8 = 1;
const STALL: u8 = 6;
const SHORT: u8 = 13;

const INTERRUPT_AT_END: u32 = 1 << 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The device does not want this.
    Refused,
    /// No answer, or a wrong one.
    Broken,
    /// It was pulled out.
    Gone,
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Refused => "it refuses a request",
            Failure::Broken => "it does not answer",
            Failure::Gone => "it was pulled out",
        }
    }
}

struct Ring {
    blocks: Buffer,
    index: usize,
    cycle: u32,
}

impl Ring {
    fn new(blocks: Buffer) -> Self {
        Self { blocks, index: 0, cycle: 1 }
    }

    fn put(&self, index: usize, block: [u32; 4]) {
        let at = index * 16;
        for (word, value) in block.into_iter().enumerate().take(3) {
            self.blocks.write(at + word * 4, value);
        }
        // The cycle comes last, because it hands the block over.
        self.blocks.write(at + 12, block[3] & !1 | self.cycle);
    }

    fn push(&mut self, block: [u32; 4]) {
        self.put(self.index, block);
        self.index += 1;
        if self.index == RING - 1 {
            const TOGGLE: u32 = 1 << 1;
            let start = self.blocks.address;
            self.put(self.index, [start as u32, (start >> 32) as u32, 0, LINK << 10 | TOGGLE]);
            self.index = 0;
            self.cycle ^= 1;
        }
    }

    /// Where the next block goes, together with its cycle.
    fn next(&self) -> u64 {
        (self.blocks.address + self.index as u64 * 16) | u64::from(self.cycle)
    }
}

/// How a transfer or command ended, and the bytes that were left over.
#[derive(Clone, Copy)]
struct Answer {
    code: u8,
    left: u32,
}

struct State {
    events: Buffer,
    index: usize,
    cycle: u32,
    /// The last answer for each endpoint of each slot.
    answers: Box<[[Option<Answer>; 32]; MOST_SLOTS + 1]>,
    /// Code and slot of the last command.
    command: Option<(u8, u8)>,
}

pub struct Controller {
    registers: Registers,
    running: u64,
    doorbells: u64,
    runtime: u64,
    port_count: u8,
    /// Bytes of one context: 32 or 64.
    context: usize,
    is_wide: bool,
    state: SpinLock<State>,
    commands: Mutex<Ring>,
    /// Addresses of the contexts of all devices.
    contexts: Buffer,
    /// Pages of devices that are gone.
    spare: SpinLock<Vec<Buffer>>,
    spare_data: SpinLock<Vec<Buffer>>,
    ports_changed: AtomicBool,
    gone: [AtomicBool; MOST_SLOTS + 1],
    /// Which interrupt it sends, if it does.
    pub interrupt: Option<usize>,
}

/// Where a device is plugged in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// The port of the controller, from 1.
    pub root: u8,
    /// Ports of the hubs in between, four bits each.
    pub route: u32,
    pub depth: u8,
    /// 1: 12 Mbit/s, 2: 1.5 Mbit/s, 3: 480 Mbit/s, 4 and more: USB 3.
    pub speed: u8,
    /// Slot and port of the fast hub that translates for a slow device.
    pub translator: Option<(u8, u8)>,
}

fn take_over(registers: Registers, capabilities: u32) {
    const LEGACY: u32 = 1;
    let mut at = u64::from(capabilities >> 16) * 4;
    // A broken list could go round in circles.
    for _ in 0..64 {
        if at == 0 || at + 8 > registers.size {
            return;
        }
        let head: u32 = registers.read(at);
        if head & 0xff == LEGACY {
            registers.write(at, head | 1 << 24);
            // Some firmware never lets go. Go on after a second anyway.
            let _ = wait_until(|| registers.read::<u32>(at) & 1 << 16 == 0);
            // The firmware gets no more interrupts, and old ones are cleared.
            let control: u32 = registers.read(at + 4);
            registers.write(at + 4, control & 0x1f_1fee | 0b111 << 29);
            return;
        }
        at = match head >> 8 & 0xff {
            0 => return,
            next => at + u64::from(next) * 4,
        };
    }
}

/// Starts a controller. Only start-up code may call this.
pub fn start(device: &PciDevice) -> Result<Arc<Controller>, Problem> {
    device.enable(&mut super::PciPorts);
    let fixed = Registers::map(device, 0, 0x20)?;
    let running = u64::from(fixed.read::<u32>(0) & 0xff);
    let (parameters, more): (u32, u32) = (fixed.read(4), fixed.read(8));
    let capabilities: u32 = fixed.read(0x10);
    let doorbells = u64::from(fixed.read::<u32>(0x14) & !0b11);
    let runtime = u64::from(fixed.read::<u32>(0x18) & !0b1_1111);
    if running < 0x20 || parameters == u32::MAX {
        return Err("it does not answer");
    }
    let port_count = (parameters >> 24) as u8;
    let slots = (parameters & 0xff).min(MOST_SLOTS as u32);
    let end = [
        running + PORTS + u64::from(port_count) * 16,
        doorbells + 4 * (MOST_SLOTS as u64 + 1),
        runtime + 0x40,
        u64::from(capabilities >> 16) * 4 + 0x400,
    ];
    let size = end.into_iter().max().unwrap_or(0);
    if size > 1 << 20 {
        return Err("its registers make no sense");
    }
    let registers = Registers::map(device, 0, size.next_multiple_of(PAGE as u64))?;
    take_over(registers, capabilities);

    let status = || registers.read::<u32>(running + STATUS);
    registers.write(running + COMMAND, registers.read::<u32>(running + COMMAND) & !RUN);
    wait_until(|| status() & HALTED != 0)?;
    registers.write(running + COMMAND, RESET);
    wait_until(|| {
        registers.read::<u32>(running + COMMAND) & RESET == 0 && status() & NOT_READY == 0
    })?;

    registers.write(running + CONFIGURE, slots);
    let is_wide = capabilities & 1 != 0;
    let page = || Buffer::new(PAGE);
    let (contexts, commands, events, table) = (page()?, page()?, page()?, page()?);
    // Memory that the controller wants for itself.
    let scratch = (more >> 21 & 0x1f) << 5 | more >> 27 & 0x1f;
    if scratch > 0 {
        let list = Buffer::new(scratch as usize * 8)?;
        for index in 0..scratch as usize {
            list.write(index * 8, page()?.address);
        }
        contexts.write(0, list.address);
    }
    let highest = [&contexts, &commands, &events, &table].map(|b| b.address).into_iter().max();
    if !is_wide && highest.unwrap_or(0) >> 32 != 0 {
        return Err("it cannot reach the memory it was given");
    }
    let write_64 = |at: u64, value: u64| {
        registers.write(at, value as u32);
        registers.write(at + 4, (value >> 32) as u32);
    };
    write_64(running + CONTEXTS, contexts.address);
    write_64(running + COMMAND_RING, commands.address | 1);
    // One table entry: address and number of blocks of the ring with events.
    table.write(0, events.address);
    table.write(8, RING as u64);
    registers.write(runtime + 0x28, 1u32);
    write_64(runtime + 0x38, events.address);
    write_64(runtime + 0x30, table.address);
    // At most 4,000 interrupts per second, in steps of 250 ns.
    registers.write(runtime + 0x24, 1000u32);
    let signal = Signal::connect_or_line(device);
    registers.write(runtime + 0x20, 0b11u32);
    let answers = alloc::vec![[None; 32]; MOST_SLOTS + 1].into_boxed_slice();
    let answers = answers.try_into().map_err(|_| "out of memory")?;
    registers.write(running + COMMAND, RUN | INTERRUPTS_ON);
    wait_until(|| status() & HALTED == 0)?;
    Ok(Arc::new(Controller {
        registers,
        running,
        doorbells,
        runtime,
        port_count,
        context: if capabilities & 1 << 2 != 0 { 64 } else { 32 },
        is_wide,
        state: SpinLock::new(State { events, index: 0, cycle: 1, answers, command: None }),
        commands: Mutex::new(Ring::new(commands)),
        contexts,
        spare: SpinLock::new(Vec::new()),
        spare_data: SpinLock::new(Vec::new()),
        ports_changed: AtomicBool::new(true),
        gone: [const { AtomicBool::new(false) }; MOST_SLOTS + 1],
        interrupt: signal.0,
    }))
}

/// Whether a device is a controller for this driver.
pub fn is_controller(device: &PciDevice) -> bool {
    (device.class, device.subclass, device.interface) == (0x0c, 0x03, 0x30)
}

impl Controller {
    /// Takes all events that have arrived and puts the answers in their places.
    pub fn look(&self) {
        let mut state = self.state.lock();
        let mut any = false;
        loop {
            let at = state.index * 16;
            let head: u32 = state.events.read(at + 12);
            if head & 1 != state.cycle {
                break;
            }
            any = true;
            let status: u32 = state.events.read(at + 8);
            let (code, slot) = ((status >> 24) as u8, (head >> 24) as usize);
            match head >> 10 & 0x3f {
                TRANSFER_EVENT if slot <= MOST_SLOTS => {
                    let endpoint = (head >> 16 & 0x1f) as usize;
                    let answer = Answer { code, left: status & 0xff_ffff };
                    state.answers[slot][endpoint] = Some(answer);
                }
                COMMAND_EVENT => state.command = Some((code, slot as u8)),
                PORT_EVENT => self.ports_changed.store(true, Ordering::Release),
                _ => {}
            }
            state.index += 1;
            if state.index == RING {
                state.index = 0;
                state.cycle ^= 1;
            }
        }
        if any {
            const BUSY: u64 = 1 << 3;
            let place = (state.events.address + state.index as u64 * 16) | BUSY;
            // More interrupts from here on.
            const NOTICED: u32 = 1 << 3;
            self.registers.write(self.running + STATUS, NOTICED);
            self.registers.write(self.runtime + 0x20, 0b11u32);
            self.registers.write(self.runtime + 0x38, place as u32);
            self.registers.write(self.runtime + 0x3c, (place >> 32) as u32);
        }
    }

    pub fn are_ports_changed(&self) -> bool {
        self.ports_changed.load(Ordering::Acquire)
    }

    /// The same, and starts anew.
    pub fn have_ports_changed(&self) -> bool {
        self.ports_changed.swap(false, Ordering::Acquire)
    }

    fn ring_bell(&self, slot: u8, endpoint: u8) {
        self.registers.write(self.doorbells + u64::from(slot) * 4, u32::from(endpoint));
    }

    /// Carries out a command. Returns the slot it is about.
    fn command(&self, mut block: [u32; 4], kind: u32) -> Result<u8, Failure> {
        let mut ring = self.commands.lock();
        self.state.lock().command = None;
        block[3] |= kind << 10;
        ring.push(block);
        self.ring_bell(0, 0);
        let answer = Signal(None).wait(|| {
            self.look();
            self.state.lock().command.take()
        });
        match answer {
            Some((SUCCESS, slot)) => Ok(slot),
            Some(_) => Err(Failure::Refused),
            None => Err(Failure::Broken),
        }
    }

    fn page(&self) -> Result<Buffer, Failure> {
        if let Some(page) = self.spare.lock().pop() {
            page.copy_from(&[0; PAGE]);
            return Ok(page);
        }
        let page = Buffer::new(PAGE).map_err(|_| Failure::Broken)?;
        if !self.is_wide && page.address >> 32 != 0 {
            return Err(Failure::Broken);
        }
        Ok(page)
    }

    // Ports.

    pub fn ports(&self) -> core::ops::RangeInclusive<u8> {
        1..=self.port_count
    }

    fn port(&self, port: u8) -> u64 {
        self.running + PORTS + u64::from(port - 1) * 16
    }

    fn port_status(&self, port: u8) -> u32 {
        self.registers.read(self.port(port))
    }

    /// Writes to a port without clearing anything by accident.
    fn set_port(&self, port: u8, bits: u32) {
        let kept = self.port_status(port) & (POWER | 0b11 << 14 | 0b111 << 25);
        self.registers.write(self.port(port), kept | bits);
    }

    pub fn is_connected(&self, port: u8) -> bool {
        self.port_status(port) & CONNECTED != 0
    }

    /// Whether something was plugged in or pulled out since the last call.
    pub fn has_connection_changed(&self, port: u8) -> bool {
        let status = self.port_status(port);
        self.set_port(port, status & CHANGES);
        status & 1 << 17 != 0
    }

    pub fn turn_on(&self, port: u8) {
        if self.port_status(port) & POWER == 0 {
            self.set_port(port, POWER);
        }
    }

    /// Resets the device in a port. Returns its speed.
    pub fn reset_port(&self, port: u8) -> Result<u8, Failure> {
        // Devices for USB 3 are ready by themselves.
        if self.port_status(port) & ENABLED == 0 {
            self.set_port(port, PORT_RESET);
            let done = || {
                let status = self.port_status(port);
                status & PORT_RESET == 0 && status & ENABLED != 0
            };
            wait_until(done).map_err(|_| Failure::Broken)?;
        }
        self.set_port(port, CHANGES & !(1 << 17));
        // The device may rest for a moment after a reset.
        crate::sched::sleep(10_000);
        Ok((self.port_status(port) >> 10 & 0xf) as u8)
    }

    /// Makes everything fail that still wants something from a slot.
    pub fn forget(&self, slot: u8) {
        self.gone[usize::from(slot)].store(true, Ordering::Release);
    }

    pub fn is_gone(&self, slot: u8) -> bool {
        self.gone[usize::from(slot)].load(Ordering::Acquire)
    }
}

/// A device that has an address.
pub struct Device {
    controller: Arc<Controller>,
    pub slot: u8,
    pub place: Place,
    input: Buffer,
    /// The controller writes here.
    output: Option<Buffer>,
    small: Buffer,
    rings: [Option<Ring>; 32],
    /// Nobody knows yet whether it works.
    pub is_new: bool,
}

impl Device {
    /// Gives a device in a port its address.
    pub fn open(controller: &Arc<Controller>, place: Place) -> Result<Self, Failure> {
        let slot = controller.command([0; 4], ENABLE_SLOT)?;
        if slot == 0 || usize::from(slot) > MOST_SLOTS {
            return Err(Failure::Broken);
        }
        controller.gone[usize::from(slot)].store(false, Ordering::Release);
        let mut device = Self {
            controller: controller.clone(),
            slot,
            place,
            input: controller.page()?,
            output: Some(controller.page()?),
            small: controller.page()?,
            rings: [const { None }; 32],
            is_new: true,
        };
        let contexts = &controller.contexts;
        let output = device.output.as_ref().map_or(0, |output| output.address);
        contexts.write(usize::from(slot) * 8, output);
        let packet = match place.speed {
            1 | 2 => 8,
            3 => 64,
            _ => 512,
        };
        device.describe_slot(1, None);
        device.add_endpoint(1, 4, packet, 0, 0)?;
        device.input.write(4, 0b11u32);
        device.tell(ADDRESS_DEVICE)?;
        crate::sched::sleep(2_000);
        Ok(device)
    }

    /// Fills in what concerns the whole device. `hub` has the number of ports
    /// and the time that its translator needs.
    fn describe_slot(&self, entries: u32, hub: Option<(u8, u8)>) {
        let at = self.controller.context;
        let Place { root, route, speed, translator, .. } = self.place;
        let is_hub = u32::from(hub.is_some()) << 26;
        let (ports, think) = hub.unwrap_or((0, 0));
        self.input.write(at, route | u32::from(speed) << 20 | is_hub | entries << 27);
        self.input.write(at + 4, u32::from(root) << 16 | u32::from(ports) << 24);
        let (slot, port) = translator.unwrap_or((0, 0));
        let third = u32::from(slot) | u32::from(port) << 8 | u32::from(think) << 16;
        self.input.write(at + 8, third);
    }

    /// Prepares an endpoint. The next command to the controller uses it.
    fn add_endpoint(
        &mut self,
        index: u8,
        kind: u32,
        packet: u16,
        interval: u8,
        burst: u8,
    ) -> Result<(), Failure> {
        let ring = Ring::new(self.controller.page()?);
        let at = self.controller.context * (usize::from(index) + 1);
        self.input.write(at, u32::from(interval) << 16);
        let sizes = 3 << 1 | kind << 3 | u32::from(burst) << 8 | u32::from(packet) << 16;
        self.input.write(at + 4, sizes);
        self.input.write(at + 8, ring.next() as u32);
        self.input.write(at + 12, (ring.next() >> 32) as u32);
        // An average, for its plans, and the most in one interval.
        let most = u32::from(packet) * (u32::from(burst) + 1);
        self.input.write(at + 16, u32::from(packet) | if interval > 0 { most << 16 } else { 0 });
        self.rings[usize::from(index)] = Some(ring);
        Ok(())
    }

    /// Gives the controller the prepared description.
    fn tell(&self, kind: u32) -> Result<(), Failure> {
        let address = self.input.address;
        let block = [address as u32, (address >> 32) as u32, 0, u32::from(self.slot) << 24];
        self.controller.command(block, kind).map(|_| ())
    }

    /// Whether it was pulled out. The controller says nothing about transfers to
    /// such a device, so this also looks at the port.
    pub fn is_gone(&self) -> bool {
        const CHANGED: u32 = 1 << 17;
        let port = self.controller.port_status(self.place.root);
        if port & (CONNECTED | CHANGED) != CONNECTED {
            self.controller.forget(self.slot);
        }
        self.controller.is_gone(self.slot)
    }

    fn take_answer(&self, endpoint: u8) -> Option<Answer> {
        self.controller.look();
        self.controller.state.lock().answers[usize::from(self.slot)][usize::from(endpoint)].take()
    }

    /// Starts something and forgets older answers.
    fn push(&mut self, endpoint: u8, blocks: &[[u32; 4]]) -> Result<(), Failure> {
        let ring = self.rings[usize::from(endpoint)].as_mut().ok_or(Failure::Refused)?;
        let _ = self.controller.state.lock().answers[usize::from(self.slot)][usize::from(endpoint)]
            .take();
        blocks.iter().for_each(|&block| ring.push(block));
        self.controller.ring_bell(self.slot, endpoint);
        Ok(())
    }

    /// Waits for what `push` has started. Returns the bytes left over.
    fn finish(&mut self, endpoint: u8) -> Result<u32, Failure> {
        let mut is_gone = false;
        let mut looks = 0u32;
        let answer = Signal(None).wait(|| {
            if let Some(answer) = self.take_answer(endpoint) {
                return Some(Some(answer));
            }
            looks += 1;
            // Looking at the port takes a virtual machine quite long.
            is_gone = if looks.is_multiple_of(64) {
                self.is_gone()
            } else {
                self.controller.is_gone(self.slot)
            };
            is_gone.then_some(None)
        });
        match answer.flatten() {
            Some(Answer { code: SUCCESS | SHORT, left }) => Ok(left),
            _ if is_gone => Err(Failure::Gone),
            Some(Answer { code, .. }) => {
                self.recover(endpoint, RESET_ENDPOINT)?;
                Err(if code == STALL { Failure::Refused } else { Failure::Broken })
            }
            None if self.is_new => {
                // It was probably pulled out of a hub. Do not wait again and
                // again. Whoever plugs it in gets another try.
                self.controller.forget(self.slot);
                Err(Failure::Gone)
            }
            None => {
                self.recover(endpoint, STOP_ENDPOINT)?;
                Err(Failure::Broken)
            }
        }
    }

    /// Makes an endpoint usable again, without what was waiting there.
    fn recover(&mut self, endpoint: u8, how: u32) -> Result<(), Failure> {
        let which = u32::from(self.slot) << 24 | u32::from(endpoint) << 16;
        // An endpoint that is in another state than expected refuses. The next
        // command shows whether it works.
        let _ = self.controller.command([0, 0, 0, which], how);
        let ring = self.rings[usize::from(endpoint)].as_ref().ok_or(Failure::Refused)?;
        let next = ring.next();
        let block = [next as u32, (next >> 32) as u32, 0, which];
        self.controller.command(block, SET_PLACE).map(|_| ())
    }

    /// A request on the first endpoint. `data` holds what goes out or receives
    /// what comes in, and has the length from the request.
    pub fn request(&mut self, request: Request, data: &mut [u8]) -> Result<(), Failure> {
        const IMMEDIATE: u32 = 1 << 6;
        const INPUT: u32 = 1 << 16;
        let length = data.len().min(PAGE);
        if length != usize::from(request.length) {
            return Err(Failure::Refused);
        }
        let is_input = request.is_answer();
        let number = request.to_number();
        let kind = match (length, is_input) {
            (0, _) => 0,
            (_, false) => 2,
            (_, true) => 3,
        };
        let mut blocks = Vec::with_capacity(3);
        let setup = SETUP << 10 | IMMEDIATE | kind << 16;
        blocks.push([number as u32, (number >> 32) as u32, 8, setup]);
        if length > 0 {
            if !is_input {
                self.small.copy_from(&data[..length]);
            }
            let address = self.small.address;
            let head = DATA_STAGE << 10 | if is_input { INPUT } else { 0 };
            blocks.push([address as u32, (address >> 32) as u32, length as u32, head]);
        }
        let back = if length > 0 && is_input { 0 } else { INPUT };
        blocks.push([0, 0, 0, STATUS_STAGE << 10 | INTERRUPT_AT_END | back]);
        self.push(1, &blocks)?;
        self.finish(1)?;
        if is_input {
            self.small.copy_to(&mut data[..length]);
        }
        Ok(())
    }

    /// Old devices only tell the size of their packets in their first answer.
    pub fn set_first_packet(&mut self, packet: u8) -> Result<(), Failure> {
        let at = self.controller.context * 2 + 4;
        let sizes: u32 = self.input.read(at);
        if self.place.speed > 2 || u32::from(packet) == sizes >> 16 {
            return Ok(());
        }
        if ![8, 16, 32, 64].contains(&packet) {
            return Err(Failure::Broken);
        }
        self.input.write(at, sizes & 0xffff | u32::from(packet) << 16);
        self.input.write(4, 0b10u32);
        self.tell(EVALUATE)
    }

    /// Makes endpoints usable, and tells the controller about a hub.
    pub fn configure(
        &mut self,
        endpoints: &[Endpoint],
        hub: Option<(u8, u8)>,
    ) -> Result<(), Failure> {
        let mut flags = 1u32;
        let last = endpoints.iter().map(Endpoint::index).max().unwrap_or(1);
        for endpoint in endpoints {
            let kind = match (endpoint.transfer, endpoint.is_input()) {
                (Transfer::Bulk, false) => 2,
                (Transfer::Bulk, true) => 6,
                (Transfer::Interrupt, true) => 7,
                _ => return Err(Failure::Refused),
            };
            let interval = match (endpoint.transfer, self.place.speed) {
                (Transfer::Bulk, _) => 0,
                // Milliseconds become powers of two in steps of 125 µs.
                (_, 1 | 2) => 3 + endpoint.interval.max(1).ilog2().min(7) as u8,
                _ => endpoint.interval.clamp(1, 16) - 1,
            };
            let burst = if self.place.speed >= 4 { endpoint.burst } else { 0 };
            self.add_endpoint(endpoint.index(), kind, endpoint.packet, interval, burst)?;
            flags |= 1 << endpoint.index();
        }
        self.input.write(0, 0u32);
        self.input.write(4, flags);
        self.describe_slot(u32::from(last), hub);
        self.tell(CONFIGURE_ENDPOINTS)
    }

    /// Moves data between an endpoint and a buffer. Returns how much it was.
    pub fn transfer(&mut self, endpoint: u8, data: &Data, length: usize) -> Result<usize, Failure> {
        let address = data.address();
        let head = NORMAL << 10 | INTERRUPT_AT_END | 1 << 2;
        let length = length.min(DATA);
        self.push(endpoint, &[[address as u32, (address >> 32) as u32, length as u32, head]])?;
        self.finish(endpoint).map(|left| length - (left as usize).min(length))
    }

    /// Lets an endpoint go on after it has refused something.
    pub fn clear_halt(&mut self, endpoint: Endpoint) -> Result<(), Failure> {
        self.request(Request::clear_halt(endpoint.address), &mut [])
    }

    /// Asks for the next report. `take_report` gets it.
    pub fn ask_for_report(&mut self, endpoint: &Endpoint, page: &Buffer) -> Result<(), Failure> {
        let address = page.address;
        let head = NORMAL << 10 | INTERRUPT_AT_END | 1 << 2;
        let block = [address as u32, (address >> 32) as u32, endpoint.packet.into(), head];
        self.push(endpoint.index(), &[block])
    }

    /// The length of a report that has arrived.
    pub fn take_report(&mut self, endpoint: &Endpoint) -> Option<Result<usize, Failure>> {
        let answer = self.take_answer(endpoint.index())?;
        Some(match answer.code {
            SUCCESS | SHORT => {
                Ok(usize::from(endpoint.packet).saturating_sub(answer.left as usize))
            }
            _ if self.is_gone() => Err(Failure::Gone),
            _ => self.recover(endpoint.index(), RESET_ENDPOINT).and(Err(Failure::Broken)),
        })
    }

    pub fn page(&self) -> Result<Buffer, Failure> {
        self.controller.page()
    }

    pub fn return_page(&self, page: Buffer) {
        self.controller.spare.lock().push(page);
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let block = [0, 0, 0, u32::from(self.slot) << 24];
        if self.controller.command(block, DISABLE_SLOT).is_err() {
            // The controller may still use the memory, so it stays reserved.
            return;
        }
        self.controller.contexts.write(usize::from(self.slot) * 8, 0u64);
        let mut spare = self.controller.spare.lock();
        let take = |buffer: &mut Buffer| core::mem::replace(buffer, Buffer { address: 0, size: 0 });
        spare.push(take(&mut self.input));
        spare.push(take(&mut self.small));
        spare.extend(self.output.take());
        spare.extend(self.rings.iter_mut().filter_map(Option::take).map(|ring| ring.blocks));
    }
}

/// Memory for large transfers. It must not cross a border of 64 KB.
pub struct Data {
    memory: Buffer,
    start: usize,
    controller: Arc<Controller>,
}

impl Drop for Data {
    fn drop(&mut self) {
        let memory = core::mem::replace(&mut self.memory, Buffer { address: 0, size: 0 });
        self.controller.spare_data.lock().push(memory);
    }
}

impl Data {
    pub const SIZE: usize = DATA;

    pub fn new(device: &Device) -> Result<Self, Problem> {
        let controller = device.controller.clone();
        let spare = controller.spare_data.lock().pop();
        let memory = match spare {
            Some(memory) => memory,
            None => Buffer::new(2 * DATA)?,
        };
        if !controller.is_wide && (memory.address + 2 * DATA as u64) >> 32 != 0 {
            return Err("it cannot reach the memory it was given");
        }
        let start = memory.address.next_multiple_of(DATA as u64) - memory.address;
        Ok(Self { memory, start: start as usize, controller })
    }

    fn address(&self) -> u64 {
        self.memory.address + self.start as u64
    }

    pub fn copy_from(&self, bytes: &[u8]) {
        self.memory.copy_part_from(self.start, &bytes[..bytes.len().min(DATA)]);
    }

    pub fn copy_to(&self, bytes: &mut [u8]) {
        let length = bytes.len().min(DATA);
        self.memory.copy_part_to(self.start, &mut bytes[..length]);
    }
}
