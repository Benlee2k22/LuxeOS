//! Messages between programs and the service for the network.
//!
//! A program connects to the service [`SERVICE`]. Each connection does one thing:
//! it carries one TCP connection, asks one question or watches the network. The
//! first request decides which.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

pub const SERVICE: &str = "network";
/// Most bytes in [`Request::Send`] and [`Event::Data`].
pub const LONGEST_PIECE: usize = 1000;
/// Bytes that may be on their way to a program that it has not taken yet, and to
/// the service without its [`Event::Room`].
pub const WINDOW: usize = 128 * 1000;
pub const LONGEST_HOST: usize = 253;
/// Most name servers that are used.
pub const MOST_SERVERS: usize = 3;

pub type Address = [u8; 4];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Opens a connection to a name or address. `Event::Connected` or
    /// `Event::Failed` answers.
    Connect(String, u16),
    Send(Vec<u8>),
    /// The program has taken this many bytes and can receive as many more.
    Taken(u32),
    /// Nothing more will be sent.
    Finish,
    /// Asks for the address of a name. `Event::Address` answers.
    Lookup(String),
    /// Finds out how long another computer needs to answer. `Event::Pong`
    /// answers.
    Ping(String),
    /// Asks for `Event::Status`, now and whenever something changes.
    Watch,
    /// The settings on the disk have changed.
    Reload,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Connected(Address),
    Data(Vec<u8>),
    /// The program may send this many bytes more.
    Room(u32),
    /// The other side will not send any more.
    Finished,
    Failed(Problem),
    Address(Address),
    /// Who answered, and after how many microseconds.
    Pong(Address, u32),
    Status(Status),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// There is no card, no cable or no address.
    NoNetwork,
    UnknownName,
    /// The name servers do not answer.
    NoNameServer,
    /// Nobody offers this at that address.
    Refused,
    NoAnswer,
    /// The connection broke.
    Lost,
    /// The program broke the rules of this protocol.
    BadRequest,
}

const PROBLEMS: [Problem; 7] = [
    Problem::NoNetwork,
    Problem::UnknownName,
    Problem::NoNameServer,
    Problem::Refused,
    Problem::NoAnswer,
    Problem::Lost,
    Problem::BadRequest,
];

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::NoNetwork => "there is no network",
            Self::UnknownName => "this name does not exist",
            Self::NoNameServer => "the name servers do not answer",
            Self::Refused => "the other computer refused the connection",
            Self::NoAnswer => "there is no answer",
            Self::Lost => "the connection was lost",
            Self::BadRequest => "the request is not allowed",
        })
    }
}

/// The network at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// A cable is plugged in.
    pub has_cable: bool,
    /// The address of this computer and the length of its prefix.
    pub address: Option<(Address, u8)>,
    pub router: Option<Address>,
    pub servers: Vec<Address>,
    /// The address comes from the router and not from the settings.
    pub is_automatic: bool,
    /// Address of the card.
    pub card: [u8; 6],
    /// The clock was set over the network.
    pub is_clock_set: bool,
    /// Bytes since the start.
    pub received: u64,
    pub sent: u64,
}

impl Status {
    /// Whether other computers can be reached, as far as this one knows.
    pub fn is_online(&self) -> bool {
        self.has_cable && self.address.is_some()
    }
}

/// Shows an address the usual way.
pub struct Shown(pub Address);

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c, d] = self.0;
        write!(f, "{a}.{b}.{c}.{d}")
    }
}

/// Reads an address such as `192.168.1.2`.
pub fn parse_address(text: &str) -> Option<Address> {
    let mut address = [0; 4];
    let mut parts = text.split('.');
    for byte in &mut address {
        let part = parts.next()?;
        // Other programs read numbers with zeros in front in another way.
        let is_plain =
            part.bytes().all(|b| b.is_ascii_digit()) && (part == "0" || !part.starts_with('0'));
        *byte = part.parse().ok().filter(|_| is_plain)?;
    }
    parts.next().is_none().then_some(address)
}

/// Whether this can be the name of a computer.
pub fn is_host(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    let is_label = |label: &str| {
        (1..=63).contains(&label.len())
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    name.len() <= LONGEST_HOST && name.split('.').all(is_label)
}

/// Reads the parts of a message.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (value, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*value)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    fn rest(self) -> &'a [u8] {
        self.0
    }

    fn end(self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}

fn message(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(1 + parts.iter().map(|part| part.len()).sum::<usize>());
    bytes.push(kind);
    parts.iter().for_each(|part| bytes.extend_from_slice(part));
    bytes
}

fn host(bytes: &[u8]) -> Option<String> {
    let name = core::str::from_utf8(bytes).ok()?;
    is_host(name).then(|| name.into())
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Connect(host, port) => message(0, &[&port.to_le_bytes(), host.as_bytes()]),
            Self::Send(bytes) => message(1, &[bytes]),
            Self::Taken(count) => message(2, &[&count.to_le_bytes()]),
            Self::Finish => message(3, &[]),
            Self::Lookup(host) => message(4, &[host.as_bytes()]),
            Self::Ping(host) => message(5, &[host.as_bytes()]),
            Self::Watch => message(6, &[]),
            Self::Reload => message(7, &[]),
        }
    }

    /// Returns `None` for anything that a well-behaved program does not send.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader(bytes);
        let request = match reader.byte()? {
            0 => {
                let port = u16::from_le_bytes(reader.take()?);
                return Some(Self::Connect(host(reader.rest())?, port));
            }
            1 => {
                let bytes = reader.rest();
                return (bytes.len() <= LONGEST_PIECE).then(|| Self::Send(bytes.into()));
            }
            2 => Self::Taken(u32::from_le_bytes(reader.take()?)),
            3 => Self::Finish,
            4 => return Some(Self::Lookup(host(reader.rest())?)),
            5 => return Some(Self::Ping(host(reader.rest())?)),
            6 => Self::Watch,
            7 => Self::Reload,
            _ => return None,
        };
        reader.end().map(|()| request)
    }
}

