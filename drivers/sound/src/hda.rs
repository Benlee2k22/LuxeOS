//! The inside of a chip for High Definition Audio.
//!
//! Such a chip is a net of small units: converters, mixers, switches and the
//! sockets of the computer. Every maker connects them in another way, so the
//! driver has to find a path from a converter to each socket.

use alloc::vec::Vec;

/// 48 kHz, 16 bits, two channels.
pub const FORMAT: u16 = 0x0011;

/// Carries questions and orders to a chip.
pub trait Chip {
    /// Sends 20 bits to a unit. Returns its answer, or `None` without one.
    fn ask(&mut self, unit: u8, order: u32) -> Option<u32>;
}

const PARAMETER: u32 = 0xf_0000;
const CONNECTION: u32 = 0xf_0200;
const SOCKET: u32 = 0xf_1c00;
const CHOOSE_CONNECTION: u32 = 0x7_0100;
const POWER: u32 = 0x7_0500;
const STREAM: u32 = 0x7_0600;
const SOCKET_CONTROL: u32 = 0x7_0700;
const AMPLIFIER: u32 = 0x7_0c00;
const SET_FORMAT: u32 = 0x2_0000;
const SET_GAIN: u32 = 0x3_0000;

/// Numbers of parameters.
const PARTS: u32 = 0x04;
const GROUP_KIND: u32 = 0x05;
const ABILITIES: u32 = 0x09;
const SOCKET_ABILITIES: u32 = 0x0c;
const INPUT_GAIN: u32 = 0x0d;
const CONNECTIONS: u32 = 0x0e;
const OUTPUT_GAIN: u32 = 0x12;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Converter,
    Mixer,
    Switch,
    Socket,
    Other,
}

/// What a socket is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Output {
    Line,
    Speaker,
    Headphones,
}

struct Unit {
    kind: Kind,
    abilities: u32,
    inputs: Vec<u8>,
}

struct Net {
    first: u8,
    group: u8,
    units: Vec<Unit>,
}

impl Net {
    fn read<C: Chip>(chip: &mut C, group: u8) -> Option<Self> {
        let parts = chip.ask(group, PARAMETER | PARTS)?;
        let (first, count) = ((parts >> 16) as u8, (parts & 0xff) as u8);
        let units = (0..count).map_while(|index| first.checked_add(index));
        let units = units.map(|number| Unit::read(chip, number)).collect::<Option<_>>()?;
        Some(Self { first, group, units })
    }

    fn unit(&self, number: u8) -> Option<&Unit> {
        self.units.get(usize::from(number.checked_sub(self.first)?))
    }

    /// Finds the shortest way from a socket back to a converter. Each step is a
    /// unit and which of its inputs leads on.
    fn path(&self, socket: u8) -> Option<Vec<(u8, usize)>> {
        // For every unit that was reached: from where, and over which input.
        let mut reached: Vec<(u8, usize, usize)> = Vec::from([(socket, 0, 0)]);
        let mut next = 0;
        while let Some(&(number, ..)) = reached.get(next) {
            let unit = self.unit(number);
            if unit.is_some_and(|unit| unit.kind == Kind::Converter) {
                let mut path = Vec::from([(number, 0)]);
                let mut at = next;
                while at != 0 {
                    let (_, before, input) = reached[at];
                    path.insert(0, (reached[before].0, input));
                    at = before;
                }
                return Some(path);
            }
            let inputs = unit.map_or(&[][..], |unit| &unit.inputs);
            for (index, &input) in inputs.iter().enumerate() {
                // Sockets inside of a path would be microphones.
                let is_useful = self
                    .unit(input)
                    .is_some_and(|unit| !matches!(unit.kind, Kind::Socket | Kind::Other));
                if is_useful && !reached.iter().any(|&(other, ..)| other == input) {
                    reached.push((input, next, index));
                }
            }
            next += 1;
        }
        None
    }
}

impl Unit {
    fn read<C: Chip>(chip: &mut C, number: u8) -> Option<Self> {
        let abilities = chip.ask(number, PARAMETER | ABILITIES)?;
        let kind = match abilities >> 20 & 0xf {
            0 => Kind::Converter,
            2 => Kind::Mixer,
            3 => Kind::Switch,
            4 => Kind::Socket,
            _ => Kind::Other,
        };
        // Digital converters need cables that take digital sound.
        let is_digital = abilities & 1 << 9 != 0;
        let kind = if kind == Kind::Converter && is_digital { Kind::Other } else { kind };
        let has_inputs = abilities & 1 << 8 != 0;
        let inputs = if has_inputs { read_inputs(chip, number)? } else { Vec::new() };
        Some(Self { kind, abilities, inputs })
    }
}

