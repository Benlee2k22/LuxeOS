//! Network cards of Realtek: RTL8139C+ and the RTL8168 family (RTL8111), which
//! most PCs have.
//!
//! Both use the same lists. Only the older one can be tried in a virtual machine.

use alloc::boxed::Box;
use core::sync::atomic::{Ordering, fence};

use luxe_abi::LONGEST_FRAME;
use luxe_pci::Device;

use super::{
    Buffer, FoundCard, NetworkCard, PciPorts, Problem, Registers, Signal, read_config, wait_until,
};
use crate::kinfo;

pub const OLD: u16 = 0x8139;
pub const NEW: [u16; 3] = [0x8168, 0x8161, 0x8136];

const ADDRESS: u64 = 0x00;
const GROUPS: u64 = 0x08;
const SEND_LIST: u64 = 0x20;
const COMMAND: u64 = 0x37;
const INTERRUPTS_ON: u64 = 0x3c;
const INTERRUPT_REASONS: u64 = 0x3e;
const SEND_SETTINGS: u64 = 0x40;
const RECEIVE_SETTINGS: u64 = 0x44;
const PROTECTION: u64 = 0x50;
const LONGEST: u64 = 0xda;
const MODE: u64 = 0xe0;
const RECEIVE_LIST: u64 = 0xe4;

const RESET: u8 = 1 << 4;
const RECEIVE: u8 = 1 << 3;
const SEND: u8 = 1 << 2;

/// In the first number of a description.
const CARDS_TURN: u32 = 1 << 31;
const LAST_ENTRY: u32 = 1 << 30;
const WHOLE_FRAME: u32 = 0b11 << 28;

/// More are not possible with the older cards.
const ENTRIES: usize = 64;
const ROOM: usize = 2048;
const SEND_LIST_AT: usize = ENTRIES * 16;

struct Card {
    registers: Registers,
    is_new: bool,
    address: [u8; 6],
    incoming: Buffer,
    outgoing: Buffer,
    lists: Buffer,
    next_incoming: usize,
    next_outgoing: usize,
}

pub fn start(device: &Device) -> Result<FoundCard, Problem> {
    let is_new = device.id != OLD;
    // The first ones cannot use lists.
    if !is_new && read_config(device, 0x08) & 0xff < 0x20 {
        return Err("this version of the card is too old");
    }
    device.enable(&mut PciPorts);
    let r = Registers::map(device, if is_new { 2 } else { 1 }, 0x100)?;
    r.write(COMMAND, RESET);
    wait_until(|| r.read::<u8>(COMMAND) & RESET == 0)?;
    let address: [u8; 6] = core::array::from_fn(|index| r.read(ADDRESS + index as u64));
    if address == [0; 6] || address[0] & 1 != 0 {
        return Err("it has no usable address");
    }
    let mut card = Card {
        registers: r,
        is_new,
        address,
        incoming: Buffer::new(ENTRIES * ROOM)?,
        outgoing: Buffer::new(ENTRIES * ROOM)?,
        lists: Buffer::new(2 * ENTRIES * 16)?,
        next_incoming: 0,
        next_outgoing: 0,
    };
    (0..ENTRIES).for_each(|index| card.offer(index));
    // The settings can be written only between these two.
    r.write(PROTECTION, 0xc0u8);
    // Lists for both directions, and addresses above 4 GB for the older ones.
    let mode: u16 = r.read(MODE);
    r.write(MODE, if is_new { mode } else { 0b1_0011 });
    let write_64 = |at: u64, value: u64| {
        // The upper half first, because the lower one takes effect.
        r.write(at + 4, (value >> 32) as u32);
        r.write(at, value as u32);
    };
    write_64(SEND_LIST, card.lists.address + SEND_LIST_AT as u64);
    write_64(RECEIVE_LIST, card.lists.address);
    if is_new {
        r.write(LONGEST, 0x0600u16);
    }
    r.write(COMMAND, SEND | RECEIVE);
    // Transfers of any length, and the usual gaps between frames.
    r.write(SEND_SETTINGS, 0b11u32 << 24 | 0b111 << 8);
    // For this card and for everyone, handed over as soon as they are complete.
    r.write(RECEIVE_SETTINGS, 0b111u32 << 13 | 0b111 << 8 | 0b1010);
    r.write(GROUPS, 0u32);
    r.write(GROUPS + 4, 0u32);
    r.write(PROTECTION, 0u8);

    r.write(INTERRUPT_REASONS, u16::MAX);
    let signal = Signal::connect_line(device);
    if is_new {
        kinfo!("network: this Realtek card was never tried with Luxe OS before");
    }
    Ok(FoundCard { kind: "Realtek", card: Box::new(card), interrupt: signal.0 })
}

