use alloc::string::String;
use alloc::vec::Vec;

use crate::{Problem, Stream};

/// Longest first part of an answer, before the contents.
const LONGEST_HEAD: usize = 64 * 1024;
const LONGEST_LINE: usize = 8 * 1024;
const PIECE: usize = 16 * 1024;

/// What a server says before the contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// 200 is good, 404 means that there is no such page.
    pub code: u16,
    /// Where the page has moved to.
    pub location: Option<String>,
    /// Bytes of the contents, if the server knows.
    pub length: Option<u64>,
    /// Where the contents start, if they are only a part of the file.
    pub start: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// This many bytes are still to come.
    Length(u64),
    /// Pieces with their own lengths. This many bytes of one are to come.
    Pieces(u64),
    /// Until the server closes the connection.
    UntilEnd,
    Over,
}

/// The contents of an answer.
pub struct Body<'a, S> {
    stream: &'a mut S,
    /// Bytes that have come but were not used yet.
    buffer: Vec<u8>,
    used: usize,
    shape: Shape,
}

impl<S: Stream> Body<'_, S> {
    /// Gets more bytes from the connection. Returns whether there were any.
    fn fill(&mut self) -> Result<bool, Problem<S::Problem>> {
        self.buffer.drain(..self.used);
        self.used = 0;
        let start = self.buffer.len();
        self.buffer.resize(start + PIECE, 0);
        let result = self.stream.read(&mut self.buffer[start..]);
        self.buffer.truncate(start + result.as_ref().map_or(0, |count| *count));
        Ok(result.map_err(Problem::Connection)? > 0)
    }

    /// Returns a line without its end.
    fn line(&mut self) -> Result<String, Problem<S::Problem>> {
        let mut looked = 0;
        loop {
            let waiting = &self.buffer[self.used..];
            if let Some(end) = waiting[looked..].iter().position(|&b| b == b'\n') {
                let line = &waiting[..looked + end];
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                let text = String::from_utf8_lossy(line).into_owned();
                self.used += looked + end + 1;
                return Ok(text);
            }
            looked = waiting.len();
            if looked > LONGEST_LINE {
                return Err(Problem::BadAnswer("a line that is too long"));
            }
            if !self.fill()? {
                return Err(Problem::Incomplete);
            }
        }
    }

    /// Returns the next part of the contents. Nothing means that this was all.
    pub fn next_part(&mut self) -> Result<Vec<u8>, Problem<S::Problem>> {
        if self.shape == Shape::Pieces(0) {
            self.next_piece()?;
        }
        let limit = match self.shape {
            Shape::Over | Shape::Length(0) => return Ok(Vec::new()),
            Shape::Length(rest) | Shape::Pieces(rest) => rest,
            Shape::UntilEnd => u64::MAX,
        };
        if self.used == self.buffer.len() && !self.fill()? {
            if self.shape == Shape::UntilEnd {
                self.shape = Shape::Over;
                return Ok(Vec::new());
            }
            return Err(Problem::Incomplete);
        }
        let waiting = &self.buffer[self.used..];
        let count = waiting.len().min(usize::try_from(limit).unwrap_or(usize::MAX));
        let part = waiting[..count].to_vec();
        self.used += count;
        let rest = limit - count as u64;
        match &mut self.shape {
            Shape::Length(left) => *left = rest,
            Shape::Pieces(left) => {
                *left = rest;
                if rest == 0 && !self.line()?.is_empty() {
                    return Err(Problem::BadAnswer("a piece with a wrong length"));
                }
            }
            _ => {}
        }
        Ok(part)
    }

    /// Reads the length of the next piece.
    fn next_piece(&mut self) -> Result<(), Problem<S::Problem>> {
        let line = self.line()?;
        // Nobody uses what can follow the length.
        let length = line.split(';').next().unwrap_or("").trim();
        let is_number = !length.is_empty() && length.bytes().all(|b| b.is_ascii_hexdigit());
        let length = u64::from_str_radix(length, 16).ok().filter(|_| is_number);
        let length = length.ok_or(Problem::BadAnswer("a piece without a length"))?;
        self.shape = Shape::Pieces(length);
        if length == 0 {
            // More lines may follow, up to an empty one.
            let mut lines = 0;
            while !self.line()?.is_empty() {
                lines += 1;
                if lines > 100 {
                    return Err(Problem::BadAnswer("too many lines"));
                }
            }
            self.shape = Shape::Over;
        }
        Ok(())
    }
}

impl Answer {
    /// Reads the start of an answer. The contents come from the result.
    pub fn read<S: Stream>(stream: &mut S) -> Result<(Self, Body<'_, S>), Problem<S::Problem>> {
        let mut body = Body { stream, buffer: Vec::new(), used: 0, shape: Shape::UntilEnd };
        loop {
            let answer = Self::read_one(&mut body)?;
            // Codes from 100 on only announce the real answer.
            if answer.code >= 200 {
                return Ok((answer, body));
            }
        }
    }

