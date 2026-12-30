//! Virtio disks, made for virtual machines.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{Ordering, fence};

use luxe_block::{BlockDevice, DiskError, SECTOR, check_range};
use luxe_pci::{Device, VENDOR};

use super::{Buffer, Disk, Problem, Registers, Signal, in_parts, read_config, wait_until};

/// Common settings, by offset.
const DEVICE_FEATURE_SELECT: u64 = 0x00;
const DEVICE_FEATURE: u64 = 0x04;
const DRIVER_FEATURE_SELECT: u64 = 0x08;
const DRIVER_FEATURE: u64 = 0x0c;
const STATUS: u64 = 0x14;
const QUEUE_SELECT: u64 = 0x16;
const QUEUE_SIZE: u64 = 0x18;
const QUEUE_VECTOR: u64 = 0x1a;
const QUEUE_ENABLE: u64 = 0x1c;
const QUEUE_NOTIFY: u64 = 0x1e;
const QUEUE_DESCRIPTORS: u64 = 0x20;
const QUEUE_AVAILABLE: u64 = 0x28;
const QUEUE_USED: u64 = 0x30;

const ACKNOWLEDGED: u8 = 1;
const DRIVER: u8 = 2;
const DRIVER_OK: u8 = 4;
const FEATURES_OK: u8 = 8;

/// Low half: the device can flush. High half: it follows version 1.
const CAN_FLUSH: u32 = 1 << 9;
const VERSION_1: u32 = 1;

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

/// Finds one of the register blocks that the device describes in its
/// capabilities. Returns it with the value that follows the description.
fn find_block(device: &Device, wanted: u8, size: u64) -> Result<(Registers, u32), Problem> {
    let place = device.find_capability(&mut super::PciPorts, |_, kind, at| {
        let [_, _, _, block] = read_config(device, at).to_le_bytes();
        let slot = read_config(device, at + 4) as u8;
        (kind == VENDOR && block == wanted)
            .then(|| (slot, read_config(device, at + 8), read_config(device, at + 16)))
    });
    let (slot, offset, extra) = place.ok_or("it only speaks an old version")?;
    let base = device.memory(&mut super::PciPorts, slot).ok_or("it has no registers in memory")?;
    Ok((Registers::at(base + u64::from(offset), size)?, extra))
}

pub fn start(device: &Device, disks: &mut Vec<Disk>) -> Result<(), Problem> {
    device.enable(&mut super::PciPorts);
    let (common, _) = find_block(device, 1, 0x38)?;
    let (settings, _) = find_block(device, 4, 8)?;

    common.write(STATUS, 0u8);
    wait_until(|| common.read::<u8>(STATUS) == 0)?;
    common.write(STATUS, ACKNOWLEDGED | DRIVER);
    common.write(DEVICE_FEATURE_SELECT, 0u32);
    let offered: u32 = common.read(DEVICE_FEATURE);
    common.write(DEVICE_FEATURE_SELECT, 1u32);
    if common.read::<u32>(DEVICE_FEATURE) & VERSION_1 == 0 {
        return Err("it only speaks an old version");
    }
    let can_flush = offered & CAN_FLUSH != 0;
    common.write(DRIVER_FEATURE_SELECT, 0u32);
    common.write(DRIVER_FEATURE, offered & CAN_FLUSH);
    common.write(DRIVER_FEATURE_SELECT, 1u32);
    common.write(DRIVER_FEATURE, VERSION_1);
    common.write(STATUS, ACKNOWLEDGED | DRIVER | FEATURES_OK);
    if common.read::<u8>(STATUS) & FEATURES_OK == 0 {
        return Err("it refused our settings");
    }

    let signal = Signal::connect(device);
    let control = Buffer::new(0x1000)?;
    common.write(QUEUE_SELECT, 0u16);
    if common.read::<u16>(QUEUE_SIZE) < ENTRIES {
        return Err("its queue is too short");
    }
    common.write(QUEUE_SIZE, ENTRIES);
    common.write(QUEUE_VECTOR, 0u16);
    // The standard only promises 32-bit access to these.
    for (register, offset) in
        [(QUEUE_DESCRIPTORS, 0), (QUEUE_AVAILABLE, AVAILABLE_AT), (QUEUE_USED, USED_AT)]
    {
        let address = control.address + offset as u64;
        common.write(register, address as u32);
        common.write(register + 4, (address >> 32) as u32);
    }
    let queue_offset = u64::from(common.read::<u16>(QUEUE_NOTIFY));
    let (_, factor) = find_block(device, 2, 2)?;
    let (all, _) = find_block(device, 2, queue_offset * u64::from(factor) + 2)?;
    let notify = Registers { base: all.base + queue_offset * u64::from(factor), size: 2 };
    common.write(QUEUE_ENABLE, 1u16);
    common.write(STATUS, ACKNOWLEDGED | DRIVER | FEATURES_OK | DRIVER_OK);

    let sectors = u64::from(settings.read::<u32>(0)) | u64::from(settings.read::<u32>(4)) << 32;
    let disk = VirtioDisk {
        notify,
        control,
        data: Buffer::new(DATA_SIZE)?,
        signal,
        sectors,
        can_flush,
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
