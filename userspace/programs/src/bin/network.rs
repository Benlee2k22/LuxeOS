//! Shows the connection to the network.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use luxe_programs::{size, table};
use luxe_sdk::fail;
use luxe_web::{Shown, Watcher};

luxe_sdk::program!(main);

fn main() {
    let status = Watcher::open().and_then(|watcher| watcher.first());
    let Ok(status) = status else {
        fail!("There is no network card that Luxe OS knows, or its program is just starting")
    };
    let shown = |address| Shown(address).to_string();
    let connection = match (status.has_cable, status.address) {
        (false, _) => "No cable",
        (true, None) => "Waiting for an address",
        (true, Some(_)) => "Connected",
    };
    let address = status.address.map_or("None".into(), |(address, prefix)| {
        let from = if status.is_automatic { "from the router" } else { "from the settings" };
        format!("{}/{prefix}, {from}", Shown(address))
    });
    let servers: Vec<String> = status.servers.iter().copied().map(shown).collect();
    let card: Vec<String> = status.card.iter().map(|byte| format!("{byte:02x}")).collect();
    let clock = if status.is_clock_set { "Set over the internet" } else { "From the mainboard" };
    let lines = [
        ("Connection", connection.into()),
        ("Address", address),
        ("Router", status.router.map_or("None".into(), shown)),
        ("Name servers", if servers.is_empty() { "None".into() } else { servers.join(", ") }),
        ("Card", card.join(":")),
        ("Received", size(status.received)),
        ("Sent", size(status.sent)),
        ("Clock", clock.into()),
    ];
    let lines: Vec<String> =
        lines.iter().map(|(a, b): &(&str, String)| format!("{a}\t{b}")).collect();
    table(&lines.join("\n"));
}
