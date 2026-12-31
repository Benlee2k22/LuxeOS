//! Mice and tablets. They describe their own reports, bit by bit.

use alloc::vec::Vec;

use luxe_mouse::Report;

/// A number inside of a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Field {
    /// Reports with a number in front are told apart by it.
    report: Option<u8>,
    /// Place and size in bits, behind that number.
    place: u32,
    size: u32,
    min: i32,
    max: i32,
    is_relative: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    x: Option<Field>,
    y: Option<Field>,
    wheel: Option<Field>,
    buttons: [Option<Field>; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Movement {
    Relative(Report),
    /// The place on the screen, from 0 to 65,535, if this report has one. The
    /// movement in the report is 0.
    Absolute(Option<(u16, u16)>, Report),
}

impl Field {
    /// Reads the number, if this kind of report has it.
    fn read(&self, bytes: &[u8]) -> Option<i32> {
        let bytes = match self.report {
            Some(number) => bytes.split_first().filter(|(first, _)| **first == number)?.1,
            None => bytes,
        };
        let mut value: u32 = 0;
        for bit in 0..self.size {
            let at = self.place + bit;
            let byte = bytes.get(at as usize / 8)?;
            value |= u32::from(byte >> (at % 8) & 1) << bit;
        }
        // Whether there is a sign follows from the smallest value.
        let is_negative = self.min < 0 && value >> (self.size - 1) & 1 != 0;
        Some(if is_negative { (value | !0 << (self.size - 1)) as i32 } else { value as i32 })
    }

    fn on_screen(&self, bytes: &[u8]) -> Option<u16> {
        let range = i64::from(self.max) - i64::from(self.min);
        let value = i64::from(self.read(bytes)?.clamp(self.min, self.max)) - i64::from(self.min);
        (range > 0).then(|| (value * 65_535 / range) as u16)
    }
}

/// State that a description can keep and bring back.
#[derive(Clone, Copy, Default)]
struct Global {
    page: u32,
    min: i32,
    max: i32,
    size: u32,
    count: u32,
    report: Option<u8>,
}

impl Layout {
    /// Reads the description of the reports. `None` if there is no pointer in it.
    pub fn parse(mut bytes: &[u8]) -> Option<Self> {
        const MOST_BITS: u32 = 8 * 1024;
        let mut layout = Self::default();
        let mut global = Global::default();
        let mut kept: Vec<Global> = Vec::new();
        // Meanings for the next numbers.
        let mut usages: Vec<u32> = Vec::new();
        let mut range = (None, None);
        // Bits so far in each kind of report.
        let mut places: Vec<(Option<u8>, u32)> = Vec::new();
        while let Some((&head, rest)) = bytes.split_first() {
            // Long items are for things that nobody has made.
            if head == 0xfe {
                let length = usize::from(*rest.first()?);
                bytes = rest.get(length + 2..)?;
                continue;
            }
            let length = [0, 1, 2, 4][usize::from(head & 3)];
            let (data, rest) = rest.split_at_checked(length)?;
            bytes = rest;
            let mut value = [0; 4];
            value[..length].copy_from_slice(data);
            let unsigned = u32::from_le_bytes(value);
            let signed = match length {
                1 => i32::from(data[0] as i8),
                2 => i32::from(i16::from_le_bytes([data[0], data[1]])),
                _ => unsigned as i32,
            };
            match head & 0xfc {
                0x04 => global.page = unsigned,
                0x14 => global.min = signed,
                // Many devices forget that a number without a sign needs room.
                0x24 => global.max = if signed < global.min { unsigned as i32 } else { signed },
                0x74 => global.size = unsigned,
                0x94 => global.count = unsigned,
                0x84 => global.report = Some(unsigned as u8),
                0xa4 if kept.len() < 16 => kept.push(global),
                0xb4 => global = kept.pop()?,
                0x08 if usages.len() < 256 => {
                    usages.push(if length == 4 { unsigned } else { global.page << 16 | unsigned });
                }
                0x18 => range.0 = Some(global.page << 16 | unsigned & 0xffff),
                0x28 => range.1 = Some(global.page << 16 | unsigned & 0xffff),
                0x80 => {
                    let index = places.iter().position(|(report, _)| *report == global.report);
                    let index = index.unwrap_or_else(|| {
                        places.push((global.report, 0));
                        places.len() - 1
                    });
                    let place = &mut places[index].1;
                    let bits = global.size.checked_mul(global.count)?;
                    if place.checked_add(bits)? > MOST_BITS || places.len() > 64 {
                        return None;
                    }
                    const CONSTANT: u32 = 1;
                    const VARIABLE: u32 = 1 << 1;
                    const RELATIVE: u32 = 1 << 2;
                    let is_useful = unsigned & CONSTANT == 0
                        && unsigned & VARIABLE != 0
                        && (1..=32).contains(&global.size);
                    for number in 0..if is_useful { global.count } else { 0 } {
                        let usage = match range {
                            (Some(first), Some(last)) => {
                                Some(first.saturating_add(number)).filter(|&usage| usage <= last)
                            }
                            // The last meaning counts for all that follow.
                            _ => usages.get(number as usize).or(usages.last()).copied(),
                        };
                        let field = Field {
                            report: global.report,
                            place: places[index].1 + number * global.size,
                            size: global.size,
                            min: global.min,
                            max: global.max,
                            is_relative: unsigned & RELATIVE != 0,
                        };
                        layout.add(usage, field);
                    }
                    places[index].1 += bits;
                }
                _ => {}
            }
            // Meanings only last until the next main item.
            if head & 0x0c == 0 {
                usages.clear();
                range = (None, None);
            }
        }
        // A number in front of one kind of report means one in front of all.
        let is_pointer = layout.x.is_some() && layout.y.is_some() && layout.buttons[0].is_some();
        is_pointer.then_some(layout)
    }

    fn add(&mut self, usage: Option<u32>, field: Field) {
        let place = match usage {
            Some(0x1_0030) => &mut self.x,
            Some(0x1_0031) => &mut self.y,
            Some(0x1_0038) => &mut self.wheel,
            Some(usage @ 0x9_0001..=0x9_0003) => &mut self.buttons[usage as usize - 0x9_0001],
            _ => return,
        };
        place.get_or_insert(field);
    }

    /// Reads one report. `None` if it is about something else.
    pub fn read(&self, bytes: &[u8]) -> Option<Movement> {
        let value = |field: &Option<Field>| field.as_ref()?.read(bytes);
        let mut buttons = 0;
        for (index, field) in self.buttons.iter().enumerate() {
            buttons |= u8::from(value(field).unwrap_or(0) != 0) << index;
        }
        value(&self.buttons[0])?;
        // Wheels count upwards.
        let wheel = value(&self.wheel).unwrap_or(0).clamp(-100, 100).wrapping_neg();
        let (x, y) = (self.x.as_ref()?, self.y.as_ref()?);
        if x.is_relative {
            let axis = |field: &Field| field.read(bytes).unwrap_or(0).clamp(-10_000, 10_000);
            return Some(Movement::Relative(Report { x: axis(x), y: axis(y), buttons, wheel }));
        }
        let position = x.on_screen(bytes).zip(y.on_screen(bytes));
        Some(Movement::Absolute(position, Report { x: 0, y: 0, buttons, wheel }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mouse with three buttons and a wheel, as most of them describe it.
    const MOUSE: &[u8] = &[
        0x05, 1, 0x09, 2, 0xa1, 1, 0x09, 1, 0xa1, 0, 0x05, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1,
        0x95, 3, 0x75, 1, 0x81, 2, 0x95, 1, 0x75, 5, 0x81, 1, 0x05, 1, 0x09, 0x30, 0x09, 0x31,
        0x09, 0x38, 0x15, 0x81, 0x25, 0x7f, 0x75, 8, 0x95, 3, 0x81, 6, 0xc0, 0xc0,
    ];
    /// A tablet that tells places from 0 to 32,767, behind the number 5.
    const TABLET: &[u8] = &[
        0x05, 1, 0x09, 2, 0xa1, 1, 0x85, 5, 0x05, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1, 0x95, 3,
        0x75, 1, 0x81, 2, 0x95, 1, 0x75, 5, 0x81, 1, 0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0,
        0x26, 0xff, 0x7f, 0x75, 16, 0x95, 2, 0x81, 2, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7f, 0x75, 8,
        0x95, 1, 0x81, 6, 0xc0,
    ];

    #[test]
    fn mice_move_and_tablets_point() {
        let mouse = Layout::parse(MOUSE).unwrap();
        let report = Report { x: 5, y: -2, buttons: 0b101, wheel: -1 };
        assert_eq!(mouse.read(&[5, 5, 0xfe, 1]), Some(Movement::Relative(report)));
        assert_eq!(mouse.read(&[]), None);

        let tablet = Layout::parse(TABLET).unwrap();
        let report = Report { x: 0, y: 0, buttons: 1, wheel: 1 };
        let bytes = [5, 1, 0xff, 0x7f, 0, 0x40, 0xff];
        assert_eq!(tablet.read(&bytes), Some(Movement::Absolute(Some((65_535, 32_768)), report)));
        assert_eq!(tablet.read(&[4, 1, 0, 0, 0, 0, 0]), None, "another kind of report");
    }

    #[test]
    fn damaged_descriptions_do_no_harm() {
        for example in [MOUSE, TABLET] {
            for at in 0..example.len() {
                let _ = Layout::parse(&example[..at]);
                for value in 0..=255 {
                    let mut bad = example.to_vec();
                    bad[at] = value;
                    if let Some(layout) = Layout::parse(&bad) {
                        for length in 0..9 {
                            layout.read(&[0xff; 9][..length]);
                        }
                    }
                }
            }
        }
        // Sizes that would overflow.
        assert_eq!(
            Layout::parse(&[0x77, 255, 255, 255, 255, 0x97, 255, 255, 255, 255, 0x81, 2]),
            None
        );
    }
}
