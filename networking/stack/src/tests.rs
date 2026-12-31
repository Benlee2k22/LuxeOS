//! Two computers on one imaginary cable. The other one is a small server.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use super::*;
use crate::settings::Manual;

type Frames2 = Rc<RefCell<VecDeque<Vec<u8>>>>;

/// One end of a cable that can lose frames.
struct End {
    to_us: Frames2,
    to_them: Frames2,
    /// Loses one frame in this many. 0 keeps all.
    loses: u32,
    count: u32,
}

impl Card for End {
    fn receive(&mut self, into: &mut [u8; LONGEST_FRAME]) -> Option<usize> {
        let frame = self.to_us.borrow_mut().pop_front()?;
        into[..frame.len()].copy_from_slice(&frame);
        Some(frame.len())
    }

    fn send(&mut self, frame: &[u8]) {
        self.count = self.count.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        if self.loses == 0 || !(self.count >> 16).is_multiple_of(self.loses) {
            self.to_them.borrow_mut().push_back(frame.to_vec());
        }
    }
}

const OURS: Address = [10, 0, 0, 2];
const THEIRS: Address = [10, 0, 0, 1];
const PORT: u16 = 80;

struct World {
    network: Network,
    card: End,
    server: Interface,
    server_card: End,
    sockets: SocketSet<'static>,
    tcp: SocketHandle,
    names: SocketHandle,
    now: u64,
    /// Everything that has come to our program.
    data: Vec<u8>,
    events: Vec<Event>,
}

impl World {
    fn new(loses: u32) -> Self {
        let (a, b) = (Frames2::default(), Frames2::default());
        let mut card = End { to_us: a.clone(), to_them: b.clone(), loses, count: 1 };
        let mut server_card = End { to_us: b, to_them: a, loses, count: 2 };
        let settings = Settings {
            manual: Some(Manual { address: OURS, prefix: 24, router: Some(THEIRS) }),
            servers: Vec::new(),
            sets_clock: false,
        };
        let mut network = Network::new(&mut card, [2, 0, 0, 0, 0, 2], settings, 99, 0);
        network.set_cable(true);
        let config = Config::new(HardwareAddress::Ethernet(EthernetAddress([2, 0, 0, 0, 0, 1])));
        let mut server = Interface::new(config, &mut card::Frames(&mut server_card), instant(0));
        server.update_ip_addrs(|all| {
            all.push(IpCidr::Ipv4(Ipv4Cidr::new(Ipv4Address::new(10, 0, 0, 1), 24))).unwrap();
        });
        let mut sockets = SocketSet::new(Vec::new());
        let buffer = || tcp::SocketBuffer::new(vec![0; 50_000]);
        let mut tcp = tcp::Socket::new(buffer(), buffer());
        tcp.listen(PORT).unwrap();
        let packets = || udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 4], vec![0; 2048]);
        let mut names = udp::Socket::new(packets(), packets());
        names.bind(53).unwrap();
        let (tcp, names) = (sockets.add(tcp), sockets.add(names));
        let (data, events) = (Vec::new(), Vec::new());
        Self { network, card, server, server_card, sockets, tcp, names, now: 0, data, events }
    }

    fn tcp(&mut self) -> &mut tcp::Socket<'static> {
        self.sockets.get_mut(self.tcp)
    }

    /// Lets a millisecond pass.
    fn step(&mut self) {
        self.now += 1000;
        self.network.poll(&mut self.card, self.now);
        let time = instant(self.now);
        self.server.poll(time, &mut card::Frames(&mut self.server_card), &mut self.sockets);
        self.answer_names();
        for (client, event) in self.network.take_events() {
            assert_eq!(client, 1);
            match event {
                Event::Data(bytes) => {
                    self.network.request(1, Request::Taken(bytes.len() as u32), self.now);
                    self.data.extend(bytes);
                }
                Event::Room(_) => {}
                event => self.events.push(event),
            }
        }
    }

    /// Knows the name `luxe.test`, and says no to all others.
    fn answer_names(&mut self) {
        let names = self.sockets.get_mut::<udp::Socket>(self.names);
        if let Ok((question, from)) = names.recv() {
            let is_known = question[12..].starts_with(b"\x04luxe\x04test\x00");
            let mut answer = question.to_vec();
            answer[2..4].copy_from_slice(if is_known { &[0x81, 0x80] } else { &[0x81, 0x83] });
            if is_known {
                answer[7] = 1;
                answer.extend([0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 10, 0, 0, 1]);
            }
            names.send_slice(&answer, from.endpoint).unwrap();
        }
    }

    fn until(&mut self, what: &str, limit: u32, mut done: impl FnMut(&mut Self) -> bool) {
        for _ in 0..limit {
            if done(self) {
                return;
            }
            self.step();
        }
        panic!("{what} did not happen: {:?}", self.events);
    }

    fn event(&mut self, limit: u32) -> Event {
        self.until("an event", limit, |world| !world.events.is_empty());
        self.events.remove(0)
    }
}

fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|n| (n * 7 + n / 251) as u8).collect()
}

