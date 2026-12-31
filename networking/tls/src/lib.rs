//! Encrypted connections (TLS 1.2 and 1.3) over any stream.
//!
//! All of the cryptography comes from established libraries: `rustls` for the
//! protocol, the RustCrypto project for the calculations and Mozilla's list for
//! the authorities that are trusted. This crate only moves bytes between them.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;

use luxe_http::Stream;
use rustls::client::UnbufferedClientConnection;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::time_provider::TimeProvider;
use rustls::unbuffered::{ConnectionState, EncodeError, EncryptError};
use rustls::{CertificateError, ClientConfig, RootCertStore};

/// Most bytes in one encrypted record, and what comes around them.
const LARGEST_RECORD: usize = 16 * 1024;
const EXTRA: usize = 1024;

#[derive(Debug, PartialEq)]
pub enum Problem<P> {
    Connection(P),
    /// The server could not prove who it is.
    Certificate(CertificateError),
    /// Anything else that went wrong with the encryption.
    Protocol(String),
    /// The other side stopped without saying goodbye. Something may be missing.
    CutOff,
}

impl<P: fmt::Display> fmt::Display for Problem<P> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        use CertificateError as C;
        match self {
            Self::Connection(problem) => problem.fmt(f),
            Self::Certificate(problem) => f.write_str(match problem {
                C::Expired | C::ExpiredContext { .. } => {
                    "the certificate of the server has expired, or the clock is wrong"
                }
                C::NotValidYet | C::NotValidYetContext { .. } => {
                    "the certificate of the server is not valid yet, or the clock is wrong"
                }
                C::NotValidForName | C::NotValidForNameContext { .. } => {
                    "the certificate belongs to another server"
                }
                C::UnknownIssuer => "nobody trustworthy vouches for this server",
                C::Revoked => "the certificate of the server was withdrawn",
                _ => "the certificate of the server is not in order",
            }),
            Self::Protocol(what) => write!(f, "the encryption failed: {what}"),
            Self::CutOff => f.write_str("the server ended the encrypted connection too early"),
        }
    }
}

impl<P> From<rustls::Error> for Problem<P> {
    fn from(error: rustls::Error) -> Self {
        match error {
            rustls::Error::InvalidCertificate(problem) => Self::Certificate(problem),
            other => Self::Protocol(other.to_string()),
        }
    }
}

/// Finds the certificates in a file, whether it is text (PEM) or not (DER).
pub fn certificates(file: &[u8]) -> Vec<Vec<u8>> {
    let from_text: Vec<_> = CertificateDer::pem_slice_iter(file)
        .filter_map(|certificate| certificate.ok().map(|c| c.as_ref().to_vec()))
        .collect();
    // Every certificate is a sequence with a long length.
    let is_binary = from_text.is_empty() && file.starts_with(&[0x30, 0x82]);
    if is_binary { Vec::from([file.to_vec()]) } else { from_text }
}

/// The time when the connection starts, in seconds since 1970, universal time.
#[derive(Debug)]
struct Now(u64);

impl TimeProvider for Now {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(core::time::Duration::from_secs(self.0)))
    }
}

/// An encrypted connection to a server that has proven its name.
pub struct Secure<S> {
    stream: S,
    tls: UnbufferedClientConnection,
    /// Encrypted bytes that have come but were not used yet.
    incoming: Vec<u8>,
    /// Encrypted bytes for the other side.
    outgoing: Vec<u8>,
    /// Readable bytes that the program has not taken yet.
    readable: Vec<u8>,
    taken: usize,
    is_over: bool,
}

/// What `advance` stopped at.
#[derive(PartialEq, Eq)]
enum Next {
    /// It needs more from the other side.
    Read,
    /// The program may send something.
    Ready,
}

impl<S: Stream> Secure<S> {
    /// Checks the certificate of the server and agrees on keys. `extra` holds more
    /// certificates to trust, besides those of the well-known authorities.
    pub fn connect(
        stream: S,
        host: &str,
        now: u64,
        extra: &[Vec<u8>],
    ) -> Result<Self, Problem<S::Problem>> {
        let mut roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        for certificate in extra {
            roots.add(CertificateDer::from(certificate.as_slice()))?;
        }
        let provider = Arc::new(rustls_rustcrypto::provider());
        let config = ClientConfig::builder_with_details(provider, Arc::new(Now(now)))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = ServerName::try_from(host.to_string())
            .map_err(|_| Problem::Certificate(CertificateError::NotValidForName))?;
        let mut secure = Self {
            stream,
            tls: UnbufferedClientConnection::new(Arc::new(config), name)?,
            incoming: Vec::new(),
            outgoing: Vec::new(),
            readable: Vec::new(),
            taken: 0,
            is_over: false,
        };
        while secure.advance(None)? == Next::Read {
            secure.fill()?;
        }
        Ok(secure)
    }

