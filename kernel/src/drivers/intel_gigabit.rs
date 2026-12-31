//! Network cards of Intel's newer family: 82576, I350, I210 and I211, which many
//! mainboards have.

use alloc::boxed::Box;
use core::sync::atomic::{Ordering, fence};

use luxe_abi::LONGEST_FRAME;
use luxe_pci::Device;

use super::{Buffer, FoundCard, NetworkCard, PciPorts, Problem, Registers, Signal, wait_until};
use crate::sched;

pub const CARDS: [u16; 14] = [
    0x10c9, 0x10e6, 0x10e7, 0x1526, 0x1521, 0x1522, 0x1533, 0x1534, 0x1536, 0x1537, 0x1538, 0x1539,
    0x157b, 0x157c,
];

const CONTROL: u64 = 0x0000;
const STATUS: u64 = 0x0008;
const CABLE: u64 = 0x0020;
const RECEIVE_CONTROL: u64 = 0x0100;
const SEND_CONTROL: u64 = 0x0400;
const INTERRUPT_REASONS: u64 = 0x1500;
const INTERRUPTS_ON: u64 = 0x1508;
const INTERRUPTS_OFF: u64 = 0x150c;
/// New frames, too few buffers, and the cable.
const WANTED: u32 = 1 << 2 | 1 << 4 | 1 << 7;
const ADDRESS_LOW: u64 = 0x5400;
const ADDRESS_HIGH: u64 = 0x5404;

/// The first queue for each direction, and registers in it.
const RECEIVE_QUEUE: u64 = 0xc000;
const SEND_QUEUE: u64 = 0xe000;
const LENGTH: u64 = 0x08;
const KIND: u64 = 0x0c;
const FIRST: u64 = 0x10;
const LAST: u64 = 0x18;
const QUEUE_CONTROL: u64 = 0x28;
const QUEUE_ON: u32 = 1 << 25;

const RESET: u32 = 1 << 26;
const LINK_UP: u32 = 1 << 6;
const CONNECTED: u32 = 1 << 1;

const ENTRIES: usize = 256;
const ROOM: usize = 2048;
const SEND_LIST_AT: usize = ENTRIES * 16;

struct Card {
    registers: Registers,
    address: [u8; 6],
    incoming: Buffer,
    outgoing: Buffer,
    /// Descriptions of the buffers: first the incoming, then the outgoing ones.
    lists: Buffer,
    next_incoming: usize,
    next_outgoing: usize,
}

pub fn start(device: &Device) -> Result<FoundCard, Problem> {
    device.enable(&mut PciPorts);
    let r = Registers::map(device, 0, 0x1_0000)?;
    r.write(INTERRUPTS_OFF, u32::MAX);
    r.write(CONTROL, r.read::<u32>(CONTROL) | RESET);
    sched::sleep(5_000);
    wait_until(|| r.read::<u32>(CONTROL) & RESET == 0)?;
    r.write(INTERRUPTS_OFF, u32::MAX);
    let _: u32 = r.read(INTERRUPT_REASONS);
    r.write(CONTROL, r.read::<u32>(CONTROL) | LINK_UP);

    find_speed(r);

    // The card loads its address from its own memory.
    let [a, b, c, d] = r.read::<u32>(ADDRESS_LOW).to_le_bytes();
    let [e, f, ..] = r.read::<u32>(ADDRESS_HIGH).to_le_bytes();
    let address = [a, b, c, d, e, f];
    if address == [0; 6] || address[0] & 1 != 0 {
        return Err("it has no usable address");
    }
    let mut card = Card {
        registers: r,
        address,
        incoming: Buffer::new(ENTRIES * ROOM)?,
        outgoing: Buffer::new(ENTRIES * ROOM)?,
        lists: Buffer::new(2 * ENTRIES * 16)?,
        next_incoming: 0,
        next_outgoing: 0,
    };
    for index in 0..ENTRIES {
        card.offer(index);
        // Done, so that it counts as free.
        card.lists.write(SEND_LIST_AT + index * 16 + 12, 1u32);
    }
    for (queue, offset) in [(RECEIVE_QUEUE, 0), (SEND_QUEUE, SEND_LIST_AT)] {
        let at = card.lists.address + offset as u64;
        r.write(queue, at as u32);
        r.write(queue + 4, (at >> 32) as u32);
        r.write(queue + LENGTH, (ENTRIES * 16) as u32);
        r.write(queue + FIRST, 0u32);
        r.write(queue + LAST, 0u32);
    }
    // Buffers of 2 KB, and the newer kind of description for one buffer each.
    r.write(RECEIVE_QUEUE + KIND, 2u32 | 1 << 25);
    for (queue, control, value) in [
        // For everyone too, and without the checksum.
        (RECEIVE_QUEUE, RECEIVE_CONTROL, 1u32 << 1 | 1 << 15 | 1 << 26),
        // Short frames are filled up.
        (SEND_QUEUE, SEND_CONTROL, 1 << 1 | 1 << 3 | 15 << 4),
    ] {
        r.write(control, value);
        r.write(queue + QUEUE_CONTROL, r.read::<u32>(queue + QUEUE_CONTROL) | QUEUE_ON);
        wait_until(|| r.read::<u32>(queue + QUEUE_CONTROL) & QUEUE_ON != 0)?;
    }
    card.registers.write(RECEIVE_QUEUE + LAST, ENTRIES as u32 - 1);
    let signal = Signal::connect_line(device);
    Ok(FoundCard { kind: "Intel", card: Box::new(card), interrupt: signal.0 })
}

