//! Talks to the server side of `rustls` in another thread.

use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};

use rustls::pki_types::PrivatePkcs8KeyDer;
use rustls::{ServerConfig, ServerConnection};

use super::*;

const AUTHORITY: &[u8] = include_bytes!("../tests/authority.der");
const KEY: &[u8] = include_bytes!("../tests/server.key");
const GOOD: &[u8] = include_bytes!("../tests/good.der");
const OTHER: &[u8] = include_bytes!("../tests/other.der");
const EXPIRED: &[u8] = include_bytes!("../tests/expired.der");
/// Summer 2026.
const NOW: u64 = 1_782_000_000;

/// One end of a pair of pipes.
struct Pipe {
    from: Receiver<Vec<u8>>,
    to: Sender<Vec<u8>>,
    rest: Vec<u8>,
    /// Damages the byte at this place.
    damage: Option<usize>,
}

fn pipes() -> (Pipe, Pipe) {
    let ((a, b), (c, d)) = (channel(), channel());
    let pipe = |from, to| Pipe { from, to, rest: Vec::new(), damage: None };
    (pipe(b, c), pipe(d, a))
}

impl Read for Pipe {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        if self.rest.is_empty() {
            // Damage can make one side wait for bytes that never come.
            let limit = std::time::Duration::from_secs(1);
            self.rest = self.from.recv_timeout(limit).unwrap_or_default();
            if let Some(at) = self.damage {
                match self.rest.get_mut(at) {
                    Some(byte) => {
                        *byte ^= 1;
                        self.damage = None;
                    }
                    None => self.damage = Some(at - self.rest.len()),
                }
            }
        }
        let count = into.len().min(self.rest.len());
        into[..count].copy_from_slice(&self.rest[..count]);
        self.rest.drain(..count);
        Ok(count)
    }
}

impl Write for Pipe {
    fn write(&mut self, from: &[u8]) -> std::io::Result<usize> {
        self.to.send(from.to_vec()).map_err(|_| std::io::ErrorKind::BrokenPipe)?;
        Ok(from.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Stream for Pipe {
    type Problem = std::io::Error;

    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        Read::read(self, into)
    }

    fn write(&mut self, from: &[u8]) -> std::io::Result<()> {
        self.write_all(from)
    }
}

/// Answers one request with a lot of bytes.
fn serve(mut pipe: Pipe, certificate: &'static [u8], says_goodbye: bool, old: bool) {
    let version = if old { &rustls::version::TLS12 } else { &rustls::version::TLS13 };
    let config = ServerConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
        .with_protocol_versions(&[version])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.into()], PrivatePkcs8KeyDer::from(KEY).into())
        .unwrap();
    let mut tls = ServerConnection::new(Arc::new(config)).unwrap();
    let mut stream = rustls::Stream::new(&mut tls, &mut pipe);
    let mut request = vec![0; 40_000];
    if stream.read_exact(&mut request).is_err() {
        return;
    }
    assert!(request.iter().all(|&b| b == 7));
    stream.write_all(&answer()).unwrap();
    if says_goodbye {
        tls.send_close_notify();
        while tls.wants_write() {
            tls.write_tls(&mut pipe).unwrap();
        }
    }
}

fn answer() -> Vec<u8> {
    (0..300_000u32).map(|n| ((n * 31) >> 3) as u8).collect()
}

type Failure = Problem<std::io::Error>;

fn talk(
    certificate: &'static [u8],
    extra: &[Vec<u8>],
    damage: Option<usize>,
    (says_goodbye, old): (bool, bool),
) -> Result<Vec<u8>, Failure> {
    let (mut ours, theirs) = pipes();
    ours.damage = damage;
    std::thread::spawn(move || serve(theirs, certificate, says_goodbye, old));
    let mut secure = Secure::connect(ours, "luxe.test", NOW, extra)?;
    Stream::write(&mut secure, &[7; 40_000])?;
    let mut all = Vec::new();
    let mut part = vec![0; 5000];
    loop {
        match Stream::read(&mut secure, &mut part)? {
            0 => return Ok(all),
            count => all.extend_from_slice(&part[..count]),
        }
    }
}

#[test]
fn everything_arrives() {
    for old in [false, true] {
        let all = talk(GOOD, &[AUTHORITY.into()], None, (true, old)).unwrap();
        assert!(all == answer(), "TLS 1.2: {old}");
    }
}

#[test]
fn wrong_servers_are_refused() {
    let trusted = [AUTHORITY.to_vec()];
    let problem =
        |certificate, trusted: &[Vec<u8>]| match talk(certificate, trusted, None, (true, false)) {
            Err(Problem::Certificate(problem)) => problem,
            other => panic!("{:?}", other.map(|all| all.len())),
        };
    assert_eq!(problem(GOOD, &[]), CertificateError::UnknownIssuer);
    let expired = problem(EXPIRED, &trusted);
    assert!(matches!(expired, CertificateError::ExpiredContext { .. }), "{expired:?}");
    let other = problem(OTHER, &trusted);
    assert!(matches!(other, CertificateError::NotValidForNameContext { .. }), "{other:?}");
}

#[test]
fn a_sudden_end_is_noticed() {
    let result = talk(GOOD, &[AUTHORITY.into()], None, (false, false));
    assert!(matches!(result, Err(Problem::CutOff)));
}

/// A single wrong bit must lead to an error, or change nothing. The version in front
/// of every record, for example, has no meaning any more, so nobody checks it.
#[test]
fn damage_is_noticed() {
    let mut harmless = 0;
    for at in (0..1200).step_by(7).chain([1500, 50_000, 250_000]) {
        if let Ok(all) = talk(GOOD, &[AUTHORITY.into()], Some(at), (true, false)) {
            assert!(all == answer(), "byte {at}");
            harmless += 1;
        }
    }
    assert!(harmless < 10, "{harmless} places");
}
