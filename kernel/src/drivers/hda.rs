//! Sound over Intel High Definition Audio, which nearly all PCs have.

use alloc::boxed::Box;

use luxe_pci::Device;
use luxe_sound::hda::{Chip, FORMAT, Output, connect};

use super::{Buffer, FoundSound, PciPorts, Problem, Registers, SOUND_RING, SoundCard, wait_until};
use crate::kinfo;

const ABILITIES: u64 = 0x00;
const CONTROL: u64 = 0x08;
const CHIPS: u64 = 0x0e;
/// The ring with orders to the chips.
const ORDERS: u64 = 0x40;
const ORDERS_WRITTEN: u64 = 0x48;
const ORDERS_READ: u64 = 0x4a;
const ORDERS_CONTROL: u64 = 0x4c;
const ORDERS_SIZE: u64 = 0x4e;
/// The ring with answers.
const ANSWERS: u64 = 0x50;
const ANSWERS_WRITTEN: u64 = 0x58;
const ANSWERS_LIMIT: u64 = 0x5a;
const ANSWERS_CONTROL: u64 = 0x5c;
const ANSWERS_STATUS: u64 = 0x5d;
const ANSWERS_SIZE: u64 = 0x5e;
/// The first stream, and how far the others are apart.
const STREAMS: u64 = 0x80;
const STREAM: u64 = 0x20;

/// Registers of a stream.
const STREAM_CONTROL: u64 = 0x00;
const PLACE: u64 = 0x04;
const LENGTH: u64 = 0x08;
const LAST_PART: u64 = 0x0c;
const STREAM_FORMAT: u64 = 0x12;
const PARTS_LIST: u64 = 0x18;

const PARTS: usize = 4;
/// The number that the chip knows the stream by.
const NUMBER: u8 = 1;

struct Hda {
    registers: Registers,
    stream: u64,
    ring: Buffer,
}

/// Talks to one chip.
struct Orders<'a> {
    registers: Registers,
    /// 256 orders, then 256 answers of 8 bytes.
    memory: &'a Buffer,
    read: u16,
    chip: u8,
}

impl Chip for Orders<'_> {
    fn ask(&mut self, unit: u8, order: u32) -> Option<u32> {
        let r = self.registers;
        let place = (r.read::<u16>(ORDERS_WRITTEN) + 1) % 256;
        let order = u32::from(self.chip) << 28 | u32::from(unit) << 20 | order;
        self.memory.write(usize::from(place) * 4, order);
        r.write(ORDERS_WRITTEN, place);
        wait_until(|| r.read::<u16>(ANSWERS_WRITTEN) % 256 != self.read).ok()?;
        self.read = (self.read + 1) % 256;
        // Some controllers pause until this is cleared.
        r.write(ANSWERS_STATUS, 0b101u8);
        Some(self.memory.read(1024 + 1024 + usize::from(self.read) * 8))
    }
}