fn read_inputs<C: Chip>(chip: &mut C, number: u8) -> Option<Vec<u8>> {
    let length = chip.ask(number, PARAMETER | CONNECTIONS)?;
    let is_long = length & 0x80 != 0;
    let count = length & 0x7f;
    let (per_answer, bits) = if is_long { (2, 16) } else { (4, 8) };
    let mut inputs = Vec::new();
    let mut answer = 0;
    for index in 0..count {
        if index % per_answer == 0 {
            answer = chip.ask(number, CONNECTION | index)?;
        }
        let entry = answer >> (index % per_answer * bits) & ((1 << bits) - 1);
        let is_range = entry >> (bits - 1) != 0;
        let unit = u8::try_from(entry & ((1 << (bits - 1)) - 1)).ok()?;
        // A range goes on from the last entry.
        match inputs.last() {
            Some(&last) if is_range && last < unit => inputs.extend(last + 1..=unit),
            _ => inputs.push(unit),
        }
    }
    Some(inputs)
}

/// Lets sound through a unit at its normal strength.
fn open<C: Chip>(chip: &mut C, group: u8, number: u8, unit: &Unit, input: usize) -> Option<()> {
    const OUT: u32 = 1 << 15;
    const IN: u32 = 1 << 14;
    const BOTH_SIDES: u32 = 0b11 << 12;
    let own = unit.abilities & 1 << 3 != 0;
    let mut set = |direction: u32, parameter: u32, index: u32| {
        let asked = if own { number } else { group };
        // The lowest bits say at which step nothing gets louder or quieter.
        let normal = chip.ask(asked, PARAMETER | parameter)? & 0x7f;
        chip.ask(number, SET_GAIN | direction | BOTH_SIDES | index << 8 | normal).map(|_| ())
    };
    if unit.abilities & 1 << 2 != 0 {
        set(OUT, OUTPUT_GAIN, 0)?;
    }
    if unit.abilities & 1 << 1 != 0 && unit.kind != Kind::Socket {
        set(IN, INPUT_GAIN, input as u32)?;
    }
    if unit.kind != Kind::Mixer && unit.inputs.len() > 1 {
        chip.ask(number, CHOOSE_CONNECTION | input as u32)?;
    }
    Some(())
}

/// Leads a stream to all sockets for speakers and headphones. Returns those that
/// work.
pub fn connect<C: Chip>(chip: &mut C, stream: u8) -> Vec<Output> {
    let mut found = Vec::new();
    let Some(parts) = chip.ask(0, PARAMETER | PARTS) else { return found };
    let (first, count) = ((parts >> 16) as u8, (parts & 0xff) as u8);
    for group in (0..count).filter_map(|index| first.checked_add(index)) {
        const AUDIO: u32 = 1;
        if chip.ask(group, PARAMETER | GROUP_KIND).is_none_or(|kind| kind & 0xff != AUDIO) {
            continue;
        }
        chip.ask(group, POWER);
        if let Some(net) = Net::read(chip, group) {
            let sockets =
                (0..net.units.len() as u8).filter_map(|index| net.first.checked_add(index));
            found.extend(sockets.filter_map(|number| connect_socket(chip, &net, number, stream)));
        }
    }
    found
}

