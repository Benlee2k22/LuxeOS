//! Finds PCI devices and says what they are.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// Access to the configuration registers of devices.
pub trait ConfigSpace {
    /// `offset` is a multiple of 4. Missing devices read as all ones.
    fn read(&mut self, address: Address, offset: u8) -> u32;

    fn write(&mut self, address: Address, offset: u8, value: u32);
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

/// Capabilities in the PCI standard.
pub const MSI: u8 = 0x05;
pub const VENDOR: u8 = 0x09;
pub const MSI_X: u8 = 0x11;

const COMMAND: u8 = 0x04;

impl Device {
    /// Returns the physical address of a block of device registers, or `None`
    /// if that slot is empty or for I/O ports.
    pub fn memory<C: ConfigSpace>(&self, config: &mut C, slot: u8) -> Option<u64> {
        if slot > 5 {
            return None;
        }
        let low = config.read(self.address, 0x10 + slot * 4);
        let is_port = low & 1 != 0;
        let high = match low >> 1 & 0b11 {
            0b10 if slot < 5 => config.read(self.address, 0x14 + slot * 4),
            _ => 0,
        };
        let address = u64::from(high) << 32 | u64::from(low & !0xf);
        (!is_port && address != 0).then_some(address)
    }

    /// Returns the first I/O port of a block of ports.
    pub fn port<C: ConfigSpace>(&self, config: &mut C, slot: u8) -> Option<u16> {
        if slot > 5 {
            return None;
        }
        let value = config.read(self.address, 0x10 + slot * 4);
        let port = u16::try_from(value & !0b11).ok()?;
        (value & 1 != 0 && port != 0).then_some(port)
    }

    /// Lets the device answer on its registers and use memory by itself, and
    /// turns its old interrupt line off.
    pub fn enable<C: ConfigSpace>(&self, config: &mut C) {
        const MEMORY: u32 = 1 << 1;
        const BUS_MASTER: u32 = 1 << 2;
        const LINE_OFF: u32 = 1 << 10;
        // The upper half holds status bits that writing ones would clear.
        let command = config.read(self.address, COMMAND) & 0xffff;
        config.write(self.address, COMMAND, command | MEMORY | BUS_MASTER | LINE_OFF);
    }

    /// Turns the old interrupt line on again, for a driver that listens to it.
    pub fn use_line<C: ConfigSpace>(&self, config: &mut C) {
        const LINE_OFF: u32 = 1 << 10;
        let command = config.read(self.address, COMMAND) & 0xffff;
        config.write(self.address, COMMAND, command & !LINE_OFF);
    }

    /// The same for a device whose registers are I/O ports.
    pub fn enable_ports<C: ConfigSpace>(&self, config: &mut C) {
        const PORTS: u32 = 1;
        self.enable(config);
        let command = config.read(self.address, COMMAND) & 0xffff;
        config.write(self.address, COMMAND, command | PORTS);
    }

    /// Calls `visit` with the kind and offset of each capability until it
    /// returns something.
    pub fn find_capability<C: ConfigSpace, R>(
        &self,
        config: &mut C,
        mut visit: impl FnMut(&mut C, u8, u8) -> Option<R>,
    ) -> Option<R> {
        const HAS_LIST: u32 = 1 << 20;
        if config.read(self.address, COMMAND) & HAS_LIST == 0 {
            return None;
        }
        let mut offset = config.read(self.address, 0x34) as u8 & !3;
        // There is room for 48 capabilities. More means a loop.
        for _ in 0..48 {
            if offset < 0x40 {
                break;
            }
            let [kind, next, ..] = config.read(self.address, offset).to_le_bytes();
            if let Some(result) = visit(config, kind, offset) {
                return Some(result);
            }
            offset = next & !3;
        }
        None
    }

    /// Makes the device send its interrupts as messages: `value` written to
    /// `address`. Returns whether it can.
    pub fn enable_msi<C: ConfigSpace>(&self, config: &mut C, address: u64, value: u16) -> bool {
        self.find_capability(config, |config, kind, offset| {
            if kind != MSI {
                return None;
            }
            let control = config.read(self.address, offset);
            let is_wide = control & 1 << 23 != 0;
            config.write(self.address, offset + 4, address as u32);
            if is_wide {
                config.write(self.address, offset + 8, (address >> 32) as u32);
                config.write(self.address, offset + 12, value.into());
            } else {
                config.write(self.address, offset + 8, value.into());
            }
            // One message only, and on.
            config.write(self.address, offset, control & !(0b111 << 20) | 1 << 16);
            Some(())
        })
        .is_some()
    }

    /// Turns on MSI-X. Returns the slot and offset of its table, whose entries
    /// the caller has to fill in.
    pub fn enable_msi_x<C: ConfigSpace>(&self, config: &mut C) -> Option<(u8, u32)> {
        self.find_capability(config, |config, kind, offset| {
            if kind != MSI_X {
                return None;
            }
            let control = config.read(self.address, offset);
            let table = config.read(self.address, offset + 4);
            // On, and not masked as a whole.
            config.write(self.address, offset, control & !(1 << 30) | 1 << 31);
            Some((table as u8 & 0b111, table & !0b111))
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
        fn write(&mut self, a: Address, offset: u8, value: u32) {
            self.0.insert((a.bus, a.device, a.function, offset), value);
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
    fn registers_and_messages() {
        let mut machine = Machine::default();
        machine.add((0, 0, 0), 0x1237_8086, 0x060000, false, 0);
        machine.add((0, 3, 0), 0x2829_8086, 0x010601, false, 0);
        let mut device = None;
        scan(&mut machine, |d| device = Some(d));
        let device = device.unwrap();
        let at = device.address;
        machine.write(at, 0x04, 1 << 20);
        machine.write(at, 0x10, 0xe000 | 1);
        machine.write(at, 0x14, 0xfebf_0004);
        machine.write(at, 0x18, 0x1);
        machine.write(at, 0x34, 0x40);
        machine.write(at, 0x40, 0x0000_5001);
        machine.write(at, 0x50, 0x0080_4005);
        assert_eq!(device.memory(&mut machine, 0), None);
        assert_eq!(device.port(&mut machine, 0), Some(0xe000));
        assert_eq!(device.port(&mut machine, 1), None);
        assert_eq!(device.memory(&mut machine, 1), Some(0x1_febf_0000));
        // The list leads back to its start, which must not matter.
        assert_eq!(device.enable_msi_x(&mut machine), None);
        assert!(device.enable_msi(&mut machine, 0xfee0_1000, 0x40));
        assert_eq!(machine.read(at, 0x50), 0x0081_4005);
        assert_eq!(machine.read(at, 0x5c), 0x40);
        device.enable(&mut machine);
        assert_eq!(machine.read(at, 0x04), 0x406);
    }

    #[test]
    fn an_empty_machine_has_no_devices() {
        scan(&mut Machine::default(), |_| panic!("found a device"));
    }
}