pub fn start(device: &Device) -> Result<FoundSound, Problem> {
    device.enable(&mut PciPorts);
    let r = Registers::map(device, 0, 0x4000)?;
    r.write(CONTROL, 0u32);
    wait_until(|| r.read::<u32>(CONTROL) & 1 == 0)?;
    crate::sched::sleep(200);
    r.write(CONTROL, 1u32);
    wait_until(|| r.read::<u32>(CONTROL) & 1 != 0)?;
    // Chips have this long to report.
    crate::sched::sleep(1_000);
    let _ = wait_until(|| r.read::<u16>(CHIPS) != 0);
    let chips: u16 = r.read(CHIPS);
    let abilities: u16 = r.read(ABILITIES);
    if abilities >> 12 == 0 {
        return Err("it has no stream for playing");
    }
    // Streams for recording come first.
    let stream = STREAMS + u64::from(abilities >> 8 & 0xf) * STREAM;

    let memory = Buffer::new(4096)?;
    let ring = Buffer::new(SOUND_RING)?;
    let list = Buffer::new(PARTS * 16)?;
    let highest = memory.address.max(ring.address + SOUND_RING as u64).max(list.address);
    if abilities & 1 == 0 && highest >> 32 != 0 {
        return Err("it cannot reach the memory it was given");
    }
    let write_64 = |at: u64, value: u64| {
        r.write(at, value as u32);
        r.write(at + 4, (value >> 32) as u32);
    };
    r.write(ORDERS_CONTROL, 0u8);
    r.write(ANSWERS_CONTROL, 0u8);
    write_64(ORDERS, memory.address);
    write_64(ANSWERS, memory.address + 2048);
    r.write(ORDERS_SIZE, 0b10u8);
    r.write(ANSWERS_SIZE, 0b10u8);
    r.write(ORDERS_WRITTEN, 0u16);
    // Starting at zero takes two steps on real controllers. Others never show
    // the first one.
    const FROM_ZERO: u16 = 1 << 15;
    r.write(ORDERS_READ, FROM_ZERO);
    for _ in 0..100 {
        if r.read::<u16>(ORDERS_READ) & FROM_ZERO != 0 {
            break;
        }
        core::hint::spin_loop();
    }
    r.write(ORDERS_READ, 0u16);
    r.write(ANSWERS_WRITTEN, FROM_ZERO);
    r.write(ANSWERS_LIMIT, 0xffu16);
    r.write(ANSWERS_CONTROL, 0b11u8);
    r.write(ORDERS_CONTROL, 0b10u8);

    let mut orders = Orders { registers: r, memory: &memory, read: 0, chip: 0 };
    let mut outputs = alloc::vec::Vec::new();
    for chip in (0..15).filter(|chip| chips >> chip & 1 != 0) {
        orders.chip = chip;
        outputs.extend(connect(&mut orders, NUMBER));
    }
    if outputs.is_empty() {
        return Err("it has no speakers or headphones that Luxe OS finds");
    }
    let count = |kind| outputs.iter().filter(|&&output| output == kind).count();
    kinfo!(
        "sound: {} line, {} speaker and {} headphone outputs",
        count(Output::Line),
        count(Output::Speaker),
        count(Output::Headphones)
    );

    const PART: usize = SOUND_RING / PARTS;
    for index in 0..PARTS {
        list.write(index * 16, ring.address + (index * PART) as u64);
        list.write(index * 16 + 8, PART as u64);
    }
    // Reset the stream, then describe the ring.
    r.write(stream + STREAM_CONTROL, 1u32);
    wait_until(|| r.read::<u32>(stream + STREAM_CONTROL) & 1 != 0)?;
    r.write(stream + STREAM_CONTROL, 0u32);
    wait_until(|| r.read::<u32>(stream + STREAM_CONTROL) & 1 == 0)?;
    r.write(stream + STREAM_CONTROL, u32::from(NUMBER) << 20);
    r.write(stream + LENGTH, SOUND_RING as u32);
    r.write(stream + LAST_PART, PARTS as u16 - 1);
    r.write(stream + STREAM_FORMAT, FORMAT);
    write_64(stream + PARTS_LIST, list.address);
    Ok(FoundSound { kind: "HD Audio", card: Box::new(Hda { registers: r, stream, ring }) })
}

const RUN: u32 = 1 << 1;

impl SoundCard for Hda {
    fn ring(&self) -> &Buffer {
        &self.ring
    }

    fn play(&mut self) {
        self.registers.write(self.stream + STREAM_CONTROL, u32::from(NUMBER) << 20 | RUN);
    }

    fn stop(&mut self) {
        self.registers.write(self.stream + STREAM_CONTROL, u32::from(NUMBER) << 20);
    }

    fn position(&mut self) -> usize {
        self.registers.read::<u32>(self.stream + PLACE) as usize % SOUND_RING
    }
}
