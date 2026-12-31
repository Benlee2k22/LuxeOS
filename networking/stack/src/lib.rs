//! The work of the network service: addresses, names and connections.
//!
//! TCP, IP, DHCP and DNS come from the library `smoltcp`. This crate turns the
//! requests of programs into sockets, and what happens there into events. It
//! knows neither the system nor the card, so all of it runs in ordinary tests.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod card;
pub mod clock;
pub mod settings;
pub mod zones;

use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_network_protocol::{
    Address, Event, LONGEST_PIECE, Problem, Request, Status, WINDOW, parse_address,
};
use smoltcp::iface::{Config, Interface, PollResult, SocketHandle, SocketSet};
use smoltcp::phy::ChecksumCapabilities;
use smoltcp::socket::{dhcpv4, dns, icmp, tcp, udp};
use smoltcp::time::{Duration, Instant};
use smoltcp::wire::{
    DnsQueryType, EthernetAddress, HardwareAddress, Icmpv4Packet, Icmpv4Repr, IpAddress, IpCidr,
    Ipv4Address, Ipv4Cidr,
};

use card::Frames;
pub use card::{Card, LONGEST_FRAME};
use settings::Settings;

const SECOND: u64 = 1_000_000;
/// How long requests wait for an address, for example right after the start.
const ADDRESS_LIMIT: u64 = 10 * SECOND;
const CONNECT_LIMIT: u64 = 20 * SECOND;
const PING_LIMIT: u64 = 3 * SECOND;
/// After this time without an answer, a connection counts as broken.
const SILENCE_LIMIT: Duration = Duration::from_secs(60);
/// smoltcp gives up on a name server after ten seconds.
const SERVER_LIMIT: u64 = 9 * SECOND;
const TCP_BUFFER: usize = 128 * 1024;
/// Marks our pings among those of others.
const PING_MARK: u16 = 0x4c58;

/// What a request wants once the address is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goal {
    Connect(u16),
    Lookup,
    Ping,
}

enum Activity {
    /// This computer has no address yet.
    Waiting {
        host: String,
        goal: Goal,
        limit: u64,
    },
    Asking {
        query: dns::QueryHandle,
        goal: Goal,
        since: u64,
    },
    Connecting {
        socket: SocketHandle,
        address: Address,
        limit: u64,
    },
    Open(Connection),
    Pinging {
        number: u16,
        since: u64,
    },
    Watching,
    Over,
}

struct Connection {
    socket: SocketHandle,
    /// Bytes that the program can still receive.
    credit: usize,
    /// Bytes from the program that did not fit into the socket yet.
    unsent: VecDeque<u8>,
    /// The program has finished sending.
    is_finishing: bool,
    /// The program knows that the other side has finished.
    is_finished: bool,
}

pub struct Network {
    interface: Interface,
    sockets: SocketSet<'static>,
    dhcp: SocketHandle,
    dns: SocketHandle,
    ping: SocketHandle,
    time: SocketHandle,
    settings: Settings,
    has_cable: bool,
    address: Option<Ipv4Cidr>,
    router: Option<Ipv4Address>,
    servers: Vec<Ipv4Address>,
    card: [u8; 6],
    clients: BTreeMap<u64, Activity>,
    events: Vec<(u64, Event)>,
    next_ping: u16,
    next_port: u16,
    clock: clock::Clock,
    /// Watchers have to hear about it.
    has_news: bool,
}

fn instant(now: u64) -> Instant {
    Instant::from_micros(i64::try_from(now).unwrap_or(i64::MAX))
}

