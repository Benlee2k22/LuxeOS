//! Where packages come from: a folder or the web.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use luxe_programs::packages::Repository;
use luxe_sdk::files::File;
use luxe_web::{Failure, Url, get, get_part};

pub enum Source {
    Folder(String),
    Web(String),
}

fn explain(failure: Failure) -> String {
    failure.to_string()
}

impl Source {
    pub fn new(place: &str) -> Self {
        if Repository::is_online(place) {
            Self::Web(place.into())
        } else {
            Self::Folder(place.into())
        }
    }

    fn url(place: &str, name: &str) -> Result<Url, String> {
        let address = format!("{place}/{name}");
        Url::parse(&address).ok_or_else(|| format!("{address} is not a web address"))
    }

    /// Reads some bytes of a file, piece by piece.
    pub fn read_part(
        &self,
        name: &str,
        (from, to): (u64, u64),
        receive: &mut dyn FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        match self {
            Self::Web(place) => {
                let url = Self::url(place, name)?;
                let receive = |bytes: &[u8]| receive(bytes).map_err(Failure::Problem);
                get_part(&url, (from, to), receive).map_err(explain)
            }
            Self::Folder(folder) => {
                let problem = |e| format!("{folder}/{name}: {e}");
                let file = File::open(&format!("{folder}/{name}")).map_err(problem)?;
                let mut buffer = vec![0; 128 * 1024];
                let mut at = from;
                while at < to {
                    let size = (to - at).min(buffer.len() as u64) as usize;
                    let read = file.read(at, &mut buffer[..size]).map_err(problem)?;
                    if read == 0 {
                        return Err(format!("{name} is shorter than it should be"));
                    }
                    receive(&buffer[..read])?;
                    at += read as u64;
                }
                Ok(())
            }
        }
    }

    /// The same for something that fits into memory.
    pub fn read(&self, name: &str, part: (u64, u64)) -> Result<Vec<u8>, String> {
        let mut data = Vec::new();
        self.read_part(name, part, &mut |bytes| {
            data.extend_from_slice(bytes);
            Ok(())
        })?;
        Ok(data)
    }

    /// Reads a whole file that has at most `limit` bytes.
    pub fn read_all(&self, name: &str, limit: usize) -> Result<Vec<u8>, String> {
        let Self::Web(place) = self else {
            let Self::Folder(folder) = self else { return Err(String::new()) };
            return luxe_sdk::files::read(&format!("{folder}/{name}"))
                .map_err(|e| format!("{folder}/{name}: {e}"));
        };
        let mut data = Vec::new();
        let too_large = || Failure::Problem(format!("{name} is too large"));
        let receive = |bytes: &[u8]| {
            data.extend_from_slice(bytes);
            if data.len() > limit { Err(too_large()) } else { Ok(()) }
        };
        match get(&Self::url(place, name)?, |_| Ok(()), receive) {
            Ok(()) => Ok(data),
            Err(Failure::Code(404)) => Err("there are no packages at this address yet".into()),
            Err(failure) => Err(explain(failure)),
        }
    }
}
