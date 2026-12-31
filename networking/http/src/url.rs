use alloc::format;
use alloc::string::{String, ToString};

/// A web address in pieces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub is_secure: bool,
    /// In lower case.
    pub host: String,
    pub port: u16,
    /// With the question at its end, and always with a `/` at its start.
    pub path: String,
}

const LONGEST: usize = 2000;

impl Url {
    /// Reads an address as people type it. Without `http://`, it is a secure one.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.len() > LONGEST {
            return None;
        }
        let (scheme, rest) = text.split_once("://").unwrap_or(("https", text));
        let is_secure = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        // What follows `#` is only for the one who asks.
        let rest = rest.split('#').next().unwrap_or("");
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, path) = rest.split_at(end);
        // Names with a password in front mislead more often than they help.
        if authority.contains('@') {
            return None;
        }
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, port.parse().ok().filter(|port| *port > 0)?),
            None => (authority, if is_secure { 443 } else { 80 }),
        };
        let is_good = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
        if host.is_empty() || host.len() > 253 || !host.bytes().all(is_good) {
            return None;
        }
        Some(Self { is_secure, host: host.to_ascii_lowercase(), port, path: escape(path) })
    }

    /// Follows a link on this page.
    pub fn join(&self, link: &str) -> Option<Self> {
        let link = link.trim();
        if link.contains("://") {
            return Self::parse(link);
        }
        if let Some(rest) = link.strip_prefix("//") {
            return Self::parse(&format!("{}{rest}", self.scheme()));
        }
        let path = self.path.split('?').next().unwrap_or("/");
        let path = match link {
            link if link.starts_with('/') => link.to_string(),
            link if link.starts_with('?') => format!("{path}{link}"),
            link => {
                let folder = path.rfind('/').map_or("/", |end| &path[..=end]);
                format!("{folder}{link}")
            }
        };
        let path = path.split('#').next().unwrap_or("/");
        (path.len() <= LONGEST).then(|| Self { path: escape(path), ..self.clone() })
    }

    fn scheme(&self) -> &'static str {
        if self.is_secure { "https://" } else { "http://" }
    }

    /// Host and port, as the request names them.
    pub fn authority(&self) -> String {
        match (self.is_secure, self.port) {
            (true, 443) | (false, 80) => self.host.clone(),
            _ => format!("{}:{}", self.host, self.port),
        }
    }

    /// A name for the file, from the end of the path.
    pub fn file_name(&self) -> String {
        let path = self.path.split('?').next().unwrap_or("");
        let name = path.rsplit('/').next().unwrap_or("");
        let name: String = decode(name)
            .chars()
            .map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c })
            .take(100)
            .collect();
        let name = name.trim_matches([' ', '.']);
        if name.is_empty() { "index.html".into() } else { name.into() }
    }
}

impl core::fmt::Display for Url {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{}{}{}", self.scheme(), self.authority(), self.path)
    }
}

/// Makes a path safe for a request: no spaces, no line ends, only ASCII.
fn escape(path: &str) -> String {
    let mut result = String::new();
    if !path.starts_with('/') {
        result.push('/');
    }
    for byte in path.bytes() {
        if byte.is_ascii_graphic()
            && !matches!(byte, b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}')
        {
            result.push(byte.into());
        } else {
            result += &format!("%{byte:02X}");
        }
    }
    result
}

fn decode(text: &str) -> String {
    let mut bytes = alloc::vec::Vec::new();
    let mut rest = text.as_bytes();
    while let [first, others @ ..] = rest {
        let digit = |index: usize| (*others.get(index)? as char).to_digit(16);
        match (first, digit(0), digit(1)) {
            (b'%', Some(high), Some(low)) => {
                bytes.push((high * 16 + low) as u8);
                rest = &others[2..];
            }
            _ => {
                bytes.push(*first);
                rest = others;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_taken_apart() {
        let show = |text: &str| Url::parse(text).map(|url| url.to_string());
        for (text, result) in [
            ("example.com", "https://example.com/"),
            ("HTTP://Example.com:8080/a b?c#d", "http://example.com:8080/a%20b?c"),
            ("https://example.com:443?x=1", "https://example.com/?x=1"),
            ("10.0.2.2:81/ü", "https://10.0.2.2:81/%C3%BC"),
        ] {
            assert_eq!(show(text).as_deref(), Some(result), "{text}");
        }
        for text in [
            "",
            "https://",
            "ftp://a.b",
            "http://a.b:0",
            "http://a.b:99999",
            "http://a@b.c",
            "http://a b/",
            "http://a.b\r\nX: y/",
            "http://[::1]/",
        ] {
            assert_eq!(show(text), None, "{text}");
        }
        // A path cannot add lines to the request.
        let url = Url::parse("http://a.b/x\r\nHost: evil").unwrap();
        assert_eq!(url.path, "/x%0D%0AHost:%20evil");
    }

    #[test]
    fn links_are_followed() {
        let url = Url::parse("https://a.b/c/d?e=/f").unwrap();
        for (link, result) in [
            ("/x", "https://a.b/x"),
            ("x?y#z", "https://a.b/c/x?y"),
            ("?q", "https://a.b/c/d?q"),
            ("//c.d/e", "https://c.d/e"),
            ("http://c.d", "http://c.d/"),
        ] {
            assert_eq!(url.join(link).unwrap().to_string(), result, "{link}");
        }
        assert_eq!(url.join("ftp://c.d"), None);
    }

    #[test]
    fn files_get_harmless_names() {
        let name = |text: &str| Url::parse(text).unwrap().file_name();
        assert_eq!(name("a.b/c/Some%20Photo.png?x=/y"), "Some Photo.png");
        assert_eq!(name("a.b"), "index.html");
        assert_eq!(name("a.b/.."), "index.html");
        assert_eq!(name("a.b/..%2F..%2Fsystem"), "_.._system");
        assert_eq!(name("a.b/%"), "%");
    }
}
