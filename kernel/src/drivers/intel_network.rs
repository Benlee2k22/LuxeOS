//! Intel network cards of the 8254x family and their successor 82574L. VirtualBox
//! and other virtual machines imitate them.
//!
//! The older ones cannot send interrupts as messages, so the kernel asks them.

use alloc::boxed::Box;
use core::sync::atomic::{Ordering, fence};

use luxe_abi::LONGEST_FRAME;
use luxe_pci::Device;

use super::{Buffer, FoundCard, NetworkCard, PciPorts, Problem, Registers, Signal, wait_until};
use crate::sched;

/// 82540EM, 82543GC, 82545EM and 82574L.
pub const CARDS: [u16; 4] = [0x100e, 0x1004, 0x100f, 0x10d3];

const CONTROL: u64 = 0x0000;
const STATUS: u64 = 0x0008;
/// Reads words from the memory of the card.
const STORED: u64 = 0x0014;
const INTERRUPTS_OFF: u64 = 0x00d8;
const RECEIVE_CONTROL: u64 = 0x0100;
const SEND_CONTROL: u64 = 0x0400;
const SEND_GAPS: u64 = 0x0410;
/// Address, length, first and last entry of the lists.
const RECEIVE_LIST: u64 = 0x2800;
const SEND_LIST: u64 = 0x3800;
const FIRST: u64 = 0x10;
const LAST: u64 = 0x18;
/// Which groups of receivers to listen to. 128 registers.
const GROUPS: u64 = 0x5200;
const ADDRESS_LOW: u64 = 0x5400;
const ADDRESS_HIGH: u64 = 0x5404;

/// In the high half of an address.
const IN_USE: u32 = 1 << 31;
const RESET: u32 = 1 << 26;
const LINK_UP: u32 = 1 << 6;
const INTERRUPT_REASONS: u64 = 0xc0;
const INTERRUPTS_ON: u64 = 0xd0;
/// New frames, lost ones and the cable.
const WANTED: u32 = 1 << 2 | 1 << 4 | 1 << 6 | 1 << 7;
/// The card finds out the speed by itself.
const FIND_SPEED: u32 = 1 << 5;
const CONNECTED: u32 = 1 << 1;

/// More than fit into the window of a TCP connection, or bursts would get lost.
const ENTRIES: u32 = 256;
const ROOM: usize = 2048;

/// In the state of an entry: the card is done, and the frame ends here.
const DONE: u8 = 1;
const END: u8 = 2;

struct IntelCard {
    registers: Registers,
    address: [u8; 6],
    incoming: Buffer,
    outgoing: Buffer,
    /// Descriptions of the buffers: first the incoming, then the outgoing ones.
    lists: Buffer,
    next_incoming: u32,
    next_outgoing: u32,
}

const SEND_LIST_AT: usize = 0x1000;

fn current_address(registers: Registers) -> [u8; 6] {
    let [a, b, c, d] = registers.read::<u32>(ADDRESS_LOW).to_le_bytes();
    let [e, f, ..] = registers.read::<u32>(ADDRESS_HIGH).to_le_bytes();
    [a, b, c, d, e, f]
}

/// Reads the address from the memory of the card.
fn stored_address(registers: Registers) -> Option<[u8; 6]> {
    let mut address = [0; 6];
    for (index, part) in address.chunks_mut(2).enumerate() {
        registers.write(STORED, 1 | (index as u32) << 8);
        wait_until(|| registers.read::<u32>(STORED) & 1 << 4 != 0).ok()?;
        part.copy_from_slice(&registers.read::<u32>(STORED).to_le_bytes()[2..]);
    }
    Some(address)
}