impl Network {
    /// `chance` must be different after every start, and hard to guess.
    pub fn new<C: Card>(
        card: &mut C,
        address: [u8; 6],
        settings: Settings,
        chance: u64,
        now: u64,
    ) -> Self {
        let mut config = Config::new(HardwareAddress::Ethernet(EthernetAddress(address)));
        config.random_seed = chance;
        let interface = Interface::new(config, &mut Frames(card), instant(now));
        let mut sockets = SocketSet::new(Vec::new());
        let dhcp = sockets.add(dhcpv4::Socket::new());
        let dns = sockets.add(dns::Socket::new(&[], Vec::new()));
        let packets =
            || icmp::PacketBuffer::new(vec![icmp::PacketMetadata::EMPTY; 16], vec![0; 4096]);
        let mut ping = icmp::Socket::new(packets(), packets());
        // This only fails for a socket that is bound already.
        let _ = ping.bind(icmp::Endpoint::Ident(PING_MARK));
        let packets = || udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 4], vec![0; 1024]);
        let mut time = udp::Socket::new(packets(), packets());
        let _ = time.bind(49152 + (chance >> 32) as u16 % 8000);
        let (ping, time) = (sockets.add(ping), sockets.add(time));
        let mut network = Self {
            interface,
            sockets,
            dhcp,
            dns,
            ping,
            time,
            settings: Settings::default(),
            has_cable: false,
            address: None,
            router: None,
            servers: Vec::new(),
            card: address,
            clients: BTreeMap::new(),
            events: Vec::new(),
            next_ping: chance as u16,
            next_port: 49152 + (chance >> 16) as u16 % 16000,
            clock: clock::Clock::new(chance),
            has_news: true,
        };
        network.change_settings(settings, now);
        network
    }

    /// Uses other settings from now on.
    pub fn change_settings(&mut self, settings: Settings, now: u64) {
        let is_same = self.settings.manual == settings.manual;
        self.settings = settings;
        if !is_same || self.address.is_none() {
            self.start_again();
        }
        self.use_servers(None);
        self.clock.change(self.settings.sets_clock, now);
        self.has_news = true;
    }

    /// The cable was plugged in or pulled out.
    pub fn set_cable(&mut self, has_cable: bool) {
        if self.has_cable != has_cable {
            self.has_cable = has_cable;
            // It may lead to another network now.
            self.start_again();
            self.has_news = true;
        }
    }

    /// Forgets the address and gets a new one.
    fn start_again(&mut self) {
        match self.settings.manual.clone() {
            Some(manual) if self.has_cable => {
                let [a, b, c, d] = manual.address;
                let address = Ipv4Cidr::new(Ipv4Address::new(a, b, c, d), manual.prefix);
                let router = manual.router.map(|[a, b, c, d]| Ipv4Address::new(a, b, c, d));
                self.use_address(Some(address), router);
            }
            _ => self.use_address(None, None),
        }
        self.sockets.get_mut::<dhcpv4::Socket>(self.dhcp).reset();
    }

    fn use_address(&mut self, address: Option<Ipv4Cidr>, router: Option<Ipv4Address>) {
        if self.address != address {
            // Connections cannot move to another address.
            self.end_connections();
        }
        (self.address, self.router) = (address, router);
        self.interface.update_ip_addrs(|all| {
            all.clear();
            if let Some(address) = address {
                let _ = all.push(IpCidr::Ipv4(address));
            }
        });
        let routes = self.interface.routes_mut();
        routes.remove_default_ipv4_route();
        if let Some(router) = router {
            // There is room, because the only route was just removed.
            let _ = routes.add_default_ipv4_route(router);
        }
        self.has_news = true;
    }

    /// Name servers from the settings come before those from the router.
    fn use_servers(&mut self, from_router: Option<Vec<Ipv4Address>>) {
        let convert = |[a, b, c, d]: Address| Ipv4Address::new(a, b, c, d);
        if !self.settings.servers.is_empty() {
            self.servers = self.settings.servers.iter().copied().map(convert).collect();
        } else if let Some(servers) = from_router {
            self.servers = servers;
        } else if let Some(manual) = &self.settings.manual {
            // Most routers answer questions about names themselves.
            self.servers = manual.router.into_iter().map(convert).collect();
        }
        let servers: Vec<IpAddress> = self.servers.iter().map(|&s| IpAddress::Ipv4(s)).collect();
        self.sockets.get_mut::<dns::Socket>(self.dns).update_servers(&servers);
        self.has_news = true;
    }

    fn end_connections(&mut self) {
        for (&client, activity) in &mut self.clients {
            if let Activity::Open(Connection { socket, .. }) | Activity::Connecting { socket, .. } =
                activity
            {
                self.sockets.remove(*socket);
                *activity = Activity::Over;
                self.events.push((client, Event::Failed(Problem::Lost)));
            }
        }
    }

    pub fn status(&self) -> Status {
        Status {
            has_cable: self.has_cable,
            address: self.address.map(|a| (a.address().octets(), a.prefix_len())),
            router: self.router.map(|router| router.octets()),
            servers: self.servers.iter().map(|server| server.octets()).collect(),
            is_automatic: self.settings.manual.is_none(),
            card: self.card,
            is_clock_set: self.clock.is_set(),
            ..Status::default()
        }
    }

    /// Carries out a request of a program. Clients have numbers of the caller's
    /// choice.
    pub fn request(&mut self, client: u64, request: Request, now: u64) {
        let is_new = !self.clients.contains_key(&client);
        match request {
            Request::Connect(host, port) if is_new && port > 0 => {
                self.begin(client, host, Goal::Connect(port), now);
            }
            Request::Lookup(host) if is_new => self.begin(client, host, Goal::Lookup, now),
            Request::Ping(host) if is_new => self.begin(client, host, Goal::Ping, now),
            Request::Watch if is_new => {
                self.clients.insert(client, Activity::Watching);
                self.events.push((client, Event::Status(self.status())));
            }
            // The caller has read the settings and calls `change_settings`.
            Request::Reload => {}
            // Later, the connection may just have ended without the program
            // knowing it yet.
            Request::Send(_) | Request::Taken(_) | Request::Finish if is_new => {
                self.fail(client, Problem::BadRequest);
            }
            Request::Send(bytes) => {
                if let Some(Activity::Open(connection)) = self.clients.get_mut(&client) {
                    let has_room = connection.unsent.len() + bytes.len() <= WINDOW;
                    if has_room && !connection.is_finishing {
                        connection.unsent.extend(bytes);
                        return;
                    }
                    self.fail(client, Problem::BadRequest);
                }
            }
            Request::Taken(count) => {
                if let Some(Activity::Open(connection)) = self.clients.get_mut(&client) {
                    connection.credit = (connection.credit + count as usize).min(WINDOW);
                }
            }
            Request::Finish => {
                if let Some(Activity::Open(connection)) = self.clients.get_mut(&client) {
                    connection.is_finishing = true;
                }
            }
            _ => self.fail(client, Problem::BadRequest),
        }
    }

    fn begin(&mut self, client: u64, host: String, goal: Goal, now: u64) {
        let activity = Activity::Waiting { host, goal, limit: now + ADDRESS_LIMIT };
        self.clients.insert(client, activity);
    }

    fn fail(&mut self, client: u64, problem: Problem) {
        self.close(client);
        self.clients.insert(client, Activity::Over);
        self.events.push((client, Event::Failed(problem)));
    }

    /// The program has gone.
    pub fn close(&mut self, client: u64) {
        match self.clients.remove(&client) {
            Some(Activity::Open(connection)) => {
                self.sockets.get_mut::<tcp::Socket>(connection.socket).abort();
                self.leaving(connection.socket);
            }
            Some(Activity::Connecting { socket, .. }) => {
                self.sockets.get_mut::<tcp::Socket>(socket).abort();
                self.leaving(socket);
            }
            Some(Activity::Asking { query, .. }) => {
                self.sockets.get_mut::<dns::Socket>(self.dns).cancel_query(query);
            }
            _ => {}
        }
    }

    /// Keeps a socket until the other side was told that the connection is over.
    fn leaving(&mut self, socket: SocketHandle) {
        // Numbers from the top never meet those of the caller.
        let mut number = u64::MAX;
        while self.clients.contains_key(&number) {
            number -= 1;
        }
        let connection = Connection {
            socket,
            credit: 0,
            unsent: VecDeque::new(),
            is_finishing: true,
            is_finished: true,
        };
        self.clients.insert(number, Activity::Open(connection));
    }

    pub fn take_events(&mut self) -> Vec<(u64, Event)> {
        core::mem::take(&mut self.events)
    }

    /// Does everything that can be done now. Returns when to call it again, unless
    /// something happens before.
    pub fn poll<C: Card>(&mut self, card: &mut C, now: u64) -> Option<u64> {
        let time = instant(now);
        self.work(now);
        let result = self.interface.poll(time, &mut Frames(card), &mut self.sockets);
        self.watch_address();
        // What has just come in needs another round, or it would stay unnoticed.
        // The caller comes back for it, with a new time.
        let is_busy = result != PollResult::None;

        if core::mem::take(&mut self.has_news) {
            let status = self.status();
            for (&client, activity) in &self.clients {
                if matches!(activity, Activity::Watching) {
                    self.events.push((client, Event::Status(status.clone())));
                }
            }
        }
        let mut next =
            self.interface.poll_at(time, &self.sockets).map(|at| at.total_micros() as u64);
        let mut earlier = |at: u64| next = Some(next.map_or(at, |next| next.min(at)));
        for activity in self.clients.values() {
            match activity {
                Activity::Waiting { limit, .. } | Activity::Connecting { limit, .. } => {
                    earlier(*limit);
                }
                Activity::Pinging { since, .. } => earlier(since + PING_LIMIT),
                _ => {}
            }
        }
        if let (Some(_), Some(at)) = (self.address, self.clock.next()) {
            earlier(at);
        }
        if is_busy { Some(now) } else { next }
    }

    /// Follows what the router says about addresses.
    fn watch_address(&mut self) {
        let event = self.sockets.get_mut::<dhcpv4::Socket>(self.dhcp).poll();
        if self.settings.manual.is_some() || !self.has_cable {
            return;
        }
        match event {
            Some(dhcpv4::Event::Configured(config)) => {
                let (address, router) = (config.address, config.router);
                let servers = config.dns_servers.iter().copied().collect();
                self.use_address(Some(address), router);
                self.use_servers(Some(servers));
            }
            Some(dhcpv4::Event::Deconfigured) if self.address.is_some() => {
                self.use_address(None, None);
            }
            _ => {}
        }
    }

    /// Moves every activity on.
    fn work(&mut self, now: u64) {
        self.read_pongs(now);
        self.work_on_clock(now);
        let clients: Vec<u64> = self.clients.keys().copied().collect();
        for client in clients {
            let Some(activity) = self.clients.remove(&client) else { continue };
            if let Some(activity) = self.go_on(client, activity, now) {
                self.clients.insert(client, activity);
            }
        }
    }

    /// Returns what the activity becomes. `None` forgets about the client.
    fn go_on(&mut self, client: u64, activity: Activity, now: u64) -> Option<Activity> {
        let mut say = |event: Event| self.events.push((client, event));
        Some(match activity {
            Activity::Waiting { host, goal, limit } => {
                if self.address.is_none() {
                    if now < limit && self.has_cable {
                        return Some(Activity::Waiting { host, goal, limit });
                    }
                    say(Event::Failed(Problem::NoNetwork));
                    return Some(Activity::Over);
                }
                if let Some(address) = parse_address(&host) {
                    return Some(self.reach(client, address, goal, now));
                }
                if self.servers.is_empty() {
                    say(Event::Failed(Problem::NoNameServer));
                    return Some(Activity::Over);
                }
                let dns = self.sockets.get_mut::<dns::Socket>(self.dns);
                match dns.start_query(self.interface.context(), &host, DnsQueryType::A) {
                    Ok(query) => Activity::Asking { query, goal, since: now },
                    Err(_) => {
                        say(Event::Failed(Problem::UnknownName));
                        Activity::Over
                    }
                }
            }
            Activity::Asking { query, goal, since } => {
                match self.sockets.get_mut::<dns::Socket>(self.dns).get_query_result(query) {
                    Err(dns::GetQueryResultError::Pending) => {
                        Activity::Asking { query, goal, since }
                    }
                    Ok(addresses) => match addresses.first() {
                        Some(IpAddress::Ipv4(address)) => {
                            let address = address.octets();
                            self.reach(client, address, goal, now)
                        }
                        None => {
                            say(Event::Failed(Problem::UnknownName));
                            Activity::Over
                        }
                    },
                    Err(dns::GetQueryResultError::Failed) => {
                        // The library does not tell "no answer" from "no such
                        // name", but the time does.
                        let is_silent = now - since >= SERVER_LIMIT;
                        let problem =
                            if is_silent { Problem::NoNameServer } else { Problem::UnknownName };
                        say(Event::Failed(problem));
                        Activity::Over
                    }
                }
            }
            Activity::Connecting { socket, address, limit } => {
                let tcp = self.sockets.get_mut::<tcp::Socket>(socket);
                match tcp.state() {
                    tcp::State::SynSent if now < limit => {
                        Activity::Connecting { socket, address, limit }
                    }
                    tcp::State::SynSent => {
                        self.sockets.remove(socket);
                        say(Event::Failed(Problem::NoAnswer));
                        Activity::Over
                    }
                    tcp::State::Closed => {
                        self.sockets.remove(socket);
                        say(Event::Failed(Problem::Refused));
                        Activity::Over
                    }
                    _ => {
                        say(Event::Connected(address));
                        say(Event::Room(WINDOW as u32));
                        Activity::Open(Connection {
                            socket,
                            credit: WINDOW,
                            unsent: VecDeque::new(),
                            is_finishing: false,
                            is_finished: false,
                        })
                    }
                }
            }
            Activity::Open(connection) => return self.carry(client, connection),
            Activity::Pinging { since, .. } if now >= since + PING_LIMIT => {
                say(Event::Failed(Problem::NoAnswer));
                Activity::Over
            }
            other => other,
        })
    }

    /// Goes on with a request now that the address is known.
    fn reach(&mut self, client: u64, address: Address, goal: Goal, now: u64) -> Activity {
        let [a, b, c, d] = address;
        let target = Ipv4Address::new(a, b, c, d);
        // Without a loop back to this computer, such addresses lead nowhere.
        if goal != Goal::Lookup && (target.is_loopback() || target.is_unspecified()) {
            self.events.push((client, Event::Failed(Problem::Refused)));
            return Activity::Over;
        }
        match goal {
            Goal::Lookup => {
                self.events.push((client, Event::Address(address)));
                Activity::Over
            }
            Goal::Connect(port) => {
                let buffer = || tcp::SocketBuffer::new(vec![0; TCP_BUFFER]);
                let mut tcp = tcp::Socket::new(buffer(), buffer());
                tcp.set_timeout(Some(SILENCE_LIMIT));
                tcp.set_keep_alive(Some(Duration::from_secs(25)));
                self.next_port = if self.next_port >= 65_000 { 49152 } else { self.next_port + 1 };
                let ours = self.next_port;
                if tcp.connect(self.interface.context(), (target, port), ours).is_err() {
                    self.events.push((client, Event::Failed(Problem::NoNetwork)));
                    return Activity::Over;
                }
                let socket = self.sockets.add(tcp);
                Activity::Connecting { socket, address, limit: now + CONNECT_LIMIT }
            }
            Goal::Ping => {
                self.next_ping = self.next_ping.wrapping_add(1);
                let number = self.next_ping;
                let request = Icmpv4Repr::EchoRequest {
                    ident: PING_MARK,
                    seq_no: number,
                    data: b"Luxe OS says hello to you.......",
                };
                let icmp = self.sockets.get_mut::<icmp::Socket>(self.ping);
                if let Ok(room) = icmp.send(request.buffer_len(), target.into()) {
                    let mut packet = Icmpv4Packet::new_unchecked(room);
                    request.emit(&mut packet, &ChecksumCapabilities::default());
                }
                Activity::Pinging { number, since: now }
            }
        }
    }

    /// Moves bytes between a program and its connection.
    fn carry(&mut self, client: u64, mut connection: Connection) -> Option<Activity> {
        let tcp = self.sockets.get_mut::<tcp::Socket>(connection.socket);
        // To the other side.
        let mut moved = 0;
        while !connection.unsent.is_empty() && tcp.can_send() {
            let (first, _) = connection.unsent.as_slices();
            match tcp.send_slice(first) {
                Ok(count) if count > 0 => {
                    connection.unsent.drain(..count);
                    moved += count;
                }
                _ => break,
            }
        }
        if moved > 0 {
            self.events.push((client, Event::Room(moved as u32)));
        }
        if connection.is_finishing && connection.unsent.is_empty() {
            // The socket sends what it still has before it closes.
            tcp.close();
        }
        // To the program.
        while connection.credit > 0 && tcp.can_recv() {
            let mut piece = vec![0; LONGEST_PIECE.min(connection.credit)];
            let Ok(count) = tcp.recv_slice(&mut piece) else { break };
            piece.truncate(count);
            connection.credit -= count;
            self.events.push((client, Event::Data(piece)));
        }
        if !connection.is_finished && !tcp.can_recv() && !tcp.may_recv() {
            connection.is_finished = true;
            let is_clean = matches!(tcp.recv(|_| (0, ())), Err(tcp::RecvError::Finished));
            if !is_clean {
                self.sockets.remove(connection.socket);
                self.events.push((client, Event::Failed(Problem::Lost)));
                return Some(Activity::Over);
            }
            self.events.push((client, Event::Finished));
        }
        if connection.is_finished && tcp.state() == tcp::State::Closed {
            // An aborted socket still has to send its last word.
            if tcp.remote_endpoint().is_some() {
                return Some(Activity::Open(connection));
            }
            self.sockets.remove(connection.socket);
            // Sockets without a program have large numbers. Nobody asks for them.
            return (client < u64::MAX / 2).then_some(Activity::Over);
        }
        Some(Activity::Open(connection))
    }

    fn read_pongs(&mut self, now: u64) {
        let icmp = self.sockets.get_mut::<icmp::Socket>(self.ping);
        while let Ok((bytes, from)) = icmp.recv() {
            let reply = Icmpv4Packet::new_checked(bytes)
                .and_then(|packet| Icmpv4Repr::parse(&packet, &ChecksumCapabilities::default()));
            let Ok(Icmpv4Repr::EchoReply { seq_no, .. }) = reply else { continue };
            let IpAddress::Ipv4(from) = from;
            for (&client, activity) in &mut self.clients {
                if let Activity::Pinging { number, since } = activity
                    && *number == seq_no
                {
                    let micros = u32::try_from(now - *since).unwrap_or(u32::MAX);
                    self.events.push((client, Event::Pong(from.octets(), micros)));
                    *activity = Activity::Over;
                }
            }
        }
    }

    /// Asks a time server, and reads its answers.
    fn work_on_clock(&mut self, now: u64) {
        let dns = self.sockets.get_mut::<dns::Socket>(self.dns);
        let is_online = self.address.is_some() && !self.servers.is_empty();
        self.clock.ask_for_server(is_online, dns, self.interface.context(), now);
        let udp = self.sockets.get_mut::<udp::Socket>(self.time);
        if self.clock.exchange(udp, now) {
            self.has_news = true;
        }
    }

    /// The seconds since 1970 in universal time, if a time server has just told
    /// them.
    pub fn take_time(&mut self) -> Option<u64> {
        self.clock.take()
    }
}

#[cfg(test)]
mod tests;