/// Sends and receives through a connection, with and without losses.
#[test]
fn connections_carry_everything_in_both_directions() {
    for loses in [0, 25] {
        let mut world = World::new(loses);
        world.network.request(1, Request::Connect("luxe.test".into(), PORT), 0);
        assert_eq!(world.event(60_000), Event::Connected(THEIRS));
        let (up, down) = (pattern(100_000), pattern(700_000));
        for piece in up.chunks(LONGEST_PIECE) {
            world.network.request(1, Request::Send(piece.into()), world.now);
        }
        world.network.request(1, Request::Finish, world.now);
        let (mut got, mut given) = (Vec::new(), 0);
        world.until("all of it", 600_000, |world| {
            let tcp = world.tcp();
            while tcp.can_recv() {
                tcp.recv(|bytes| (bytes.len(), got.extend_from_slice(bytes))).unwrap();
            }
            if given < down.len() && tcp.can_send() {
                given += tcp.send_slice(&down[given..]).unwrap();
                if given == down.len() {
                    tcp.close();
                }
            }
            !world.events.is_empty()
        });
        assert_eq!(world.event(1), Event::Finished);
        assert!(got == up && world.data == down, "loses {loses}");
        world.network.close(1);
        world.until("the end", 30_000, |world| world.network.clients.is_empty());
        // DHCP, names, pings and time stay.
        assert_eq!(world.network.sockets.iter().count(), 4);
    }
}

/// A program that takes nothing must not fill the memory of the service.
#[test]
fn a_slow_program_holds_the_other_side_back() {
    let mut world = World::new(0);
    world.network.request(1, Request::Connect("10.0.0.1".into(), PORT), 0);
    let mut received = 0;
    for _ in 0..5000 {
        world.now += 1000;
        world.network.poll(&mut world.card, world.now);
        let time = instant(world.now);
        world.server.poll(time, &mut card::Frames(&mut world.server_card), &mut world.sockets);
        if world.tcp().can_send() {
            world.tcp().send_slice(&[1; 5000]).unwrap();
        }
        for (_, event) in world.network.take_events() {
            received += if let Event::Data(bytes) = event { bytes.len() } else { 0 };
        }
    }
    assert_eq!(received, WINDOW);
    // It goes on once the program takes something.
    world.network.request(1, Request::Taken(10_000), world.now);
    world.network.poll(&mut world.card, world.now);
    let more = world.network.take_events().into_iter().map(|(_, event)| match event {
        Event::Data(bytes) => bytes.len(),
        _ => 0,
    });
    assert_eq!(more.sum::<usize>(), 10_000);
}

#[test]
fn problems_are_told_apart() {
    let mut world = World::new(0);
    let mut ask = |request: Request, limit: u32| {
        world.network.close(1);
        world.network.request(1, request, world.now);
        world.event(limit)
    };
    let no = Event::Failed;
    assert_eq!(ask(Request::Lookup("luxe.test".into()), 1000), Event::Address(THEIRS));
    assert_eq!(ask(Request::Lookup("other.test".into()), 1000), no(Problem::UnknownName));
    assert_eq!(ask(Request::Connect("10.0.0.1".into(), 81), 1000), no(Problem::Refused));
    assert_eq!(ask(Request::Connect("127.0.0.1".into(), 80), 1000), no(Problem::Refused));
    assert_eq!(ask(Request::Connect("10.0.0.9".into(), 80), 21_000), no(Problem::NoAnswer));
    assert_eq!(ask(Request::Ping("10.0.0.9".into()), 4000), no(Problem::NoAnswer));
    assert_eq!(ask(Request::Connect("luxe.test".into(), 0), 10), no(Problem::BadRequest));
    assert_eq!(ask(Request::Send(vec![1]), 2), no(Problem::BadRequest));
}

#[test]
fn a_broken_cable_ends_connections() {
    let mut world = World::new(0);
    world.network.request(1, Request::Connect("10.0.0.1".into(), PORT), 0);
    assert_eq!(world.event(1000), Event::Connected(THEIRS));
    world.network.set_cable(false);
    assert_eq!(world.event(10), Event::Failed(Problem::Lost));
    assert_eq!(world.network.status().address, None);
    world.network.close(1);
    world.network.request(1, Request::Lookup("luxe.test".into()), world.now);
    assert_eq!(world.event(10), Event::Failed(Problem::NoNetwork));
    world.network.close(1);
    world.network.set_cable(true);
    world.network.request(1, Request::Lookup("luxe.test".into()), world.now);
    assert_eq!(world.event(5000), Event::Address(THEIRS));
}

#[test]
fn a_reset_is_not_a_clean_end() {
    let mut world = World::new(0);
    world.network.request(1, Request::Connect("10.0.0.1".into(), PORT), 0);
    assert_eq!(world.event(1000), Event::Connected(THEIRS));
    world.tcp().abort();
    assert_eq!(world.event(1000), Event::Failed(Problem::Lost));
}

/// Frames full of nonsense must never cause a panic.
#[test]
fn nonsense_from_the_cable_does_no_harm() {
    let mut world = World::new(0);
    world.network.request(1, Request::Connect("luxe.test".into(), PORT), 0);
    assert_eq!(world.event(1000), Event::Connected(THEIRS));
    // Damage real traffic, so that some of it gets far.
    let mut chance = 5u64;
    let mut random = |limit: usize| {
        chance = chance.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040);
        (chance >> 33) as usize % limit
    };
    for round in 0..60_000 {
        if world.tcp().can_send() {
            world.tcp().send_slice(&[3; 300]).unwrap();
        }
        world.step();
        world.data.clear();
        let mut frames = world.card.to_us.borrow_mut();
        for frame in frames.iter_mut() {
            if random(3) == 0 {
                let at = random(frame.len().min(70));
                frame[at] = random(256) as u8;
            }
            if random(20) == 0 {
                frame.truncate(random(frame.len()));
            }
        }
        frames.push_back((0..random(200)).map(|_| random(256) as u8).collect());
        drop(frames);
        // The connection may break. Then open a new one.
        if round % 500 == 499 {
            world.events.clear();
            world.network.close(1);
            world.tcp().abort();
            let _ = world.tcp().listen(PORT);
            world.network.request(1, Request::Connect("10.0.0.1".into(), PORT), world.now);
        }
    }
    assert!(world.network.sockets.iter().count() < 40);
}
