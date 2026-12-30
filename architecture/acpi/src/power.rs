//! How to turn the computer off and restart it.

use crate::{HEADER, PhysicalMemory, tables, u32_at, u64_at};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Power {
    pub off: Option<PowerOff>,
    /// Port and value that restart the computer.
    pub restart: Option<(u16, u8)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerOff {
    /// Control ports, of which the second is often missing, with the 16-bit
    /// values that turn the computer off.
    pub control: [(u16, u16); 2],
    /// Port and value that give control over power to the system, if the
    /// firmware has it at first.
    pub take_over: Option<(u16, u8)>,
}

/// Reads the fixed table and the one with the firmware's own programs.
pub fn power<M: PhysicalMemory>(memory: &M, rsdp: u64) -> Power {
    let Some(fixed) = tables(memory, rsdp).ok().and_then(|mut t| t.find(|t| t[..4] == *b"FACP"))
    else {
        return Power::default();
    };
    Power { off: power_off(memory, fixed), restart: restart(fixed) }
}

fn restart(fixed: &[u8]) -> Option<(u16, u8)> {
    const SUPPORTED: u32 = 1 << 10;
    const PORTS: u8 = 1;
    if u32_at(fixed, 112)? & SUPPORTED == 0 || *fixed.get(116)? != PORTS {
        return None;
    }
    Some((u16::try_from(u64_at(fixed, 120)?).ok()?, *fixed.get(128)?))
}

fn power_off<M: PhysicalMemory>(memory: &M, fixed: &[u8]) -> Option<PowerOff> {
    let port = |at| u16::try_from(u32_at(fixed, at)?).ok();
    let programs = u64_at(fixed, 140)
        .filter(|&address| address != 0)
        .and_then(|address| crate::table(memory, address))
        .or_else(|| crate::table(memory, u64::from(u32_at(fixed, 40)?)))
        .filter(|t| t[..4] == *b"DSDT")?;
    let (first, second) = sleep_types(&programs[HEADER..])?;
    let value = |kind: u8| u16::from(kind & 7) << 10 | 1 << 13;
    let first_port = port(64).filter(|&port| port != 0)?;
    // The command port is only there if the firmware starts in control.
    let command = port(48).filter(|&port| port != 0);
    Some(PowerOff {
        control: [(first_port, value(first)), (port(68).unwrap_or(0), value(second))],
        take_over: command.zip(fixed.get(52).copied()).filter(|&(_, enable)| enable != 0),
    })
}

/// Finds the object `_S5_` in the firmware's programs, which describes the "off"
/// state. It is always a plain package of numbers, so no interpreter is needed.
fn sleep_types(program: &[u8]) -> Option<(u8, u8)> {
    const NAME: u8 = 0x08;
    const PACKAGE: u8 = 0x12;
    let at = program.windows(5).position(|w| w[..4] == *b"_S5_" && w[4] == PACKAGE)?;
    // The definition starts with a code and perhaps a mark for the root.
    let before = &program[..at];
    if !(before.ends_with(&[NAME]) || before.ends_with(&[NAME, b'\\'])) {
        return None;
    }
    let length_at = at + 5;
    // The two highest bits tell how many more bytes the length has.
    let more = usize::from(*program.get(length_at)? >> 6);
    let mut rest = program.get(length_at + 1 + more + 1..)?;
    let mut number = || {
        let (value, used) = match *rest {
            [0x0a, value, ..] => (value, 2),
            [0x0b, value, _, ..] => (value, 3),
            [value @ (0 | 1), ..] => (value, 1),
            _ => return None,
        };
        rest = &rest[used..];
        Some(value)
    };
    let first = number()?;
    Some((first, number().unwrap_or(first)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_types_in_every_notation() {
        let find = |package: &[u8]| {
            let mut program = b"\x10\x20_SB_junk_S5_\x08".to_vec();
            program.extend(b"_S5_\x12");
            program.extend(package);
            sleep_types(&program)
        };
        assert_eq!(find(&[0x06, 4, 0x0a, 5, 0x0a, 6, 0, 0]), Some((5, 6)));
        assert_eq!(find(&[0x06, 4, 0, 1, 0, 0]), Some((0, 1)));
        assert_eq!(find(&[0x47, 0, 1, 0x0b, 7, 0]), Some((7, 7)));
        assert_eq!(find(&[0x06, 4, 0xff]), None);
        assert_eq!(find(&[]), None);
        assert_eq!(sleep_types(b"_S5_\x12\x06\x04\x0a\x05"), None);
    }

    #[test]
    fn restart_port() {
        let mut fixed = vec![0; 129];
        assert_eq!(restart(&fixed), None);
        fixed[113] = 4;
        fixed[116] = 1;
        fixed[120..122].copy_from_slice(&0xcf9u16.to_le_bytes());
        fixed[128] = 6;
        assert_eq!(restart(&fixed), Some((0xcf9, 6)));
        assert_eq!(restart(&fixed[..100]), None);
    }
}
