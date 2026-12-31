//! Asks a server on the internet for the time, with the simple form of NTP.

use smoltcp::iface::Context;
use smoltcp::socket::{dns, udp};
use smoltcp::wire::{DnsQueryType, IpAddress};

/// A public time server.
const SERVER: &str = "time.cloudflare.com";
const PORT: u16 = 123;
const SECOND: u64 = 1_000_000;
/// Between two questions after an answer, and after none.
const PAUSE: u64 = 12 * 3600 * SECOND;
const TRY_AGAIN: u64 = 5 * 60 * SECOND;
const ANSWER_LIMIT: u64 = 4 * SECOND;
/// NTP counts from 1900.
const TO_1970: u64 = 2_208_988_800;
const LENGTH: usize = 48;

enum State {
    Off,
    /// Nothing to do before this time.
    Pause(u64),
    Asking(dns::QueryHandle),
    Found(IpAddress),
    /// The mark that the answer must repeat, and when it was sent.
    Waiting(IpAddress, u64, u64),
}

pub struct Clock {
    state: State,
    chance: u64,
    is_set: bool,
    new: Option<u64>,
}

impl Clock {
    pub fn new(chance: u64) -> Self {
        Self { state: State::Off, chance, is_set: false, new: None }
    }

    pub fn change(&mut self, is_on: bool, now: u64) {
        match (is_on, &self.state) {
            (true, State::Off) => self.state = State::Pause(now),
            // An open question for the name ends by itself.
            (false, _) => (self.state, self.is_set) = (State::Off, false),
            _ => {}
        }
    }

    pub fn is_set(&self) -> bool {
        self.is_set
    }

    pub fn take(&mut self) -> Option<u64> {
        self.new.take()
    }

    pub fn next(&self) -> Option<u64> {
        match self.state {
            State::Pause(until) => Some(until),
            State::Waiting(_, _, since) => Some(since + ANSWER_LIMIT),
            _ => None,
        }
    }

    pub fn ask_for_server(
        &mut self,
        is_online: bool,
        dns: &mut dns::Socket,
        context: &mut Context,
        now: u64,
    ) {
        match self.state {
            State::Pause(until) if is_online && now >= until => {
                self.state = match dns.start_query(context, SERVER, DnsQueryType::A) {
                    Ok(query) => State::Asking(query),
                    Err(_) => State::Pause(now + TRY_AGAIN),
                };
            }
            State::Asking(query) => match dns.get_query_result(query) {
                Err(dns::GetQueryResultError::Pending) => {}
                Ok(addresses) if !addresses.is_empty() => self.state = State::Found(addresses[0]),
                _ => self.state = State::Pause(now + TRY_AGAIN),
            },
            _ => {}
        }
    }

    /// Sends and receives. Returns whether there is a new time.
    pub fn exchange(&mut self, udp: &mut udp::Socket, now: u64) -> bool {
        match self.state {
            State::Found(server) => {
                // The mark takes the place of our own time, which concerns nobody.
                self.chance = self.chance.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(now | 1);
                let mark = self.chance ^ self.chance >> 29;
                let mut question = [0; LENGTH];
                question[0] = 0b00_100_011; // Version 4, from a client.
                question[40..].copy_from_slice(&mark.to_be_bytes());
                let _ = udp.send_slice(&question, (server, PORT));
                self.state = State::Waiting(server, mark, now);
            }
            State::Waiting(server, mark, since) => {
                while let Ok((bytes, from)) = udp.recv() {
                    if from.endpoint.addr == server
                        && from.endpoint.port == PORT
                        && let Some(seconds) = read_answer(bytes, mark, now - since)
                    {
                        self.new = Some(seconds);
                        self.is_set = true;
                        self.state = State::Pause(now + PAUSE);
                        return true;
                    }
                }
                if now >= since + ANSWER_LIMIT {
                    self.state = State::Pause(now + TRY_AGAIN);
                }
            }
            _ => while udp.recv().is_ok() {},
        }
        false
    }
}

/// Returns the seconds since 1970 in an answer, if it is one to our question.
fn read_answer(bytes: &[u8], mark: u64, trip: u64) -> Option<u64> {
    let bytes = bytes.first_chunk::<LENGTH>()?;
    let part = |at: usize| u32::from_be_bytes(core::array::from_fn(|i| bytes[at + i]));
    let is_server = bytes[0] & 7 == 4;
    // 3 means that the server does not know the time itself.
    let is_sure = bytes[0] >> 6 != 3 && (1..16).contains(&bytes[1]);
    let is_ours = u64::from(part(24)) << 32 | u64::from(part(28)) == mark;
    if !is_server || !is_sure || !is_ours {
        return None;
    }
    // The count starts again in 2036.
    let seconds = u64::from(part(40));
    let seconds = if seconds < TO_1970 { seconds + (1 << 32) } else { seconds } - TO_1970;
    let micros = (u64::from(part(44)) * SECOND) >> 32;
    Some(seconds + (micros + trip / 2 + SECOND / 2) / SECOND)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(seconds: u32, mark: u64) -> [u8; LENGTH] {
        let mut bytes = [0; LENGTH];
        (bytes[0], bytes[1]) = (0x24, 2);
        bytes[24..32].copy_from_slice(&mark.to_be_bytes());
        bytes[40..44].copy_from_slice(&seconds.to_be_bytes());
        bytes
    }

    #[test]
    fn answers_are_checked() {
        // The first second of 2027.
        let seconds = 1_798_761_600;
        let good = answer((seconds + TO_1970) as u32, 77);
        assert_eq!(read_answer(&good, 77, 0), Some(seconds));
        assert_eq!(read_answer(&good, 77, 1_200_000), Some(seconds + 1));
        assert_eq!(read_answer(&good, 78, 0), None);
        assert_eq!(read_answer(&good[..47], 77, 0), None);
        let mut unsure = good;
        unsure[0] = 0xe4;
        assert_eq!(read_answer(&unsure, 77, 0), None);
        // The year 2036 and later.
        assert_eq!(read_answer(&answer(100, 1), 1, 0), Some((1 << 32) + 100 - TO_1970));
    }
}
