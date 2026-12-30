//! NVMe drives.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{Ordering, fence};

use luxe_block::{BlockDevice, DiskError, SECTOR, check_range};
use luxe_pci::Device;

use super::{Buffer, Disk, Problem, Registers, Signal, in_parts, wait_until};

const CAPABILITIES: u64 = 0x00;
const CONFIGURATION: u64 = 0x14;
const STATUS: u64 = 0x1c;
const ADMIN_SIZES: u64 = 0x24;
const ADMIN_REQUESTS: u64 = 0x28;
const ADMIN_ANSWERS: u64 = 0x30;
const DOORBELLS: u64 = 0x1000;

const CREATE_REQUEST_QUEUE: u8 = 0x01;
const CREATE_ANSWER_QUEUE: u8 = 0x05;
const IDENTIFY: u8 = 0x06;
const FLUSH: u8 = 0x00;
const WRITE: u8 = 0x01;
const READ: u8 = 0x02;

const PAGE: usize = 4096;
const DATA_SIZE: usize = 64 * 1024;
/// Entries per queue. One request runs at a time.
const ENTRIES: u16 = 16;

/// A pair of queues: one page of requests and one of answers.
struct Queue {
    number: u16,
    memory: Buffer,
    tail: u16,
    head: u16,
    /// Changes each time the answers start over. Tells new ones from old.
    phase: bool,
}

struct Drive {
    registers: Registers,
    /// Distance between doorbells.
    stride: u64,
    admin: Queue,
    io: Queue,
    data: Buffer,
    /// Addresses of all pages of `data` but the first.
    pages: Buffer,
    signal: Signal,
    sectors: u64,
    broken: bool,
}

impl Queue {
    fn new(number: u16) -> Result<Self, Problem> {
        Ok(Self { number, memory: Buffer::new(2 * PAGE)?, tail: 0, head: 0, phase: true })
    }

    /// Sends a request and waits for the answer.
    fn send(
        &mut self,
        registers: Registers,
        stride: u64,
        signal: &Signal,
        request: [u32; 16],
    ) -> Result<(), DiskError> {
        let at = usize::from(self.tail) * 64;
        for (index, word) in request.into_iter().enumerate() {
            self.memory.write(at + index * 4, word);
        }
        fence(Ordering::SeqCst);
        self.tail = (self.tail + 1) % ENTRIES;
        let doorbell = DOORBELLS + u64::from(self.number) * 2 * stride;
        registers.write(doorbell, u32::from(self.tail));

        let answer = PAGE + usize::from(self.head) * 16 + 12;
        let status = signal.wait(|| {
            let status: u32 = self.memory.read(answer);
            ((status >> 16 & 1 != 0) == self.phase).then_some(status >> 17)
        });
        let status = status.ok_or(DiskError::TimedOut)?;
        self.head = (self.head + 1) % ENTRIES;
        if self.head == 0 {
            self.phase = !self.phase;
        }
        registers.write(doorbell + stride, u32::from(self.head));
        if status & 0x7ff == 0 { Ok(()) } else { Err(DiskError::Failed) }
    }
}

fn request(command: u8, namespace: u32, data: u64, pages: u64) -> [u32; 16] {
    let mut words = [0; 16];
    words[0] = u32::from(command);
    words[1] = namespace;
    (words[6], words[7]) = (data as u32, (data >> 32) as u32);
    (words[8], words[9]) = (pages as u32, (pages >> 32) as u32);
    words
}

