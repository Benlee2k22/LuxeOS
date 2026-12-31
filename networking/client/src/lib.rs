//! Connections, questions about the network and downloads, for programs.
//!
//! The network service does the work. This crate talks to it.
#![no_std]

extern crate alloc;

mod chance;
mod download;

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use luxe_http::Stream;
use luxe_network_protocol::{Address, Event, LONGEST_PIECE, Request, SERVICE, WINDOW};
use luxe_sdk::messages::{Channel, Source, wait_any};
use luxe_sdk::{Error, sleep};

pub use download::{Download, Failure, get, get_part};
pub use luxe_http::Url;
pub use luxe_network_protocol::{Problem, Shown, Status};

/// A channel to the service.
struct Service(Channel);

impl Service {
    fn open() -> Result<Self, Problem> {
        // Without a card, nobody offers the service.
        Channel::connect(SERVICE).map(Self).map_err(|_| Problem::NoNetwork)
    }

    fn send(&self, request: &Request) -> Result<(), Problem> {
        let message = request.encode();
        loop {
            match self.0.send(&message, None) {
                Err(Error::NotReady) => sleep(1000),
                result => return result.map_err(|_| Problem::Lost),
            }
        }
    }

    /// Takes the next event, if there is one.
    fn next(&self) -> Result<Option<Event>, Problem> {
        match self.0.receive() {
            Ok((message, _)) => Event::decode(&message).map(Some).ok_or(Problem::Lost),
            Err(Error::NotReady) => Ok(None),
            Err(_) => Err(Problem::Lost),
        }
    }

    fn wait(&self) -> Result<Event, Problem> {
        loop {
            match self.next()? {
                Some(Event::Failed(problem)) => return Err(problem),
                Some(event) => return Ok(event),
                None => wait_any(&[&self.0], None).map_err(|_| Problem::Lost)?,
            }
        }
    }
}

/// Finds the address of a name.
pub fn lookup(host: &str) -> Result<Address, Problem> {
    let service = Service::open()?;
    service.send(&Request::Lookup(host.into()))?;
    loop {
        if let Event::Address(address) = service.wait()? {
            return Ok(address);
        }
    }
}

/// Asks another computer for an answer. Returns its address and the time that this
/// took, in microseconds.
pub fn ping(host: &str) -> Result<(Address, u32), Problem> {
    let service = Service::open()?;
    service.send(&Request::Ping(host.into()))?;
    loop {
        if let Event::Pong(address, micros) = service.wait()? {
            return Ok((address, micros));
        }
    }
}

/// Tells the service that its settings have changed.
pub fn reload() -> Result<(), Problem> {
    Service::open()?.send(&Request::Reload)
}

/// Follows the state of the network.
pub struct Watcher(Service);

impl Watcher {
    pub fn open() -> Result<Self, Problem> {
        let service = Service::open()?;
        service.send(&Request::Watch)?;
        Ok(Self(service))
    }

    /// The newest state, if it has changed since the last call. An error means
    /// that the service has ended.
    pub fn next(&self) -> Result<Option<Status>, Problem> {
        let mut newest = None;
        while let Some(event) = self.0.next()? {
            if let Event::Status(status) = event {
                newest = Some(status);
            }
        }
        Ok(newest)
    }

    /// The state right now.
    pub fn first(&self) -> Result<Status, Problem> {
        loop {
            if let Event::Status(status) = self.0.wait()? {
                return Ok(status);
            }
        }
    }
}

impl Source for Watcher {
    fn number(&self) -> u64 {
        self.0.0.number()
    }
}

/// A TCP connection.
pub struct Connection {
    service: Service,
    pub address: Address,
    /// Bytes that have come and were not read yet.
    waiting: VecDeque<u8>,
    /// Bytes that were read, but the service does not know yet.
    taken: usize,
    /// Bytes that may be sent.
    room: usize,
    is_finished: bool,
}

impl Connection {
    pub fn open(host: &str, port: u16) -> Result<Self, Problem> {
        let service = Service::open()?;
        service.send(&Request::Connect(host.into(), port))?;
        let address = loop {
            if let Event::Connected(address) = service.wait()? {
                break address;
            }
        };
        let waiting = VecDeque::new();
        Ok(Self { service, address, waiting, taken: 0, room: 0, is_finished: false })
    }

    /// Tells the other side that nothing more comes.
    pub fn finish(&mut self) -> Result<(), Problem> {
        self.service.send(&Request::Finish)
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Data(bytes) => self.waiting.extend(bytes),
            Event::Room(count) => self.room += count as usize,
            Event::Finished => self.is_finished = true,
            _ => {}
        }
    }
}

impl Stream for Connection {
    type Problem = Problem;

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Problem> {
        while self.waiting.is_empty() {
            if self.is_finished {
                return Ok(0);
            }
            let event = self.service.wait()?;
            self.handle(event);
        }
        // Take everything that is there, so that the service can go on.
        while let Some(event) = self.service.next()? {
            match event {
                // What came before the problem is still good.
                Event::Failed(problem) if self.waiting.is_empty() => return Err(problem),
                Event::Failed(_) => break,
                event => self.handle(event),
            }
        }
        let count = into.len().min(self.waiting.len());
        for (to, from) in into.iter_mut().zip(self.waiting.drain(..count)) {
            *to = from;
        }
        self.taken += count;
        if self.taken >= WINDOW / 4 {
            self.service.send(&Request::Taken(self.taken as u32))?;
            self.taken = 0;
        }
        Ok(count)
    }

    fn write(&mut self, from: &[u8]) -> Result<(), Problem> {
        for piece in from.chunks(LONGEST_PIECE) {
            while self.room < piece.len() {
                let event = self.service.wait()?;
                self.handle(event);
            }
            self.room -= piece.len();
            self.service.send(&Request::Send(Vec::from(piece)))?;
        }
        Ok(())
    }
}
