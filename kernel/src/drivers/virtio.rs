//! What all virtio devices have in common.

use luxe_pci::{Device, VENDOR};

use super::{Buffer, PciPorts, Problem, Registers, read_config, wait_until};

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

/// In the high half of the features: the device follows version 1.
const VERSION_1: u32 = 1;

/// Finds one of the register blocks that the device describes in its
/// capabilities. Returns it with the value that follows the description.
fn find_block(device: &Device, wanted: u8, size: u64) -> Result<(Registers, u32), Problem> {
    let place = device.find_capability(&mut PciPorts, |_, kind, at| {
        let [_, _, _, block] = read_config(device, at).to_le_bytes();
        let slot = read_config(device, at + 4) as u8;
        (kind == VENDOR && block == wanted)
            .then(|| (slot, read_config(device, at + 8), read_config(device, at + 16)))
    });
    let (slot, offset, extra) = place.ok_or("it only speaks an old version")?;
    let base = device.memory(&mut PciPorts, slot).ok_or("it has no registers in memory")?;
    Ok((Registers::at(base + u64::from(offset), size)?, extra))
}

/// A device after both sides have agreed on what it can do.
pub struct Transport {
    device: Device,
    common: Registers,
    /// What only this kind of device has.
    pub settings: Registers,
    /// The low half of what both sides can do.
    pub features: u32,
}

impl Transport {
    /// Resets a device and agrees on features. `wanted` are those that the driver
    /// can use, by their bits in the low half.
    pub fn open(device: &Device, wanted: u32) -> Result<Self, Problem> {
        device.enable(&mut PciPorts);
        let (common, _) = find_block(device, 1, 0x38)?;
        let (settings, _) = find_block(device, 4, 8)?;
        common.write(STATUS, 0u8);
        wait_until(|| common.read::<u8>(STATUS) == 0)?;
        common.write(STATUS, ACKNOWLEDGED | DRIVER);
        common.write(DEVICE_FEATURE_SELECT, 0u32);
        let features = common.read::<u32>(DEVICE_FEATURE) & wanted;
        common.write(DEVICE_FEATURE_SELECT, 1u32);
        if common.read::<u32>(DEVICE_FEATURE) & VERSION_1 == 0 {
            return Err("it only speaks an old version");
        }
        common.write(DRIVER_FEATURE_SELECT, 0u32);
        common.write(DRIVER_FEATURE, features);
        common.write(DRIVER_FEATURE_SELECT, 1u32);
        common.write(DRIVER_FEATURE, VERSION_1);
        common.write(STATUS, ACKNOWLEDGED | DRIVER | FEATURES_OK);
        if common.read::<u8>(STATUS) & FEATURES_OK == 0 {
            return Err("it refused our settings");
        }
        Ok(Self { device: *device, common, settings, features })
    }

    /// Hands a queue to the device. `places` are the offsets of its three parts in
    /// `memory`. Returns the register that announces new entries.
    pub fn add_queue(
        &self,
        number: u16,
        entries: u16,
        vector: u16,
        memory: &Buffer,
        places: [usize; 3],
    ) -> Result<Registers, Problem> {
        let common = self.common;
        common.write(QUEUE_SELECT, number);
        if common.read::<u16>(QUEUE_SIZE) < entries {
            return Err("its queue is too short");
        }
        common.write(QUEUE_SIZE, entries);
        common.write(QUEUE_VECTOR, vector);
        // The standard only promises 32-bit access to these.
        let registers = [QUEUE_DESCRIPTORS, QUEUE_AVAILABLE, QUEUE_USED];
        for (register, offset) in registers.into_iter().zip(places) {
            let address = memory.address + offset as u64;
            common.write(register, address as u32);
            common.write(register + 4, (address >> 32) as u32);
        }
        let place = u64::from(common.read::<u16>(QUEUE_NOTIFY));
        let (_, factor) = find_block(&self.device, 2, 2)?;
        let offset = place * u64::from(factor);
        let (all, _) = find_block(&self.device, 2, offset + 2)?;
        common.write(QUEUE_ENABLE, 1u16);
        Ok(Registers { base: all.base + offset, size: 2 })
    }

    /// The driver is ready, so the device may start.
    pub fn go(&self) {
        self.common.write(STATUS, ACKNOWLEDGED | DRIVER | FEATURES_OK | DRIVER_OK);
    }
}