impl Card {
    /// Marks the last entry of a list.
    fn mark(index: usize) -> u32 {
        if index == ENTRIES - 1 { LAST_ENTRY } else { 0 }
    }

    /// Describes an empty buffer to the card.
    fn offer(&mut self, index: usize) {
        let at = index * 16;
        self.lists.write(at + 4, 0u32);
        self.lists.write(at + 8, self.incoming.address + (index * ROOM) as u64);
        fence(Ordering::SeqCst);
        self.lists.write(at, CARDS_TURN | Self::mark(index) | ROOM as u32);
    }

    fn state(&self) -> u32 {
        self.lists.read(self.next_incoming * 16)
    }
}

impl NetworkCard for Card {
    fn calm(&mut self, more: bool) {
        // Frames that came, were damaged or lost, and the cable.
        self.registers.write(INTERRUPTS_ON, if more { 0b11_0011u16 } else { 0 });
        let reasons: u16 = self.registers.read(INTERRUPT_REASONS);
        self.registers.write(INTERRUPT_REASONS, reasons);
    }

    fn address(&self) -> [u8; 6] {
        self.address
    }

    fn is_connected(&self) -> bool {
        if self.is_new {
            self.registers.read::<u8>(0x6c) & 1 << 1 != 0
        } else {
            // Here, the bit says that there is no connection.
            self.registers.read::<u8>(0x58) & 1 << 2 == 0
        }
    }

    fn has_frame(&self) -> bool {
        self.state() & CARDS_TURN == 0
    }

    fn receive(&mut self, into: &mut [u8; LONGEST_FRAME]) -> Option<usize> {
        const CHECKSUM: usize = 4;
        loop {
            let state = self.state();
            if state & CARDS_TURN != 0 {
                return None;
            }
            fence(Ordering::SeqCst);
            let index = self.next_incoming;
            let length = ((state & 0x1fff) as usize).saturating_sub(CHECKSUM);
            let had_error = state & if self.is_new { 1 << 21 } else { 1 << 20 } != 0;
            let is_good =
                state & WHOLE_FRAME == WHOLE_FRAME && !had_error && length <= LONGEST_FRAME;
            if is_good {
                self.incoming.copy_part_to(index * ROOM, &mut into[..length]);
            }
            self.offer(index);
            self.next_incoming = (index + 1) % ENTRIES;
            if is_good && length > 0 {
                return Some(length);
            }
        }
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        /// Shorter frames are not allowed on a cable.
        const SHORTEST: usize = 60;
        const LOOK: u8 = 1 << 6;
        let index = self.next_outgoing;
        let at = SEND_LIST_AT + index * 16;
        if self.lists.read::<u32>(at) & CARDS_TURN != 0 {
            return false;
        }
        let length = frame.len().max(SHORTEST);
        self.outgoing.copy_part_from(index * ROOM, &[0; SHORTEST]);
        self.outgoing.copy_part_from(index * ROOM, frame);
        self.lists.write(at + 4, 0u32);
        self.lists.write(at + 8, self.outgoing.address + (index * ROOM) as u64);
        fence(Ordering::SeqCst);
        self.lists.write(at, CARDS_TURN | Self::mark(index) | WHOLE_FRAME | length as u32);
        self.next_outgoing = (index + 1) % ENTRIES;
        fence(Ordering::SeqCst);
        self.registers.write(if self.is_new { 0x38 } else { 0xd9 }, LOOK);
        true
    }
}