    /// Gets more encrypted bytes.
    fn fill(&mut self) -> Result<(), Problem<S::Problem>> {
        let start = self.incoming.len();
        self.incoming.resize(start + LARGEST_RECORD, 0);
        let result = self.stream.read(&mut self.incoming[start..]);
        self.incoming.truncate(start + result.as_ref().map_or(0, |count| *count));
        match result.map_err(Problem::Connection)? {
            0 => Err(Problem::CutOff),
            _ => Ok(()),
        }
    }

    fn flush(&mut self) -> Result<(), Problem<S::Problem>> {
        if !self.outgoing.is_empty() {
            self.stream.write(&self.outgoing).map_err(Problem::Connection)?;
            self.outgoing.clear();
        }
        Ok(())
    }

    /// Works through what has come, until something is missing. Encrypts `message`
    /// as soon as that is possible.
    fn advance(&mut self, message: Option<&[u8]>) -> Result<Next, Problem<S::Problem>> {
        loop {
            let status = self.tls.process_tls_records(&mut self.incoming);
            let mut discard = status.discard;
            let mut next = None;
            let mut must_send = false;
            match status.state {
                // The alert that explains the problem is still in the library.
                Err(error) => {
                    self.incoming.drain(..discard);
                    self.say_why();
                    return Err(error.into());
                }
                Ok(ConnectionState::ReadTraffic(mut traffic)) => {
                    while let Some(record) = traffic.next_record() {
                        let record = record?;
                        discard += record.discard;
                        self.readable.extend_from_slice(record.payload);
                    }
                }
                Ok(ConnectionState::EncodeTlsData(mut data)) => {
                    let outgoing = &mut self.outgoing;
                    encode(outgoing, |room| match data.encode(room) {
                        Ok(count) => Ok(count),
                        Err(EncodeError::InsufficientSize(need)) => Err(Some(need.required_size)),
                        Err(EncodeError::AlreadyEncoded) => Err(None),
                    });
                }
                Ok(ConnectionState::TransmitTlsData(data)) => {
                    data.done();
                    must_send = true;
                }
                Ok(ConnectionState::BlockedHandshake) => next = Some(Next::Read),
                Ok(ConnectionState::WriteTraffic(mut traffic)) => {
                    if let Some(message) = message {
                        let outgoing = &mut self.outgoing;
                        encode(outgoing, |room| match traffic.encrypt(message, room) {
                            Ok(count) => Ok(count),
                            Err(EncryptError::InsufficientSize(need)) => {
                                Err(Some(need.required_size))
                            }
                            Err(EncryptError::EncryptExhausted) => Err(None),
                        });
                        must_send = true;
                    }
                    next = Some(Next::Ready);
                }
                Ok(ConnectionState::PeerClosed) => self.is_over = true,
                Ok(ConnectionState::Closed) => {
                    self.is_over = true;
                    next = Some(Next::Ready);
                }
                Ok(_) => return Err(Problem::Protocol("an unexpected state".into())),
            }
            self.incoming.drain(..discard);
            if must_send || next.is_some() {
                self.flush()?;
            }
            if let Some(next) = next {
                return Ok(next);
            }
        }
    }

    /// Tells the other side why we give up. If that fails, it hardly matters.
    fn say_why(&mut self) {
        // Only as long as something is there to send. Otherwise the library would
        // go on with what is damaged.
        while self.tls.wants_write() {
            let status = self.tls.process_tls_records(&mut self.incoming);
            let Ok(ConnectionState::EncodeTlsData(mut data)) = status.state else { break };
            encode(&mut self.outgoing, |room| data.encode(room).map_err(|_| None));
        }
        let _ = self.flush();
    }
}

/// Appends to a list what `write` puts into free room. It returns how much that
/// was, or how much room it needs.
fn encode(into: &mut Vec<u8>, mut write: impl FnMut(&mut [u8]) -> Result<usize, Option<usize>>) {
    let start = into.len();
    let mut room = EXTRA;
    loop {
        into.resize(start + room, 0);
        match write(&mut into[start..]) {
            Ok(count) => return into.truncate(start + count),
            Err(Some(need)) if need > room => room = need,
            Err(_) => return into.truncate(start),
        }
    }
}

impl<S: Stream> Stream for Secure<S> {
    type Problem = Problem<S::Problem>;

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Self::Problem> {
        while self.taken == self.readable.len() {
            self.readable.clear();
            self.taken = 0;
            if self.is_over {
                return Ok(0);
            }
            self.advance(None)?;
            if self.readable.is_empty() && !self.is_over {
                self.fill()?;
            }
        }
        let count = into.len().min(self.readable.len() - self.taken);
        into[..count].copy_from_slice(&self.readable[self.taken..self.taken + count]);
        self.taken += count;
        Ok(count)
    }

    fn write(&mut self, from: &[u8]) -> Result<(), Self::Problem> {
        for piece in from.chunks(LARGEST_RECORD) {
            // Only during a change of keys it can want something first.
            while self.advance(Some(piece))? == Next::Read {
                self.fill()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
