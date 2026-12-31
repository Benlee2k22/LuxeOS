use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use luxe_http::{Answer, Problem as HttpProblem, Stream, Url, request};
use luxe_network::zones::{self, Zone};
use luxe_network_protocol::Problem;
use luxe_sdk::{files, system};
use luxe_tls::{Problem as TlsProblem, Secure};

use crate::Connection;

const MOST_MOVES: usize = 10;
/// More certificates that the person trusts, besides those of the well-known
/// authorities.
const OWN_CERTIFICATES: &str = "/settings/certificates";

/// Why there is no file.
pub enum Failure {
    /// The connection, the encryption or the server.
    Problem(String),
    /// The server said no, with this number.
    Code(u16),
    /// Whoever received the file did not want to go on.
    Stopped,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Problem(text) => f.write_str(text),
            Self::Code(404 | 410) => f.write_str("the server has no such page"),
            Self::Code(401 | 403) => f.write_str("the server does not allow this"),
            Self::Code(429) => f.write_str("the server wants fewer requests"),
            Self::Code(code @ 500..) => write!(f, "the server has a problem ({code})"),
            Self::Code(code) => write!(f, "the server answered with {code}"),
            Self::Stopped => f.write_str("it was stopped"),
        }
    }
}

fn explain<P: fmt::Display>(problem: HttpProblem<P>) -> Failure {
    Failure::Problem(problem.to_string())
}

/// What is known when the contents start to come.
pub struct Download {
    /// Where the file really was.
    pub url: Url,
    /// Bytes of the file, if the server told.
    pub length: Option<u64>,
}

/// Seconds since 1970 in universal time, for certificates.
fn universal_time() -> u64 {
    let local = system::date().to_seconds();
    let text = files::read(zones::PATH).unwrap_or_default();
    let zone = Zone::parse(core::str::from_utf8(&text).unwrap_or(""));
    // One hour more or less around a change of clocks does not matter here.
    let difference = zone.local(local) as i64 - local as i64;
    local.saturating_add_signed(-difference)
}

fn own_certificates() -> Vec<Vec<u8>> {
    let items = files::list(OWN_CERTIFICATES).unwrap_or_default();
    let read = |(name, _): &(String, _)| files::read(&format!("{OWN_CERTIFICATES}/{name}")).ok();
    items.iter().filter_map(read).flat_map(|file| luxe_tls::certificates(&file)).collect()
}

/// Gets a file from the web. `start` hears about it before the first bytes, and
/// `receive` gets the contents piece by piece. Both can stop by returning an
/// error.
pub fn get(
    url: &Url,
    mut start: impl FnMut(&Download) -> Result<(), Failure>,
    mut receive: impl FnMut(&[u8]) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let mut url = url.clone();
    for _ in 0..MOST_MOVES {
        let connection = Connection::open(&url.host, url.port)
            .map_err(|problem: Problem| Failure::Problem(problem.to_string()))?;
        let next = if url.is_secure {
            let mut secure =
                Secure::connect(connection, &url.host, universal_time(), &own_certificates())
                    .map_err(|problem: TlsProblem<Problem>| {
                        Failure::Problem(problem.to_string())
                    })?;
            exchange(&mut secure, &url, &mut start, &mut receive)?
        } else {
            let mut connection = connection;
            exchange(&mut connection, &url, &mut start, &mut receive)?
        };
        match next {
            None => return Ok(()),
            // Whoever asked for a protected connection must not lose it.
            Some(next) if url.is_secure && !next.is_secure => {
                let text = "the server sends us to an address without encryption";
                return Err(Failure::Problem(text.into()));
            }
            Some(next) => url = next,
        }
    }
    Err(Failure::Problem("the server sends us from one address to the next".into()))
}

/// One request and its answer. Returns the new address if the page has moved.
fn exchange<S: Stream>(
    stream: &mut S,
    url: &Url,
    start: &mut dyn FnMut(&Download) -> Result<(), Failure>,
    receive: &mut dyn FnMut(&[u8]) -> Result<(), Failure>,
) -> Result<Option<Url>, Failure> {
    stream
        .write(request(url).as_bytes())
        .map_err(|problem| Failure::Problem(problem.to_string()))?;
    let (answer, mut body) = Answer::read(stream).map_err(explain)?;
    if answer.is_moved() {
        let link = answer.location.unwrap_or_default();
        let next = url.join(&link);
        let problem = || Failure::Problem("the server sends us to a wrong address".into());
        return next.map(Some).ok_or_else(problem);
    }
    if answer.code != 200 {
        return Err(Failure::Code(answer.code));
    }
    start(&Download { url: url.clone(), length: answer.length })?;
    loop {
        let part = body.next_part().map_err(explain)?;
        if part.is_empty() {
            return Ok(None);
        }
        receive(&part)?;
    }
}
