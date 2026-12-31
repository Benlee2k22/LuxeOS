//! Asks the programs of the firmware about batteries and temperatures.
//!
//! These programs are written in ACPI's own language, and an interpreter from the
//! library `acpi` runs them. They come from the maker of the computer and can do
//! anything, so this runs in a process of its own and not in the kernel.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod controller;
mod handler;

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use acpi::AcpiTables;
use acpi::aml::NoSendInterpreter;
use acpi::aml::namespace::{AmlName, NamespaceLevelKind};
use acpi::aml::object::{Object, WrappedObject};
use acpi::aml::op_region::RegionSpace;
use acpi::registers::FixedRegisters;
use acpi::sdt::fadt::Fadt;

use controller::Controller;
use handler::Adapter;

/// What the interpreter needs from the computer. Widths are in bytes: 1, 2, 4 or 8.
pub trait Hardware {
    /// Returns whether the whole range could be read.
    fn read_memory(&self, address: u64, into: &mut [u8]) -> bool;
    fn write_memory(&self, address: u64, from: &[u8]);
    fn read_port(&self, port: u16, width: u8) -> u32;
    fn write_port(&self, port: u16, width: u8, value: u32);
    /// Bus, device and function, and a register of that device.
    fn read_pci(&self, address: (u8, u8, u8), register: u16, width: u8) -> u32;
    /// Microseconds since the start.
    fn time(&self) -> u64;
    fn sleep(&self, micros: u64);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Charging,
    Discharging,
    /// Full, or kept at its level.
    Resting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: Option<u8>,
    pub state: State,
    /// Until it is empty or full.
    pub minutes: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Readings {
    pub batteries: Vec<Battery>,
    /// Missing if the computer does not say.
    pub is_plugged_in: Option<bool>,
    /// Name of the place and tenths of a degree Celsius.
    pub temperatures: Vec<(String, i32)>,
}

impl Readings {
    /// One fact per line, with tabs in between, as `REPORT_POWER` wants it.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        let number = |value: Option<u32>| value.map_or(String::new(), |value| format!("{value}"));
        for Battery { percent, state, minutes } in &self.batteries {
            let percent = number(percent.map(u32::from));
            let state = match state {
                State::Charging => "charging",
                State::Discharging => "discharging",
                State::Resting => "resting",
            };
            text += &format!("battery\t{percent}\t{state}\t{}\n", number(*minutes));
        }
        if let Some(answer) = self.is_plugged_in {
            text += if answer { "mains\tyes\n" } else { "mains\tno\n" };
        }
        for (name, value) in &self.temperatures {
            text += &format!("temperature\t{name}\t{value}\n");
        }
        text
    }
}

/// The parts of a computer that can be asked.
pub struct Firmware<H: Hardware + 'static> {
    hardware: Rc<H>,
    interpreter: NoSendInterpreter<Adapter<H>>,
    batteries: Vec<AmlName>,
    supplies: Vec<AmlName>,
    zones: Vec<AmlName>,
}

type Values = Vec<WrappedObject>;

/// Whether a device has one of these kinds, which are written in two ways.
fn is_kind(object: &Object, name: &str, number: u64) -> bool {
    match object {
        Object::Integer(value) => *value == number,
        Object::String(text) => text == name,
        _ => false,
    }
}