/// Lets the part that drives the cable agree on a speed with the other side. That
/// goes on for a second or two after the start.
fn find_speed(r: Registers) {
    /// The part answers at this address, and this is its first register.
    const FIRST_REGISTER: u32 = 1 << 21;
    const WRITE: u32 = 1 << 26;
    const READY: u32 = 1 << 28;
    const AGREE_NOW: u32 = 1 << 12 | 1 << 9;
    r.write(CABLE, AGREE_NOW | FIRST_REGISTER | WRITE);
    // Without an answer, the card does this on its own or not at all.
    let _ = wait_until(|| r.read::<u32>(CABLE) & READY != 0);
}

impl Card {
    /// Describes an empty buffer to the card.
    fn offer(&mut self, index: usize) {
        self.lists.write(index * 16, self.incoming.address + (index * ROOM) as u64);
        self.lists.write(index * 16 + 8, 0u64);
    }

    /// Done, and the end of a frame.
    fn state(&self) -> u32 {
        self.lists.read(self.next_incoming * 16 + 8)
    }
}

impl NetworkCard for Card {
    fn calm(&mut self, more: bool) {
        self.registers.write(if more { INTERRUPTS_ON } else { INTERRUPTS_OFF }, WANTED);
        // Reading clears the reasons.
        let _: u32 = self.registers.read(INTERRUPT_REASONS);
    }

    fn address(&self) -> [u8; 6] {
        self.address
    }

    fn is_connected(&self) -> bool {
        self.registers.read::<u32>(STATUS) & CONNECTED != 0
    }

    fn has_frame(&self) -> bool {
        self.state() & 1 != 0
    }

    fn receive(&mut self, into: &mut [u8; LONGEST_FRAME]) -> Option<usize> {
        const ERRORS: u32 = 1 << 31;
        loop {
            let state = self.state();
            if state & 1 == 0 {
                return None;
            }
            fence(Ordering::SeqCst);
            let index = self.next_incoming;
            let length = usize::from(self.lists.read::<u16>(index * 16 + 12));
            let is_good = state & 0b10 != 0 && state & ERRORS == 0 && length <= LONGEST_FRAME;
            if is_good {
                self.incoming.copy_part_to(index * ROOM, &mut into[..length]);
            }
            self.offer(index);
            fence(Ordering::SeqCst);
            self.registers.write(RECEIVE_QUEUE + LAST, index as u32);
            self.next_incoming = (index + 1) % ENTRIES;
            if is_good {
                return Some(length);
            }
        }
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        const DATA: u32 = 0b11 << 20 | 1 << 29;
        const END_OF_FRAME: u32 = 1 << 24;
        const ADD_CHECKSUM: u32 = 1 << 25;
        const REPORT: u32 = 1 << 27;
        let index = self.next_outgoing;
        let at = SEND_LIST_AT + index * 16;
        if self.lists.read::<u32>(at + 12) & 1 == 0 {
            return false;
        }
        self.outgoing.copy_part_from(index * ROOM, frame);
        // The card has written its answer over all of it.
        self.lists.write(at, self.outgoing.address + (index * ROOM) as u64);
        let length = frame.len() as u32;
        self.lists.write(at + 12, length << 14);
        self.lists.write(at + 8, length | DATA | END_OF_FRAME | ADD_CHECKSUM | REPORT);
        self.next_outgoing = (index + 1) % ENTRIES;
        fence(Ordering::SeqCst);
        self.registers.write(SEND_QUEUE + LAST, self.next_outgoing as u32);
        true
    }
}