fn connect_socket<C: Chip>(chip: &mut C, net: &Net, number: u8, stream: u8) -> Option<Output> {
    net.unit(number).filter(|unit| unit.kind == Kind::Socket)?;
    let is_output = chip.ask(number, PARAMETER | SOCKET_ABILITIES)? & 1 << 4 != 0;
    let description = chip.ask(number, SOCKET)?;
    let output = match description >> 20 & 0xf {
        0 => Output::Line,
        1 => Output::Speaker,
        2 => Output::Headphones,
        _ => return None,
    };
    // Some boards leave parts of the chip unused.
    let is_there = description >> 30 != 1;
    if !is_output || !is_there {
        return None;
    }
    let path = net.path(number)?;
    for &(unit_number, input) in &path {
        let unit = net.unit(unit_number)?;
        chip.ask(unit_number, POWER);
        open(chip, net.group, unit_number, unit, input)?;
    }
    let &(converter, _) = path.last()?;
    chip.ask(converter, SET_FORMAT | u32::from(FORMAT))?;
    chip.ask(converter, STREAM | u32::from(stream) << 4)?;
    const OUTPUT_ON: u32 = 1 << 6;
    const FOR_HEADPHONES: u32 = 1 << 7;
    let strength = if output == Output::Headphones { FOR_HEADPHONES } else { 0 };
    chip.ask(number, SOCKET_CONTROL | OUTPUT_ON | strength)?;
    // Laptops switch the amplifier of their speakers off otherwise. Sockets
    // without one ignore this.
    chip.ask(number, AMPLIFIER | 0b10);
    Some(output)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// A chip with answers from a table. It keeps all orders.
    #[derive(Default)]
    struct Fake {
        answers: HashMap<(u8, u32), u32>,
        orders: Vec<(u8, u32)>,
    }

    impl Chip for Fake {
        fn ask(&mut self, unit: u8, order: u32) -> Option<u32> {
            if order >> 16 != 0xf {
                self.orders.push((unit, order));
                return Some(0);
            }
            Some(self.answers.get(&(unit, order)).copied().unwrap_or(0))
        }
    }

    impl Fake {
        fn set(&mut self, unit: u8, order: u32, answer: u32) {
            self.answers.insert((unit, order), answer);
        }

        fn unit(&mut self, number: u8, kind: u32, abilities: u32, inputs: &[u8]) {
            let has_inputs = u32::from(!inputs.is_empty()) << 8;
            self.set(number, PARAMETER | ABILITIES, kind << 20 | abilities | has_inputs);
            self.set(number, PARAMETER | CONNECTIONS, inputs.len() as u32);
            for (index, part) in inputs.chunks(4).enumerate() {
                let bytes = part.iter().rev().fold(0, |all, &b| all << 8 | u32::from(b));
                self.set(number, CONNECTION | (index as u32 * 4), bytes);
            }
        }
    }

    /// Two converters, a mixer that hears both, a digital converter, and three
    /// sockets: speakers behind the mixer, headphones behind a switch, and a
    /// microphone.
    fn chip() -> Fake {
        let mut chip = Fake::default();
        chip.set(0, PARAMETER | PARTS, 1 << 16 | 1);
        chip.set(1, PARAMETER | GROUP_KIND, 1);
        chip.set(1, PARAMETER | PARTS, 2 << 16 | 8);
        chip.set(1, PARAMETER | OUTPUT_GAIN, 0x33);
        chip.unit(2, 0, 1 << 2, &[]);
        chip.unit(3, 0, 1 << 9, &[]);
        chip.unit(4, 0, 0, &[]);
        chip.unit(5, 2, 1 << 1, &[9, 4]);
        chip.unit(6, 3, 0, &[3, 5, 2]);
        chip.unit(7, 4, 0, &[5]);
        chip.unit(8, 4, 1 << 2, &[6]);
        chip.unit(9, 4, 0, &[]);
        for (socket, kind) in [(7, 1), (8, 2), (9, 0xa)] {
            chip.set(socket, PARAMETER | SOCKET_ABILITIES, 1 << 4);
            chip.set(socket, SOCKET, kind << 20);
        }
        chip
    }

    #[test]
    fn finds_paths_through_a_chip() {
        let mut chip = chip();
        assert_eq!(connect(&mut chip, 3), [Output::Speaker, Output::Headphones]);
        // The mixer hears the converter on its second input.
        assert!(chip.orders.contains(&(5, SET_GAIN | 0x7000 | 1 << 8)));
        assert!(chip.orders.contains(&(4, STREAM | 3 << 4)));
        // The switch goes straight to the first converter, not to the digital one.
        assert!(chip.orders.contains(&(6, CHOOSE_CONNECTION | 2)));
        assert!(chip.orders.contains(&(2, SET_GAIN | 0xb000 | 0x33)));
        assert!(chip.orders.contains(&(8, SOCKET_CONTROL | 0xc0)));
        assert!(!chip.orders.iter().any(|&(unit, _)| unit == 3 || unit == 9));
    }

    #[test]
    fn circles_and_nonsense_end() {
        let mut chip = chip();
        chip.unit(5, 2, 0, &[6]);
        chip.unit(6, 3, 0, &[5, 5, 200]);
        assert_eq!(connect(&mut chip, 1), []);
        chip.set(1, PARAMETER | PARTS, 0xff << 16 | 0xff);
        assert_eq!(connect(&mut chip, 1), []);
    }

    #[test]
    fn ranges_of_inputs_are_complete() {
        let mut chip = Fake::default();
        chip.unit(5, 2, 0, &[2, 0x80 | 5, 9]);
        assert_eq!(read_inputs(&mut chip, 5), Some(vec![2, 3, 4, 5, 9]));
    }
}