impl<H: Hardware + 'static> Firmware<H> {
    /// Loads the programs. Returns `None` if they know nothing about batteries or
    /// temperatures. In that case, none of them has run.
    pub fn new(hardware: H, root: u64) -> Option<Self> {
        let hardware = Rc::new(hardware);
        let adapter = Adapter::new(hardware.clone());
        // SAFETY: the adapter only hands out copies, and the root comes from the
        // bootloader. The library checks the sums of all tables.
        let tables = unsafe { AcpiTables::from_rsdp(adapter.clone(), root as usize) }.ok()?;
        let fixed = tables.find_table::<Fadt>()?;
        let registers = Arc::new(FixedRegisters::new(&fixed, adapter.clone()).ok()?);
        let main = tables.dsdt().ok()?;
        let interpreter = NoSendInterpreter::new(adapter, main.revision, registers, None);
        for table in core::iter::once(main).chain(tables.ssdts()) {
            const HEADER: usize = 36;
            const LARGEST: usize = 4 << 20;
            let length = (table.length as usize).clamp(HEADER, LARGEST);
            let mut bytes = alloc::vec![0; length];
            if hardware.read_memory(table.phys_address as u64, &mut bytes) {
                // The rest is of use even if one table has a mistake.
                let _ = interpreter.load_table(&bytes[HEADER..]);
            }
        }
        let mut firmware = Self {
            hardware: hardware.clone(),
            interpreter,
            batteries: Vec::new(),
            supplies: Vec::new(),
            zones: Vec::new(),
        };
        firmware.find_devices();
        if firmware.batteries.is_empty() && firmware.zones.is_empty() {
            return None;
        }
        // Hardly any battery can be asked without it.
        let controller = Box::new(Controller::new(hardware));
        firmware.interpreter.install_region_handler(RegionSpace::EmbeddedControl, controller);
        firmware.interpreter.initialize_namespace();
        Some(firmware)
    }

    pub fn hardware(&self) -> &H {
        &self.hardware
    }

    fn find_devices(&mut self) {
        // Kinds are texts, or the same text packed into a number.
        const BATTERY: (&str, u64) = ("PNP0C0A", 0x0a0c_d041);
        const SUPPLY: (&str, u64) = ("ACPI0003", u64::MAX);
        let (batteries, supplies, zones) =
            (&mut self.batteries, &mut self.supplies, &mut self.zones);
        let _ = self.interpreter.namespace.lock().traverse(|name, level| {
            if level.kind == NamespaceLevelKind::ThermalZone {
                zones.push(name.clone());
            }
            let kind = level.values.iter().find(|(name, _)| name.as_str() == "_HID");
            if let Some((_, (_, kind))) = kind {
                if is_kind(kind, BATTERY.0, BATTERY.1) {
                    batteries.push(name.clone());
                } else if is_kind(kind, SUPPLY.0, SUPPLY.1) {
                    supplies.push(name.clone());
                }
            }
            Ok(true)
        });
    }

    /// Runs a program of a device. `None` if there is none or if it fails.
    fn ask(&self, device: &AmlName, name: &str) -> Option<WrappedObject> {
        let name: AmlName = name.parse().ok()?;
        let path = name.resolve(device).ok()?;
        self.interpreter.evaluate_if_present(path, Vec::new()).ok().flatten()
    }

    fn ask_number(&self, device: &AmlName, name: &str) -> Option<u64> {
        self.ask(device, name)?.unwrap_transparent_reference().as_integer().ok()
    }

    /// Numbers in a list. What is unknown is missing.
    fn ask_list(&self, device: &AmlName, name: &str) -> Option<Vec<Option<u64>>> {
        const UNKNOWN: u64 = 0xffff_ffff;
        let object = self.ask(device, name)?.unwrap_transparent_reference();
        let Object::Package(values) = &*object else { return None };
        let values: &Values = values;
        let number = |value: &WrappedObject| {
            let value = value.clone().unwrap_transparent_reference();
            value.as_integer().ok().map(|n| n & UNKNOWN).filter(|&n| n != UNKNOWN)
        };
        Some(values.iter().map(number).collect())
    }

    pub fn read(&self) -> Readings {
        let is_plugged_in = self.supplies.iter().filter_map(|s| self.ask_number(s, "_PSR"));
        let is_plugged_in = is_plugged_in.reduce(|a, b| a | b).map(|value| value != 0);
        let temperature = |zone: &AmlName| {
            // Tenths of a kelvin. Zones that are off say nonsense.
            let value = i32::try_from(self.ask_number(zone, "_TMP")?).ok()? - 2_732;
            let name = zone.as_string();
            let name = name.rsplit(['.', '\\']).next().unwrap_or("").trim_end_matches('_');
            (-400..1_500).contains(&value).then(|| (name.into(), value))
        };
        Readings {
            batteries: self.batteries.iter().filter_map(|b| self.read_battery(b)).collect(),
            is_plugged_in,
            temperatures: self.zones.iter().filter_map(temperature).collect(),
        }
    }

    fn read_battery(&self, device: &AmlName) -> Option<Battery> {
        const IS_THERE: u64 = 1 << 4;
        if self.ask_number(device, "_STA").is_some_and(|state| state & IS_THERE == 0) {
            return None;
        }
        // The newer list has a version in front.
        let design = self.ask_list(device, "_BIX").map(|list| (list, 1));
        let (design, first) = design.or_else(|| Some((self.ask_list(device, "_BIF")?, 0)))?;
        let now = self.ask_list(device, "_BST")?;
        let get = |list: &[Option<u64>], at: usize| list.get(at).copied().flatten();
        let full = get(&design, first + 2).or_else(|| get(&design, first + 1));
        Some(describe(get(&now, 0)?, get(&now, 1), get(&now, 2), full))
    }
}

/// `rate` and the amounts have the same unit, per hour or not.
fn describe(state: u64, rate: Option<u64>, left: Option<u64>, full: Option<u64>) -> Battery {
    let full = full.filter(|&full| full > 0);
    let percent = left.zip(full).map(|(left, full)| (left * 100 / full).min(100) as u8);
    let state = match state & 0b11 {
        0b01 => State::Discharging,
        0b10 => State::Charging,
        _ => State::Resting,
    };
    let amount = match state {
        State::Discharging => left,
        State::Charging => left.zip(full).map(|(left, full)| full.saturating_sub(left)),
        State::Resting => None,
    };
    let minutes =
        amount.zip(rate.filter(|&rate| rate > 0)).map(|(amount, rate)| amount * 60 / rate);
    // A battery that was just plugged in says next to nothing about its rate.
    let minutes = minutes.filter(|&minutes| minutes < 48 * 60).map(|minutes| minutes as u32);
    Battery { percent, state, minutes }
}

#[cfg(test)]
mod tests;
