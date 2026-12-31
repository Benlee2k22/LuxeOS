//! What a person can choose about the network, as a small text file.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use luxe_network_protocol::{Address, MOST_SERVERS, Shown, parse_address};

/// Where the settings are.
pub const PATH: &str = "/settings/network.txt";

/// An address that somebody chose, instead of one from the router.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manual {
    pub address: Address,
    pub prefix: u8,
    pub router: Option<Address>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// `None` asks the router.
    pub manual: Option<Manual>,
    /// Empty asks the router.
    pub servers: Vec<Address>,
    /// Asks a time server on the internet.
    pub sets_clock: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { manual: None, servers: Vec::new(), sets_clock: true }
    }
}

/// Reads an address with its prefix, such as `192.168.1.5/24`.
pub fn parse_network(text: &str) -> Option<(Address, u8)> {
    let (address, prefix) = text.split_once('/').unwrap_or((text, "24"));
    let address = parse_address(address.trim())?;
    let prefix = prefix.trim().parse().ok().filter(|prefix| (1..=30).contains(prefix))?;
    // Neither everybody nor nobody, and not this computer itself.
    let is_usable = (1..224).contains(&address[0]) && address[0] != 127;
    is_usable.then_some((address, prefix))
}

/// Reads up to three addresses with spaces or commas between them.
pub fn parse_servers(text: &str) -> Option<Vec<Address>> {
    let parts = text.split([' ', ',']).filter(|part| !part.is_empty());
    let servers = parts.map(parse_address).collect::<Option<Vec<_>>>()?;
    (servers.len() <= MOST_SERVERS).then_some(servers)
}

impl Settings {
    /// Whatever is missing or damaged keeps its default.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        let mut router = None;
        for line in text.lines() {
            let Some((key, value)) = line.split_once(':') else { continue };
            let value = value.trim();
            match key.trim() {
                "address" => {
                    settings.manual = parse_network(value).map(|(address, prefix)| Manual {
                        address,
                        prefix,
                        router: None,
                    });
                }
                "router" => router = parse_address(value),
                "name servers" => settings.servers = parse_servers(value).unwrap_or_default(),
                "clock from the internet" => settings.sets_clock = value != "no",
                _ => {}
            }
        }
        if let Some(manual) = &mut settings.manual {
            manual.router = router;
        }
        settings
    }

    pub fn write(&self) -> String {
        let automatic = || String::from("automatic");
        let address = self
            .manual
            .as_ref()
            .map_or_else(automatic, |m| format!("{}/{}", Shown(m.address), m.prefix));
        let router = self.manual.as_ref().and_then(|manual| manual.router);
        let router = router.map_or_else(automatic, |router| format!("{}", Shown(router)));
        let servers = match self.servers.as_slice() {
            [] => automatic(),
            servers => servers.iter().map(|s| format!("{} ", Shown(*s))).collect(),
        };
        format!(
            "address: {address}\nrouter: {router}\nname servers: {}\nclock from the internet: {}\n",
            servers.trim(),
            if self.sets_clock { "yes" } else { "no" }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_the_way_to_the_disk() {
        let manual =
            Manual { address: [192, 168, 1, 5], prefix: 16, router: Some([192, 168, 1, 1]) };
        for settings in [
            Settings::default(),
            Settings {
                manual: Some(manual),
                servers: vec![[1, 1, 1, 1], [9, 9, 9, 9]],
                sets_clock: false,
            },
        ] {
            assert_eq!(Settings::parse(&settings.write()), settings);
        }
        assert_eq!(
            Settings::parse("address: nonsense\nrouter: 1.2\n\0\nname servers: x"),
            Settings::default()
        );
    }

    #[test]
    fn unusable_addresses_are_refused() {
        assert_eq!(parse_network("10.0.0.5"), Some(([10, 0, 0, 5], 24)));
        for text in
            ["0.0.0.0/8", "127.0.0.1/8", "224.0.0.1/24", "10.0.0.1/33", "10.0.0.1/0", "10/8"]
        {
            assert_eq!(parse_network(text), None, "{text}");
        }
        assert_eq!(parse_servers("1.1.1.1, 8.8.8.8"), Some(vec![[1, 1, 1, 1], [8, 8, 8, 8]]));
        assert_eq!(parse_servers("1.1.1.1 2.2.2.2 3.3.3.3 4.4.4.4"), None);
    }
}
