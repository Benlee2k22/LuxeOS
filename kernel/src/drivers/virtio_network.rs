//! Virtio network cards, made for virtual machines.

use alloc::boxed::Box;
use core::sync::atomic::{Ordering, fence};

use luxe_abi::LONGEST_FRAME;
use luxe_pci::Device;

use super::virtio::Transport;
use super::{Buffer, FoundCard, NetworkCard, Problem, Registers, Signal};

/// The device knows its own address.
const HAS_ADDRESS: u32 = 1 << 5;
/// The device tells whether a cable is plugged in.
const HAS_STATUS: u32 = 1 << 16;

const RECEIVE: u16 = 0;
const SEND: u16 = 1;
/// More than fit into the window of a TCP connection, or bursts would get lost.
const ENTRIES: u16 = 256;
/// Comes before every frame. All zeros means: nothing special.
const HEADER: usize = 12;
const ROOM: usize = 2048;

const AVAILABLE_AT: usize = 0x1000;
const USED_AT: usize = 0x2000;

/// A queue with one buffer for each entry.
struct Queue {
    control: Buffer,
    frames: Buffer,
    notify: Registers,
    number: u16,
    /// Entries given to the device, and those that came back.
    given: u16,
    returned: u16,
}

impl Queue {
    fn new(transport: &Transport, number: u16) -> Result<Self, Problem> {
        let control = Buffer::new(0x3000)?;
        let frames = Buffer::new(usize::from(ENTRIES) * ROOM)?;
        // Neither queue sleeps for its own interrupt, and only one has any.
        let vector = if number == RECEIVE { 0 } else { u16::MAX };
        let places = [0, AVAILABLE_AT, USED_AT];
        let notify = transport.add_queue(number, ENTRIES, vector, &control, places)?;
        Ok(Self { control, frames, notify, number, given: 0, returned: 0 })
    }

    /// Hands one entry with its buffer to the device.
    fn give(&mut self, entry: u16, length: usize) {
        let at = usize::from(entry) * 16;
        self.control.write(at, self.frames.address + (usize::from(entry) * ROOM) as u64);
        self.control.write(at + 8, length as u32);
        self.control.write(at + 12, if self.number == RECEIVE { 2u16 } else { 0 });
        self.control.write(at + 14, 0u16);
        let slot = usize::from(self.given % ENTRIES);
        self.control.write(AVAILABLE_AT + 4 + slot * 2, entry);
        self.given = self.given.wrapping_add(1);
        fence(Ordering::SeqCst);
        self.control.write(AVAILABLE_AT + 2, self.given);
        fence(Ordering::SeqCst);
    }

    fn has_returned(&self) -> bool {
        self.control.read::<u16>(USED_AT + 2) != self.returned
    }

    /// Takes an entry back. Returns it with the length that the device wrote.
    fn take_back(&mut self) -> Option<(u16, usize)> {
        if !self.has_returned() {
            return None;
        }
        fence(Ordering::SeqCst);
        let at = USED_AT + 4 + usize::from(self.returned % ENTRIES) * 8;
        self.returned = self.returned.wrapping_add(1);
        // The device could write anything here.
        let entry = self.control.read::<u32>(at) as u16 % ENTRIES;
        Some((entry, self.control.read::<u32>(at + 4) as usize))
    }
}

struct VirtioCard {
    settings: Registers,
    has_status: bool,
    address: [u8; 6],
    incoming: Queue,
    outgoing: Queue,
}

pub fn start(device: &Device) -> Result<FoundCard, Problem> {
    let transport = Transport::open(device, HAS_ADDRESS | HAS_STATUS)?;
    if transport.features & HAS_ADDRESS == 0 {
        return Err("it has no address");
    }
    let settings = transport.settings;
    let mut address = [0; 6];
    for (offset, byte) in address.iter_mut().enumerate() {
        *byte = settings.read(offset as u64);
    }
    let signal = Signal::connect(device);
    let mut incoming = Queue::new(&transport, RECEIVE)?;
    let outgoing = Queue::new(&transport, SEND)?;
    (0..ENTRIES).for_each(|entry| incoming.give(entry, ROOM));
    transport.go();
    incoming.notify.write(0, RECEIVE);
    let has_status = transport.features & HAS_STATUS != 0;
    let card = VirtioCard { settings, has_status, address, incoming, outgoing };
    Ok(FoundCard { kind: "Virtio", card: Box::new(card), interrupt: signal.0 })
}

impl NetworkCard for VirtioCard {
    fn address(&self) -> [u8; 6] {
        self.address
    }

    fn is_connected(&self) -> bool {
        !self.has_status || self.settings.read::<u16>(6) & 1 != 0
    }

    fn has_frame(&self) -> bool {
        self.incoming.has_returned()
    }

    fn receive(&mut self, into: &mut [u8; LONGEST_FRAME]) -> Option<usize> {
        let (entry, length) = self.incoming.take_back()?;
        let length = length.saturating_sub(HEADER).min(LONGEST_FRAME);
        let start = usize::from(entry) * ROOM + HEADER;
        self.incoming.frames.copy_part_to(start, &mut into[..length]);
        self.incoming.give(entry, ROOM);
        self.incoming.notify.write(0, RECEIVE);
        Some(length)
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        while self.outgoing.take_back().is_some() {}
        if self.outgoing.given.wrapping_sub(self.outgoing.returned) >= ENTRIES {
            return false;
        }
        // Entries come back in the order in which they were given.
        let entry = self.outgoing.given % ENTRIES;
        let start = usize::from(entry) * ROOM;
        self.outgoing.frames.copy_part_from(start, &[0; HEADER]);
        self.outgoing.frames.copy_part_from(start + HEADER, frame);
        self.outgoing.give(entry, HEADER + frame.len());
        self.outgoing.notify.write(0, SEND);
        true
    }
}

const _: () = assert!(HEADER + LONGEST_FRAME <= ROOM);
