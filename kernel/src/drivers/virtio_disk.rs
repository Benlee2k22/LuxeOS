//! Virtio disks, made for virtual machines.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{Ordering, fence};

use luxe_block::{BlockDevice, DiskError, SECTOR, check_range};
use luxe_pci::Device;

use super::virtio::Transport;
use super::{Buffer, Disk, Problem, Registers, Signal, in_parts};

/// The device can flush.
const CAN_FLUSH: u32 = 1 << 9;

const READ: u32 = 0;
const WRITE: u32 = 1;
const FLUSH: u32 = 4;

/// Layout of the control buffer. Three descriptors are enough for a request.
const ENTRIES: u16 = 4;
const AVAILABLE_AT: usize = 0x100;
const USED_AT: usize = 0x200;
const HEADER_AT: usize = 0x300;
const RESULT_AT: usize = 0x320;
const DATA_SIZE: usize = 64 * 1024;

struct VirtioDisk {
    notify: Registers,
    control: Buffer,
    data: Buffer,
    signal: Signal,
    sectors: u64,
    can_flush: bool,
    requests: u16,
    /// A request got lost, so the state of the queue is unknown.
    broken: bool,
}

pub fn start(device: &Device, disks: &mut Vec<Disk>) -> Result<(), Problem> {
    let transport = Transport::open(device, CAN_FLUSH)?;
    let signal = Signal::connect(device);
    let control = Buffer::new(0x1000)?;
    let notify = transport.add_queue(0, ENTRIES, 0, &control, [0, AVAILABLE_AT, USED_AT])?;
    transport.go();

    let settings = transport.settings;
    let sectors = u64::from(settings.read::<u32>(0)) | u64::from(settings.read::<u32>(4)) << 32;
    let disk = VirtioDisk {
        notify,
        control,
        data: Buffer::new(DATA_SIZE)?,
        signal,
        sectors,
        can_flush: transport.features & CAN_FLUSH != 0,
        requests: 0,
        broken: false,
    };
    disks.push(Disk { kind: "Virtio", device: Box::new(disk) });
    Ok(())
}

impl VirtioDisk {
    fn describe(&self, index: u16, address: u64, length: usize, device_writes: bool, last: bool) {
        let at = usize::from(index) * 16;
        let flags = u16::from(!last) | u16::from(device_writes) << 1;
        self.control.write(at, address);
        self.control.write(at + 8, length as u32);
        self.control.write(at + 12, flags);
        self.control.write(at + 14, index + 1);
    }

    fn request(&mut self, kind: u32, sector: u64, bytes: usize) -> Result<(), DiskError> {
        if self.broken {
            return Err(DiskError::Failed);
        }
        self.control.write(HEADER_AT, kind);
        self.control.write(HEADER_AT + 4, 0u32);
        self.control.write(HEADER_AT + 8, sector);
        self.control.write(RESULT_AT, 0xffu8);
        let control = self.control.address;
        self.describe(0, control + HEADER_AT as u64, 16, false, false);
        let mut next = 1;
        if bytes > 0 {
            self.describe(1, self.data.address, bytes, kind == READ, false);
            next = 2;
        }
        self.describe(next, control + RESULT_AT as u64, 1, true, true);

        // Put the first descriptor into the ring, then move the ring forward.
        let slot = usize::from(self.requests % ENTRIES);
        self.control.write(AVAILABLE_AT + 4 + slot * 2, 0u16);
        self.requests = self.requests.wrapping_add(1);
        fence(Ordering::SeqCst);
        self.control.write(AVAILABLE_AT + 2, self.requests);
        fence(Ordering::SeqCst);
        self.notify.write(0, 0u16);

        let finished = || (self.control.read::<u16>(USED_AT + 2) == self.requests).then_some(());
        if self.signal.wait(finished).is_none() {
            self.broken = true;
            return Err(DiskError::TimedOut);
        }
        fence(Ordering::SeqCst);
        if self.control.read::<u8>(RESULT_AT) == 0 { Ok(()) } else { Err(DiskError::Failed) }
    }
}

impl BlockDevice for VirtioDisk {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<(), DiskError> {
        check_range(self.sectors, first, into.len())?;
        in_parts(first, into.len(), DATA_SIZE, |sector, start, size| {
            self.request(READ, sector, size)?;
            self.data.copy_to(&mut into[start..start + size]);
            Ok(())
        })
    }

    fn write(&mut self, first: u64, from: &[u8]) -> Result<(), DiskError> {
        check_range(self.sectors, first, from.len())?;
        in_parts(first, from.len(), DATA_SIZE, |sector, start, size| {
            self.data.copy_from(&from[start..start + size]);
            self.request(WRITE, sector, size)
        })
    }

    fn flush(&mut self) -> Result<(), DiskError> {
        // A device without this command writes everything through at once.
        if self.can_flush { self.request(FLUSH, 0, 0) } else { Ok(()) }
    }
}

const _: () = assert!(DATA_SIZE.is_multiple_of(SECTOR));
