//! The network service. The kernel starts it if there is a network card, and
//! again if it ever ends. It is the only program that touches the card.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use luxe_network::settings::{self, Settings};
use luxe_network::zones::{self, Zone};
use luxe_network::{Card as Cable, LONGEST_FRAME, Network};
use luxe_network_protocol::{Event, Request, SERVICE};
use luxe_sdk::messages::{Channel, Listener, Source, wait_any};
use luxe_sdk::network::Card;
use luxe_sdk::{Error, fail, files, system, time};

luxe_sdk::program!(main);

/// How often the cable and the time zone are looked at.
const LOOK: u64 = 2_000_000;
/// More programs have to wait. Every one needs a handle.
const MOST_CLIENTS: usize = 200;
/// Messages of one program before the others have their turn.
const TURN: usize = 64;

struct OurCard(Card);

impl Cable for OurCard {
    fn receive(&mut self, into: &mut [u8; LONGEST_FRAME]) -> Option<usize> {
        self.0.receive(into).ok()
    }

    fn send(&mut self, frame: &[u8]) {
        // If there is no room, the frame is lost, as it could be on the cable.
        let _ = self.0.send(frame);
    }
}

struct Client {
    number: u64,
    channel: Channel,
    /// Events that the program had no room for.
    waiting: VecDeque<Event>,
    is_gone: bool,
}

/// Knows the universal time once a server has told it.
struct Clock {
    zone: &'static Zone,
    /// The time from the server, and when it came.
    known: Option<(u64, u64)>,
    /// Difference to the local time that was set last.
    set: Option<i64>,
}

impl Clock {
    /// Sets the clock of the computer after news from a server, a change of the
    /// zone, or the start or end of summer.
    fn update(&mut self) {
        let Some((universal, since)) = self.known else { return };
        let now = universal + (time() - since) / 1_000_000;
        let local = self.zone.local(now);
        let difference = local as i64 - now as i64;
        if self.set != Some(difference) && system::set_date(local).is_ok() {
            self.set = Some(difference);
        }
    }
}

fn read_text(path: &str) -> String {
    String::from_utf8(files::read(path).unwrap_or_default()).unwrap_or_default()
}

fn chance() -> u64 {
    let mut bytes = [0; 8];
    match system::random(&mut bytes) {
        Ok(()) => u64::from_le_bytes(bytes),
        // Better than nothing. Encrypted connections refuse to work then.
        Err(_) => time().wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ system::date().to_seconds(),
    }
}

fn main() {
    let card = match Card::take() {
        Ok(card) => card,
        Err(Error::InUse) => fail!("The network is running already"),
        Err(e) => fail!("Cannot use the network card: {e}"),
    };
    let listener = match Listener::new(SERVICE) {
        Ok(listener) => listener,
        Err(e) => fail!("Cannot offer the network to programs: {e}"),
    };
    let Ok(state) = card.state() else { fail!("The card does not answer") };
    let mut card = OurCard(card);
    let settings = Settings::parse(&read_text(settings::PATH));
    let mut network = Network::new(&mut card, state.address, settings, chance(), time());
    let mut clock = Clock { zone: Zone::parse(&read_text(zones::PATH)), known: None, set: None };
    let mut clients: Vec<Client> = Vec::new();
    let mut last_number = 0;
    let mut next_look = 0;
    loop {
        let now = time();
        if now >= next_look {
            next_look = now + LOOK;
            network.set_cable(card.0.state().is_ok_and(|state| state.connected));
            clock.update();
        }
        while let Ok(channel) = listener.accept() {
            if clients.len() < MOST_CLIENTS {
                last_number += 1;
                let waiting = VecDeque::new();
                clients.push(Client { number: last_number, channel, waiting, is_gone: false });
            }
        }
        let mut has_more = false;
        for client in &mut clients {
            for turn in 0..=TURN {
                if turn == TURN {
                    has_more = true;
                    break;
                }
                match client.channel.receive() {
                    Ok((message, _)) => match Request::decode(&message) {
                        Some(Request::Reload) => {
                            let settings = Settings::parse(&read_text(settings::PATH));
                            network.change_settings(settings, now);
                            clock.zone = Zone::parse(&read_text(zones::PATH));
                            clock.update();
                        }
                        Some(request) => network.request(client.number, request, now),
                        None => {
                            client.is_gone = true;
                            break;
                        }
                    },
                    Err(Error::NotReady) => break,
                    Err(_) => {
                        client.is_gone = true;
                        break;
                    }
                }
            }
        }

        let next = network.poll(&mut card, now);
        if let Some(universal) = network.take_time() {
            clock.known = Some((universal, now));
            clock.set = None;
            clock.update();
        }
        for (number, event) in network.take_events() {
            // Clients are in the order of their numbers.
            if let Ok(index) = clients.binary_search_by_key(&number, |client| client.number) {
                clients[index].waiting.push_back(event);
            }
        }
        let mut is_full = false;
        for client in &mut clients {
            while let Some(mut event) = client.waiting.pop_front() {
                if let (Event::Status(status), Ok(state)) = (&mut event, card.0.state()) {
                    (status.received, status.sent) = (state.received, state.sent);
                }
                match client.channel.send(&event.encode(), None) {
                    Ok(()) => {}
                    Err(Error::NotReady) => {
                        client.waiting.push_front(event);
                        is_full = true;
                        break;
                    }
                    Err(_) => {
                        client.is_gone = true;
                        break;
                    }
                }
            }
        }
        clients.retain(|client| {
            if client.is_gone {
                network.close(client.number);
                // The other side should hear about it at once.
                has_more = true;
            }
            !client.is_gone
        });

        if has_more {
            continue;
        }
        let mut until = next_look.min(next.unwrap_or(u64::MAX));
        if is_full {
            // The kernel does not tell when a program has taken something.
            until = until.min(now + 2_000);
        }
        let mut sources: Vec<&dyn Source> = Vec::from([&card.0 as &dyn Source, &listener]);
        sources.extend(clients.iter().map(|client| &client.channel as &dyn Source));
        if let Err(e) = wait_any(&sources, Some(until)) {
            fail!("Cannot wait any more: {e}");
        }
    }
}