pub fn start(device: &Device) -> Result<FoundCard, Problem> {
    device.enable(&mut PciPorts);
    let registers = Registers::map(device, 0, 0x2_0000)?;
    let before = current_address(registers);
    registers.write(INTERRUPTS_OFF, u32::MAX);
    registers.write(CONTROL, registers.read::<u32>(CONTROL) | RESET);
    sched::sleep(5_000);
    wait_until(|| registers.read::<u32>(CONTROL) & RESET == 0)?;
    registers.write(INTERRUPTS_OFF, u32::MAX);
    registers.write(CONTROL, registers.read::<u32>(CONTROL) | LINK_UP | FIND_SPEED);

    // The card should load its address from its memory after a reset. In case an
    // imitation does not, read that memory, or trust what the firmware has set.
    let is_usable = |address: &[u8; 6]| *address != [0; 6] && address[0] & 1 == 0;
    let address = [
        Some(current_address(registers)),
        (device.id != 0x10d3).then(|| stored_address(registers)).flatten(),
        Some(before),
    ];
    let address = address.into_iter().flatten().find(is_usable);
    let address = address.ok_or("it has no usable address")?;
    let [a, b, c, d, e, f] = address;
    registers.write(ADDRESS_LOW, u32::from_le_bytes([a, b, c, d]));
    registers.write(ADDRESS_HIGH, u32::from_le_bytes([e, f, 0, 0]) | IN_USE);
    (0..128).for_each(|index| registers.write(GROUPS + index * 4, 0u32));

    let size = ENTRIES as usize * ROOM;
    let card = IntelCard {
        registers,
        address,
        incoming: Buffer::new(size)?,
        outgoing: Buffer::new(size)?,
        lists: Buffer::new(0x2000)?,
        next_incoming: 0,
        next_outgoing: 0,
    };
    for index in 0..ENTRIES as usize {
        card.lists.write(index * 16, card.incoming.address + (index * ROOM) as u64);
        card.lists.write(index * 16 + 8, 0u64);
        card.lists.write(SEND_LIST_AT + index * 16, card.outgoing.address + (index * ROOM) as u64);
        // Done, so that it counts as free.
        card.lists.write(SEND_LIST_AT + index * 16 + 8, u64::from(DONE) << 32);
    }
    for (list, offset) in [(RECEIVE_LIST, 0), (SEND_LIST, SEND_LIST_AT)] {
        let at = card.lists.address + offset as u64;
        registers.write(list, at as u32);
        registers.write(list + 4, (at >> 32) as u32);
        registers.write(list + 8, ENTRIES * 16);
        registers.write(list + FIRST, 0u32);
        registers.write(list + LAST, 0u32);
    }
    // Receiving: on, for everyone too, 2048 bytes for each frame, no checksum.
    registers.write(RECEIVE_CONTROL, 1u32 << 1 | 1 << 15 | 1 << 26);
    // One entry always stays with us, or the card could not tell full from empty.
    registers.write(RECEIVE_LIST + LAST, ENTRIES - 1);
    // Sending: on, short frames are filled up, usual times for collisions.
    registers.write(SEND_GAPS, 10u32 | 8 << 10 | 6 << 20);
    registers.write(SEND_CONTROL, 1u32 << 1 | 1 << 3 | 15 << 4 | 64 << 12);
    let signal = Signal::connect_line(device);
    Ok(FoundCard { kind: "Intel", card: Box::new(card), interrupt: signal.0 })
}

impl IntelCard {
    /// The state of an incoming frame.
    fn state(&self) -> u8 {
        self.lists.read(self.next_incoming as usize * 16 + 12)
    }
}

impl NetworkCard for IntelCard {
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
        self.state() & DONE != 0
    }

    fn receive(&mut self, into: &mut [u8; LONGEST_FRAME]) -> Option<usize> {
        loop {
            let state = self.state();
            if state & DONE == 0 {
                return None;
            }
            fence(Ordering::SeqCst);
            let index = self.next_incoming as usize;
            let length = usize::from(self.lists.read::<u16>(index * 16 + 8));
            let errors: u8 = self.lists.read(index * 16 + 13);
            // Frames that do not fit into one buffer are of no use.
            let is_good = state & END != 0 && errors == 0 && length <= LONGEST_FRAME;
            if is_good {
                self.incoming.copy_part_to(index * ROOM, &mut into[..length]);
            }
            self.lists.write(index * 16 + 8, 0u64);
            fence(Ordering::SeqCst);
            self.registers.write(RECEIVE_LIST + LAST, self.next_incoming);
            self.next_incoming = (self.next_incoming + 1) % ENTRIES;
            if is_good {
                return Some(length);
            }
        }
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        const END_OF_FRAME: u32 = 1 << 24;
        const ADD_CHECKSUM: u32 = 1 << 25;
        const REPORT: u32 = 1 << 27;
        let index = self.next_outgoing as usize;
        let at = SEND_LIST_AT + index * 16;
        if self.lists.read::<u8>(at + 12) & DONE == 0 {
            return false;
        }
        self.outgoing.copy_part_from(index * ROOM, frame);
        self.lists.write(at + 12, 0u32);
        self.lists.write(at + 8, frame.len() as u32 | END_OF_FRAME | ADD_CHECKSUM | REPORT);
        self.next_outgoing = (self.next_outgoing + 1) % ENTRIES;
        fence(Ordering::SeqCst);
        self.registers.write(SEND_LIST + LAST, self.next_outgoing);
        true
    }
}

const _: () = assert!(SEND_LIST_AT >= ENTRIES as usize * 16);
