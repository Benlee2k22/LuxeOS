//! Finds PCI devices and says what they are.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// Reads the configuration registers of devices.
pub trait ConfigSpace {
    /// `offset` is a multiple of 4. Missing devices read as all ones.
    fn read(&mut self, address: Address, offset: u8) -> u32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    pub bus: u8,
    /// 0 to 31.
    pub device: u8,
    /// 0 to 7.
    pub function: u8,
}

impl core::fmt::Display for Address {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{:02x}:{:02x}.{}", self.bus, self.device, self.function)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    pub address: Address,
    pub vendor: u16,
    pub id: u16,
    pub class: u8,
    pub subclass: u8,
    pub interface: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Storage,
    Network,
    Graphics,
    Sound,
    Usb,
    Bridge,
    Other,
}

impl Device {
    pub fn category(&self) -> Category {
        match (self.class, self.subclass) {
            (0x01, _) => Category::Storage,
            (0x02, _) => Category::Network,
            (0x03, _) => Category::Graphics,
            (0x04, 0x01 | 0x03) => Category::Sound,
            (0x06, _) => Category::Bridge,
            (0x0c, 0x03) => Category::Usb,
            _ => Category::Other,
        }
    }

    /// What the device does, from the class numbers in the PCI standard.
    pub fn kind(&self) -> &'static str {
        match (self.class, self.subclass, self.interface) {
            (0x01, 0x00, _) if self.vendor == 0x1af4 => "Virtio disk",
            (0x01, 0x01, _) => "IDE controller",
            (0x01, 0x06, 0x01) => "SATA controller",
            (0x01, 0x07, _) => "SAS controller",
            (0x01, 0x08, _) => "NVMe drive",
            (0x01, _, _) => "Storage controller",
            (0x02, 0x00, _) => "Ethernet adapter",
            (0x02, _, _) => "Network adapter",
            (0x03, _, _) => "Graphics adapter",
            (0x04, 0x01 | 0x03, _) => "Sound device",
            (0x06, 0x00, _) => "Host bridge",
            (0x06, 0x01, _) => "ISA bridge",
            (0x06, 0x04, _) => "PCI bridge",
            (0x06, _, _) => "Bridge",
            (0x0c, 0x03, 0x00) => "USB 1 controller (UHCI)",
            (0x0c, 0x03, 0x10) => "USB 1 controller (OHCI)",
            (0x0c, 0x03, 0x20) => "USB 2 controller",
            (0x0c, 0x03, 0x30) => "USB 3 controller",
            (0x0c, 0x05, _) => "SMBus controller",
            _ => "Other device",
        }
    }

    /// The maker, for the few that matter to us now.
    pub fn maker(&self) -> Option<&'static str> {
        Some(match self.vendor {
            0x1002 | 0x1022 => "AMD",
            0x10de => "NVIDIA",
            0x10ec => "Realtek",
            0x1234 | 0x1b36 => "QEMU",
            0x144d => "Samsung",
            0x15ad => "VMware",
            0x1af4 => "Virtio",
            0x8086 => "Intel",
            0x80ee => "VirtualBox",
            _ => return None,
        })
    }
}

/// Calls `found` for every device, following bridges to the buses behind them.
///
/// Only looks at buses that exist, because each read is slow, above all in a
/// virtual machine.
pub fn scan<C: ConfigSpace>(config: &mut C, mut found: impl FnMut(Device)) {
    let mut seen = [false; 256];
    // A machine with several root buses has several functions at 00:00.
    let root = Address { bus: 0, device: 0, function: 0 };
    let functions = if is_multi_function(config, root) { 8 } else { 1 };
    for function in 0..functions {
        if read_device(config, Address { function, ..root }).is_some() {
            scan_bus(config, function, &mut seen, &mut found);
        }
    }
}

fn scan_bus<C: ConfigSpace>(
    config: &mut C,
    bus: u8,
    seen: &mut [bool; 256],
    found: &mut impl FnMut(Device),
) {
    // Also stops loops in damaged bridge settings.
    if core::mem::replace(&mut seen[usize::from(bus)], true) {
        return;
    }
    for device in 0..32 {
        let first = Address { bus, device, function: 0 };
        if read_device(config, first).is_none() {
            continue;
        }
        let functions = if is_multi_function(config, first) { 8 } else { 1 };
        for function in 0..functions {
            let address = Address { function, ..first };
            let Some(device) = read_device(config, address) else { continue };
            found(device);
            if (device.class, device.subclass) == (0x06, 0x04) {
                let behind = config.read(address, 0x18).to_le_bytes()[1];
                if behind != 0 {
                    scan_bus(config, behind, seen, found);
                }
            }
        }
    }
}

fn is_multi_function<C: ConfigSpace>(config: &mut C, address: Address) -> bool {
    config.read(address, 0x0c) & (1 << 23) != 0
}

fn read_device<C: ConfigSpace>(config: &mut C, address: Address) -> Option<Device> {
    let ids = config.read(address, 0x00);
    let vendor = ids as u16;
    if vendor == 0xffff || vendor == 0 {
        return None;
    }
    let [_, interface, subclass, class] = config.read(address, 0x08).to_le_bytes();
    Some(Device { address, vendor, id: (ids >> 16) as u16, class, subclass, interface })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Machine(HashMap<(u8, u8, u8, u8), u32>);

    impl ConfigSpace for Machine {
        fn read(&mut self, a: Address, offset: u8) -> u32 {
            *self.0.get(&(a.bus, a.device, a.function, offset)).unwrap_or(&u32::MAX)
        }
    }

    impl Machine {
        fn add(&mut self, at: (u8, u8, u8), ids: u32, class: u32, multi: bool, behind: u8) {
            let mut set = |offset, value| self.0.insert((at.0, at.1, at.2, offset), value);
            set(0x00, ids);
            set(0x08, class << 8);
            set(0x0c, u32::from(multi) << 23);
            set(0x18, u32::from(behind) << 8);
        }
    }

    #[test]
    fn follows_bridges_and_functions() {
        let mut machine = Machine::default();
        machine.add((0, 0, 0), 0x1237_8086, 0x060000, false, 0);
        machine.add((0, 1, 0), 0x7000_8086, 0x060100, true, 0);
        machine.add((0, 1, 5), 0x7111_8086, 0x01018a, false, 0);
        // A second function that must be ignored: the first says there is none.
        machine.add((0, 0, 3), 0x1111_1111, 0x020000, false, 0);
        machine.add((0, 4, 0), 0x0001_1b36, 0x060400, false, 7);
        machine.add((7, 0, 0), 0xbeef_80ee, 0x030000, false, 0);
        // A bridge that leads back to its own bus.
        machine.add((7, 1, 0), 0x0001_1b36, 0x060400, false, 7);
        let mut names = Vec::new();
        scan(&mut machine, |d| names.push(format!("{} {}", d.address, d.kind())));
        assert_eq!(
            names,
            [
                "00:00.0 Host bridge",
                "00:01.0 ISA bridge",
                "00:01.5 IDE controller",
                "00:04.0 PCI bridge",
                "07:00.0 Graphics adapter",
                "07:01.0 PCI bridge",
            ]
        );
    }

    #[test]
    fn an_empty_machine_has_no_devices() {
        scan(&mut Machine::default(), |_| panic!("found a device"));
    }
}