    fn read_one<S: Stream>(body: &mut Body<'_, S>) -> Result<Self, Problem<S::Problem>> {
        let first = body.line()?;
        let mut words = first.split(' ');
        let is_http = words.next().is_some_and(|word| word.starts_with("HTTP/1."));
        let code = words.next().and_then(|code| code.parse().ok()).filter(|_| is_http);
        let code = code.filter(|code| (100..600).contains(code));
        let code = code.ok_or(Problem::BadAnswer("something that is not a web page"))?;
        let mut answer = Self { code, location: None, length: None, start: None };
        let mut has_pieces = false;
        let mut total = first.len();
        loop {
            let line = body.line()?;
            if line.is_empty() {
                break;
            }
            total += line.len();
            if total > LONGEST_HEAD {
                return Err(Problem::BadAnswer("too many lines"));
            }
            let Some((name, value)) = line.split_once(':') else { continue };
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "location" => answer.location = Some(value.into()),
                "content-length" => {
                    let is_number = value.bytes().all(|b| b.is_ascii_digit());
                    let length = value.parse().ok().filter(|_| is_number);
                    if length.is_none() || answer.length.is_some_and(|old| Some(old) != length) {
                        return Err(Problem::BadAnswer("an unclear length"));
                    }
                    answer.length = length;
                }
                "content-range" => {
                    // For example `bytes 100-199/5000`.
                    let start = value.strip_prefix("bytes ").and_then(|v| v.split('-').next());
                    answer.start = start.and_then(|start| start.parse().ok());
                }
                "transfer-encoding" => match value.to_ascii_lowercase().as_str() {
                    "chunked" => has_pieces = true,
                    "identity" => {}
                    _ => return Err(Problem::BadAnswer("an unknown kind of contents")),
                },
                "content-encoding" if !value.eq_ignore_ascii_case("identity") => {
                    return Err(Problem::BadAnswer("compressed contents that nobody asked for"));
                }
                _ => {}
            }
        }
        if has_pieces {
            // Pieces count more than a length, as the standard says.
            answer.length = None;
        }
        body.shape = match answer.length {
            _ if matches!(code, 100..200 | 204 | 304) => Shape::Over,
            _ if has_pieces => Shape::Pieces(0),
            Some(length) => Shape::Length(length),
            None => Shape::UntilEnd,
        };
        Ok(answer)
    }

    /// Whether the page is somewhere else.
    pub fn is_moved(&self) -> bool {
        matches!(self.code, 301 | 302 | 303 | 307 | 308) && self.location.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out bytes in portions of a fixed size.
    struct Script<'a>(&'a [u8], usize);

    impl Stream for Script<'_> {
        type Problem = &'static str;

        fn read(&mut self, into: &mut [u8]) -> Result<usize, &'static str> {
            let count = self.0.len().min(self.1).min(into.len());
            into[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }

        fn write(&mut self, _: &[u8]) -> Result<(), &'static str> {
            Ok(())
        }
    }

    fn get(text: &[u8], portion: usize) -> Result<(Answer, Vec<u8>), Problem<&'static str>> {
        let mut script = Script(text, portion);
        let (answer, mut body) = Answer::read(&mut script)?;
        let mut all = Vec::new();
        loop {
            let part = body.next_part()?;
            if part.is_empty() {
                return Ok((answer, all));
            }
            all.extend(part);
        }
    }

    #[test]
    fn contents_come_in_three_shapes() {
        for portion in [1, 7, 10_000] {
            for text in [
                "HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nhello world and more",
                "HTTP/1.1 200 OK\r\ntransfer-encoding: Chunked\r\n\r\n6;a=b\r\nhello \r\n5\r\nworld\r\n0\r\nX: y\r\n\r\nmore",
                "HTTP/1.0 200\nServer: old\n\nhello world",
                "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\n\r\nhello world",
            ] {
                let (answer, body) = get(text.as_bytes(), portion).unwrap();
                assert_eq!((answer.code, body.as_slice()), (200, &b"hello world"[..]), "{text}");
            }
        }
    }

    #[test]
    fn moved_and_empty_pages() {
        let (answer, body) =
            get(b"HTTP/1.1 301 Moved\r\nLocation: /new\r\nContent-Length: 0\r\n\r\n", 5).unwrap();
        assert!(answer.is_moved() && body.is_empty() && answer.location.as_deref() == Some("/new"));
        assert!(get(b"HTTP/1.1 204 Nothing\r\n\r\n", 5).unwrap().1.is_empty());
    }

    #[test]
    fn damaged_answers_are_errors() {
        for text in [
            "",
            "SSH-2.0-OpenSSH\r\n\r\n",
            "HTTP/1.1 999 X\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nabc",
            "HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\nabc",
            "HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nabc",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabcd\r\n0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n+3\r\nabc\r\n0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nfffffffffffffffff\r\nabc",
            "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n\r\nabc",
            "HTTP/1.1 200 OK\r\nX: y",
        ] {
            assert!(get(text.as_bytes(), 9).is_err(), "{text}");
        }
        let long = format!("HTTP/1.1 200 OK\r\nX: {}\r\n\r\n", "y".repeat(LONGEST_LINE * 4));
        assert!(get(long.as_bytes(), 100).is_err());
        let endless = format!("HTTP/1.1 200 OK\r\n{}\r\n", "X: y\r\n".repeat(LONGEST_HEAD));
        assert!(get(endless.as_bytes(), 1000).is_err());
    }
}