impl Event {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Connected(address) => message(0, &[address]),
            Self::Data(bytes) => message(1, &[bytes]),
            Self::Room(count) => message(2, &[&count.to_le_bytes()]),
            Self::Finished => message(3, &[]),
            Self::Failed(problem) => {
                let number = PROBLEMS.iter().position(|other| other == problem).unwrap_or(0);
                message(4, &[&[number as u8]])
            }
            Self::Address(address) => message(5, &[address]),
            Self::Pong(address, micros) => message(6, &[address, &micros.to_le_bytes()]),
            Self::Status(status) => status.encode(),
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader(bytes);
        let event = match reader.byte()? {
            0 => Self::Connected(reader.take()?),
            1 => return Some(Self::Data(reader.rest().into())),
            2 => Self::Room(u32::from_le_bytes(reader.take()?)),
            3 => Self::Finished,
            4 => Self::Failed(*PROBLEMS.get(usize::from(reader.byte()?))?),
            5 => Self::Address(reader.take()?),
            6 => Self::Pong(reader.take()?, u32::from_le_bytes(reader.take()?)),
            7 => Self::Status(Status::decode(&mut reader)?),
            _ => return None,
        };
        reader.end().map(|()| event)
    }
}

impl Status {
    fn encode(&self) -> Vec<u8> {
        let flags = u8::from(self.has_cable)
            | u8::from(self.is_automatic) << 1
            | u8::from(self.is_clock_set) << 2
            | u8::from(self.address.is_some()) << 3
            | u8::from(self.router.is_some()) << 4;
        let (address, prefix) = self.address.unwrap_or_default();
        let servers = &self.servers[..self.servers.len().min(MOST_SERVERS)];
        message(
            7,
            &[
                &[flags, prefix, servers.len() as u8],
                &address,
                &self.router.unwrap_or_default(),
                &self.card,
                &self.received.to_le_bytes(),
                &self.sent.to_le_bytes(),
                servers.as_flattened(),
            ],
        )
    }

    fn decode(reader: &mut Reader) -> Option<Self> {
        let [flags, prefix, count] = reader.take()?;
        let has = |bit: u8| flags >> bit & 1 != 0;
        let (address, router): (Address, Address) = (reader.take()?, reader.take()?);
        Some(Self {
            has_cable: has(0),
            is_automatic: has(1),
            is_clock_set: has(2),
            address: has(3).then_some((address, prefix)),
            router: has(4).then_some(router),
            card: reader.take()?,
            received: u64::from_le_bytes(reader.take()?),
            sent: u64::from_le_bytes(reader.take()?),
            servers: (0..count).map(|_| reader.take()).collect::<Option<_>>()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_way() {
        for request in [
            Request::Connect("example.com".into(), 443),
            Request::Send(vec![0, 1, 255]),
            Request::Taken(70_000),
            Request::Finish,
            Request::Lookup("a-b.c".into()),
            Request::Ping("10.0.0.1".into()),
            Request::Watch,
            Request::Reload,
        ] {
            assert_eq!(Request::decode(&request.encode()), Some(request));
        }
        let status = Status {
            has_cable: true,
            address: Some(([10, 0, 2, 15], 24)),
            router: Some([10, 0, 2, 2]),
            servers: vec![[1, 1, 1, 1], [8, 8, 8, 8]],
            is_automatic: true,
            card: [1, 2, 3, 4, 5, 6],
            is_clock_set: false,
            received: u64::MAX,
            sent: 5,
        };
        let mut events = vec![
            Event::Connected([1, 2, 3, 4]),
            Event::Data(vec![9; LONGEST_PIECE]),
            Event::Room(12),
            Event::Finished,
            Event::Address([4, 3, 2, 1]),
            Event::Pong([1, 1, 1, 1], 1234),
            Event::Status(status),
            Event::Status(Status::default()),
        ];
        events.extend(PROBLEMS.map(Event::Failed));
        for event in events {
            assert_eq!(Event::decode(&event.encode()), Some(event));
        }
    }

    #[test]
    fn nonsense_is_refused() {
        for bytes in [&[][..], &[0], &[0, 1, 0], &[0, 1, 0, 0xff], &[2, 1], &[3, 0], &[9]] {
            assert_eq!(Request::decode(bytes), None, "{bytes:?}");
        }
        assert_eq!(Request::decode(&message(1, &[&[0; LONGEST_PIECE + 1]])), None);
        assert_eq!(Event::decode(&[4, 200]), None);
        assert_eq!(Event::decode(&message(7, &[&[0; 31]])), None);
        for name in
            ["", ".", "a..b", "-a", "a b", "ä.de", "a/b", &"a".repeat(64), &"a.".repeat(130)]
        {
            assert!(!is_host(name), "{name}");
        }
        assert!(is_host("example.com.") && is_host("127.0.0.1") && is_host("_x.y"));
    }

    #[test]
    fn addresses() {
        assert_eq!(parse_address("192.168.1.20"), Some([192, 168, 1, 20]));
        for text in ["", "1.2.3", "1.2.3.4.5", "1.2.3.256", "01.2.3.4", "+1.2.3.4", "1.2.3.", "a"] {
            assert_eq!(parse_address(text), None, "{text}");
        }
        assert_eq!(Shown([10, 0, 2, 15]).to_string(), "10.0.2.15");
    }
}
