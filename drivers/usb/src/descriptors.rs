use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    Control,
    Isochronous,
    Bulk,
    Interrupt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// With bit 7 for data to the computer.
    pub address: u8,
    pub transfer: Transfer,
    pub packet: u16,
    /// How often to ask, in the unit of the speed.
    pub interval: u8,
    /// Packets in one go besides the first, for USB 3.
    pub burst: u8,
}

impl Endpoint {
    pub fn is_input(&self) -> bool {
        self.address & 0x80 != 0
    }

    /// The number of the endpoint in a USB 3 controller, from 2 to 31.
    pub fn index(&self) -> u8 {
        (self.address & 0xf) * 2 + u8::from(self.is_input())
    }
}

/// One function of a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub endpoints: Vec<Endpoint>,
    /// Bytes of the description of its reports.
    pub report_length: u16,
}

impl Interface {
    pub fn endpoint(&self, transfer: Transfer, is_input: bool) -> Option<Endpoint> {
        let mut all = self.endpoints.iter();
        all.find(|e| e.transfer == transfer && e.is_input() == is_input).copied()
    }

    pub fn is_keyboard(&self) -> bool {
        (self.class, self.subclass, self.protocol) == (3, 1, 1)
    }

    /// Mice, touchpads and whatever else describes its reports.
    pub fn is_pointer(&self) -> bool {
        self.class == 3 && self.protocol != 1
    }

    /// Sticks and drives that take SCSI commands over bulk transfers.
    pub fn is_storage(&self) -> bool {
        (self.class, self.subclass, self.protocol) == (8, 6, 0x50)
    }
}

/// Reads a configuration: its number and its interfaces, each in its normal
/// form.
pub fn interfaces(bytes: &[u8]) -> Option<(u8, Vec<Interface>)> {
    const CONFIGURATION: u8 = 2;
    const INTERFACE: u8 = 4;
    const ENDPOINT: u8 = 5;
    const REPORTS: u8 = 0x21;
    const COMPANION: u8 = 0x30;
    let &[_, CONFIGURATION, _, _, _, number, ..] = bytes else { return None };
    let mut all: Vec<Interface> = Vec::new();
    let mut rest = bytes;
    // Other forms of the last interface are left out.
    let mut is_normal = false;
    while let Some(&length) = rest.first() {
        let length = usize::from(length);
        if length < 2 || length > rest.len() {
            break;
        }
        let (part, next) = rest.split_at(length);
        rest = next;
        match *part {
            [_, INTERFACE, number, form, _, class, subclass, protocol, ..] => {
                is_normal = form == 0 && all.len() < 32;
                if is_normal {
                    let (endpoints, report_length) = (Vec::new(), 0);
                    all.push(Interface {
                        number,
                        class,
                        subclass,
                        protocol,
                        endpoints,
                        report_length,
                    });
                }
            }
            [_, REPORTS, _, _, _, _, 0x22, low, high, ..] if is_normal => {
                if let Some(interface) = all.last_mut() {
                    interface.report_length = u16::from_le_bytes([low, high]);
                }
            }
            [_, ENDPOINT, address, kind, low, high, interval, ..] if is_normal => {
                let transfer =
                    [Transfer::Control, Transfer::Isochronous, Transfer::Bulk, Transfer::Interrupt]
                        [usize::from(kind & 3)];
                let packet = u16::from_le_bytes([low, high]) & 0x7ff;
                let is_good = address & 0xf != 0 && (1..=1024).contains(&packet);
                if let Some(interface) =
                    all.last_mut().filter(|i| is_good && i.endpoints.len() < 30)
                {
                    let endpoint = Endpoint { address, transfer, packet, interval, burst: 0 };
                    interface.endpoints.push(endpoint);
                }
            }
            [_, COMPANION, burst, ..] if is_normal => {
                if let Some(endpoint) = all.last_mut().and_then(|i| i.endpoints.last_mut()) {
                    endpoint.burst = burst.min(15);
                }
            }
            _ => {}
        }
    }
    Some((number, all))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stick of USB 3, and a keyboard with a second form of its interface.
    const EXAMPLE: &[u8] = &[
        9, 2, 0, 0, 2, 7, 0, 0x80, 50, // Configuration 7.
        9, 4, 0, 0, 2, 8, 6, 0x50, 0, // Storage.
        7, 5, 0x81, 2, 0, 4, 0, 6, 0x30, 15, 0, 0, 0, // In, with a companion.
        7, 5, 0x02, 2, 0, 4, 0, 6, 0x30, 3, 0, 0, 0, // Out.
        9, 4, 1, 0, 1, 3, 1, 1, 0, // Keyboard.
        9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0, 7, 5, 0x83, 3, 8, 0, 10, // Reports.
        9, 4, 1, 1, 1, 3, 1, 1, 0, 7, 5, 0x84, 3, 8, 0, 10, // Its other form.
    ];

    #[test]
    fn functions_and_endpoints() {
        let (number, all) = interfaces(EXAMPLE).unwrap();
        assert_eq!((number, all.len()), (7, 2));
        assert!(all[0].is_storage() && all[1].is_keyboard() && !all[1].is_pointer());
        let input = all[0].endpoint(Transfer::Bulk, true).unwrap();
        assert_eq!((input.packet, input.burst, input.index()), (1024, 15, 3));
        assert_eq!(all[0].endpoint(Transfer::Bulk, false).unwrap().index(), 4);
        assert_eq!((all[1].report_length, all[1].endpoints.len()), (63, 1));
    }

    #[test]
    fn damaged_descriptions_do_no_harm() {
        for length in 0..EXAMPLE.len() {
            let _ = interfaces(&EXAMPLE[..length]);
            for value in [0, 1, 0xff] {
                let mut bad = EXAMPLE.to_vec();
                bad[length] = value;
                let _ = interfaces(&bad);
            }
        }
        assert_eq!(interfaces(&[]), None);
    }
}