pub fn start(device: &Device, disks: &mut Vec<Disk>) -> Result<(), Problem> {
    device.enable(&mut super::PciPorts);
    let registers = Registers::map(device, 0, 0x2000)?;
    let capabilities: u64 = registers.read(CAPABILITIES);
    let stride = 4 << (capabilities >> 32 & 0xf);
    if (capabilities & 0xffff) + 1 < u64::from(ENTRIES) || stride > 256 {
        return Err("its queues are too short");
    }
    if capabilities >> 48 & 0xf != 0 {
        return Err("it does not support pages of 4 KB");
    }

    registers.write(CONFIGURATION, registers.read::<u32>(CONFIGURATION) & !1);
    wait_until(|| registers.read::<u32>(STATUS) & 1 == 0)?;
    let admin = Queue::new(0)?;
    let last = u32::from(ENTRIES) - 1;
    registers.write(ADMIN_SIZES, last << 16 | last);
    registers.write(ADMIN_REQUESTS, admin.memory.address);
    registers.write(ADMIN_ANSWERS, admin.memory.address + PAGE as u64);
    let signal = Signal::connect(device);
    // Requests of 64 bytes, answers of 16, and on.
    registers.write(CONFIGURATION, 6u32 << 16 | 4 << 20 | 1);
    wait_until(|| registers.read::<u32>(STATUS) & 0b11 != 0)?;
    if registers.read::<u32>(STATUS) & 0b10 != 0 {
        return Err("it reports a fatal error");
    }

    let data = Buffer::new(DATA_SIZE)?;
    let pages = Buffer::new(PAGE)?;
    for page in 1..DATA_SIZE / PAGE {
        pages.write((page - 1) * 8, data.address + (page * PAGE) as u64);
    }
    let mut drive = Drive {
        registers,
        stride,
        admin,
        io: Queue::new(1)?,
        data,
        pages,
        signal,
        sectors: 0,
        broken: false,
    };
    drive.set_up()?;
    disks.push(Disk { kind: "NVMe", device: Box::new(drive) });
    Ok(())
}

impl Drive {
    fn ask(&mut self, words: [u32; 16]) -> Result<(), DiskError> {
        self.admin.send(self.registers, self.stride, &self.signal, words)
    }

    fn set_up(&mut self) -> Result<(), Problem> {
        // Describe the first namespace, which is the whole drive on nearly all.
        let words = request(IDENTIFY, 1, self.data.address, 0);
        self.ask(words).map_err(|_| "it did not say what it is")?;
        self.sectors = self.data.read(0);
        let format = usize::from(self.data.read::<u8>(26) & 0xf);
        let sector_power = self.data.read::<u32>(128 + format * 4) >> 16 & 0xff;
        if 1u64 << sector_power.min(63) != SECTOR as u64 {
            return Err("sectors of this size are not supported yet");
        }

        let size = u32::from(ENTRIES) - 1;
        let answers = self.io.memory.address + PAGE as u64;
        let mut words = request(CREATE_ANSWER_QUEUE, 0, answers, 0);
        words[10] = size << 16 | 1;
        words[11] = 0b11; // In one piece, with the first interrupt.
        self.ask(words).map_err(|_| "it refused a queue")?;
        let mut words = request(CREATE_REQUEST_QUEUE, 0, self.io.memory.address, 0);
        words[10] = size << 16 | 1;
        words[11] = 1 << 16 | 1; // In one piece, with the answers above.
        self.ask(words).map_err(|_| "it refused a queue")
    }

    fn transfer(&mut self, command: u8, sector: u64, bytes: usize) -> Result<(), DiskError> {
        if self.broken {
            return Err(DiskError::Failed);
        }
        // One page is named directly, two as well, more through a list.
        let pages = match bytes {
            ..=PAGE => 0,
            _ if bytes <= 2 * PAGE => self.data.address + PAGE as u64,
            _ => self.pages.address,
        };
        let data = if bytes == 0 { 0 } else { self.data.address };
        let mut words = request(command, 1, data, pages);
        if bytes > 0 {
            (words[10], words[11]) = (sector as u32, (sector >> 32) as u32);
            words[12] = (bytes / SECTOR) as u32 - 1;
        }
        let result = self.io.send(self.registers, self.stride, &self.signal, words);
        self.broken = result == Err(DiskError::TimedOut);
        result
    }
}

impl BlockDevice for Drive {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<(), DiskError> {
        check_range(self.sectors, first, into.len())?;
        in_parts(first, into.len(), DATA_SIZE, |sector, start, size| {
            self.transfer(READ, sector, size)?;
            self.data.copy_to(&mut into[start..start + size]);
            Ok(())
        })
    }

    fn write(&mut self, first: u64, from: &[u8]) -> Result<(), DiskError> {
        check_range(self.sectors, first, from.len())?;
        in_parts(first, from.len(), DATA_SIZE, |sector, start, size| {
            self.data.copy_from(&from[start..start + size]);
            self.transfer(WRITE, sector, size)
        })
    }

    fn flush(&mut self) -> Result<(), DiskError> {
        self.transfer(FLUSH, 0, 0)
    }
}
