use std::cell::{Cell, RefCell};
use std::vec::Vec;

use super::*;

const LAPTOP: &[u8] = include_bytes!("../tests/laptop.aml");
const MACHINE: &[u8] = include_bytes!("../tests/machine.aml");

/// Memory with tables, and an embedded controller.
struct Fake {
    memory: Vec<u8>,
    clock: Cell<u64>,
    /// What was sent to the controller since its last answer.
    sent: RefCell<Vec<u32>>,
    answers: bool,
}

const START: usize = 0x1000;

impl Fake {
    /// Builds tables that lead to a program.
    fn new(program: &[u8]) -> Self {
        let mut memory = vec![0; START];
        let mut table = |name: &[u8; 4], body: &[u8]| {
            memory.resize(memory.len().next_multiple_of(64), 0);
            let start = memory.len();
            memory.extend(name);
            memory.extend((36 + body.len() as u32).to_le_bytes());
            memory.extend([if name == b"FACP" { 1 } else { 2 }, 0]);
            memory.extend(b"LUXE  TESTTEST\x01\0\0\0LUXE\x01\0\0\0");
            memory.extend(body);
            let sum = memory[start..].iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
            memory[start + 9] = 0u8.wrapping_sub(sum);
            start as u64
        };
        // An empty main program, and the real one in a second table.
        let main = table(b"DSDT", &[]);
        // As short as in ACPI 1.0.
        let mut fixed = vec![0u8; 116 - 36];
        let mut set = |at: usize, value: u32| {
            fixed[at - 36..at - 32].copy_from_slice(&value.to_le_bytes());
        };
        set(40, main as u32);
        set(56, 0x600);
        set(64, 0x604);
        fixed[88 - 36] = 4;
        fixed[89 - 36] = 2;
        let fixed = table(b"FACP", &fixed);
        let more = table(program[..4].try_into().unwrap(), &program[36..]);
        let mut list = fixed.to_le_bytes().to_vec();
        list.extend(more.to_le_bytes());
        let list = table(b"XSDT", &list);
        let mut root = b"RSD PTR \0LUXE  \x02\0\0\0\0\x24\0\0\0".to_vec();
        root.extend(list.to_le_bytes());
        root.extend([0; 4]);
        let sum =
            |bytes: &[u8]| 0u8.wrapping_sub(bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b)));
        root[8] = sum(&root[..20]);
        root[32] = sum(&root);
        memory[0x500..0x500 + root.len()].copy_from_slice(&root);
        Self { memory, clock: Cell::new(0), sent: RefCell::default(), answers: true }
    }
}

impl Hardware for Fake {
    fn read_memory(&self, address: u64, into: &mut [u8]) -> bool {
        let start = address as usize;
        let Some(bytes) = self.memory.get(start..start.saturating_add(into.len())) else {
            return false;
        };
        into.copy_from_slice(bytes);
        true
    }
    fn write_memory(&self, _: u64, _: &[u8]) {}

    fn read_port(&self, port: u16, _: u8) -> u32 {
        let sent = self.sent.borrow();
        match port {
            // Busy until the clock has moved on, then ready with an answer.
            0x66 if !self.answers => 0b10,
            0x66 => u32::from(sent.len() == 2 && sent[0] == 0x80),
            0x62 => {
                let place = sent[1];
                drop(sent);
                self.sent.borrow_mut().clear();
                // 3000 of 4000, and 47 degrees.
                match place {
                    0x10 => 3000 & 0xff,
                    0x11 => 3000 >> 8,
                    0x12 => 47,
                    _ => 0,
                }
            }
            _ => 0,
        }
    }
    fn write_port(&self, port: u16, _: u8, value: u32) {
        if port == 0x66 || port == 0x62 {
            self.sent.borrow_mut().push(value);
        }
    }
    fn read_pci(&self, _: (u8, u8, u8), _: u16, _: u8) -> u32 {
        u32::MAX
    }
    fn time(&self) -> u64 {
        self.clock.set(self.clock.get() + 10);
        self.clock.get()
    }
    fn sleep(&self, micros: u64) {
        self.clock.set(self.clock.get() + micros);
    }
}

#[test]
fn reads_a_laptop_through_its_controller() {
    let readings = Firmware::new(Fake::new(LAPTOP), 0x500).unwrap().read();
    // The second place for a battery is empty.
    let battery = Battery { percent: Some(75), state: State::Discharging, minutes: Some(180) };
    assert_eq!(readings.batteries, [battery]);
    assert_eq!(readings.is_plugged_in, Some(false));
    assert_eq!(readings.temperatures, [("CPUZ".into(), 470)]);
    let text = "battery\t75\tdischarging\t180\nmains\tno\ntemperature\tCPUZ\t470\n";
    assert_eq!(readings.to_text(), text);
}

#[test]
fn works_without_a_controller() {
    let readings = Firmware::new(Fake::new(MACHINE), 0x500).unwrap().read();
    let battery = Battery { percent: Some(25), state: State::Discharging, minutes: Some(60) };
    assert_eq!(readings.batteries, [battery]);
}

#[test]
fn a_controller_that_hangs_stops_nobody() {
    let fake = Fake { answers: false, ..Fake::new(LAPTOP) };
    let readings = Firmware::new(fake, 0x500).unwrap().read();
    // Nothing is made up.
    assert!(readings.batteries.is_empty() && readings.temperatures.is_empty());
}

#[test]
fn desktop_computers_have_nothing_to_ask() {
    assert!(Firmware::new(Fake::new(&LAPTOP[..36]), 0x500).is_none());
    assert!(Firmware::new(Fake::new(LAPTOP), 0x40).is_none());
}

#[test]
fn describes_unusual_batteries() {
    assert_eq!(describe(2, Some(1000), Some(3500), Some(4000)).minutes, Some(30));
    assert_eq!(describe(0, Some(0), Some(4100), Some(4000)).percent, Some(100));
    let unknown = Battery { percent: None, state: State::Discharging, minutes: None };
    assert_eq!(describe(1, None, None, Some(0)), unknown);
}
