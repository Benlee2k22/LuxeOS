//! Texts about the system that programs can ask for. One fact per line, with a
//! tab between the name and the value.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use luxe_abi::{Date, Error};
use luxe_pci::Device;

use crate::console::MemoryAtStart;
use crate::sync::SpinLock;
use crate::{
    Size, VERSION, drivers, files, firmware, line, log, memory, network, percpu, process, sched,
    timer,
};

/// What the start-up found out.
pub struct Computer {
    /// Names and values.
    pub details: Vec<(&'static str, String)>,
    pub devices: Vec<Device>,
    pub memory: MemoryAtStart,
    /// Checks that passed and that were made, and how long all of it took.
    pub checks: (usize, usize),
    pub ready: u64,
}

static COMPUTER: SpinLock<Option<Computer>> = SpinLock::new(None);

pub fn init(computer: Computer) {
    *COMPUTER.lock() = Some(computer);
}

pub fn get(number: u64) -> Result<String, Error> {
    match number {
        luxe_abi::REPORT_SYSTEM => Ok(system()),
        luxe_abi::REPORT_DEVICES => Ok(devices()),
        luxe_abi::REPORT_PROGRAMS => Ok(programs()),
        luxe_abi::REPORT_LOG => Ok(log::recent()),
        luxe_abi::REPORT_USAGE => Ok(usage()),
        luxe_abi::REPORT_POWER => Ok(firmware::power()),
        _ => Err(Error::BadValue),
    }
}

fn system() -> String {
    let space = files::space();
    let threads = sched::usage().threads;
    let programs = process::all().len();
    let now = timer::now();
    let mut lines: Vec<(&str, String)> = alloc::vec![("System", format!("Luxe OS {VERSION}"))];
    let guard = COMPUTER.lock();
    let Some(computer) = guard.as_ref() else { return String::new() };
    lines.extend(computer.details.iter().map(|(name, value)| (*name, value.clone())));
    if let Some(space) = space {
        lines.push(("Files", format!("{} of {} free", Size(space.free), Size(space.total))));
    }
    lines.push(("Memory use", Size::exact(computer.memory.in_use()).to_string()));
    lines.push(("Programs", format!("{programs}, with {threads} threads")));
    let (passed, all) = computer.checks;
    let ready = computer.ready / 100;
    let time = line!("{}.{} ms", ready / 10, ready % 10);
    lines.push(("Start-up", format!("{passed} of {all} checks passed in {}", &*time)));
    let seconds = now / 1_000_000;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    lines.push(("Running for", format!("{hours}:{minutes:02}:{:02}", seconds % 60)));
    lines.push(("Date", Date::from_seconds(files::seconds_now()).to_string()));
    lines.iter().map(|(name, value)| format!("{name}\t{value}\n")).collect()
}

fn usage() -> String {
    let space = files::space();
    let idle = sched::usage().idle;
    let (read, written) = drivers::transferred();
    let (received, sent) = network::transferred();
    let guard = COMPUTER.lock();
    let Some(computer) = guard.as_ref() else { return String::new() };
    let used = computer.memory.in_use();
    let lines = [
        ("processors", percpu::all().count() as u64),
        ("time", timer::now()),
        ("idle", idle),
        ("memory used", used),
        ("memory total", used + memory::usage().free),
        ("disk read", read),
        ("disk written", written),
        ("network received", received),
        ("network sent", sent),
        ("files free", space.as_ref().map_or(0, |space| space.free)),
        ("files total", space.as_ref().map_or(0, |space| space.total)),
    ];
    lines.iter().map(|(name, value)| format!("{name}\t{value}\n")).collect()
}

fn devices() -> String {
    let guard = COMPUTER.lock();
    let Some(computer) = guard.as_ref() else { return String::new() };
    let line = |d: &Device| {
        let maker = d.maker().unwrap_or("Unknown maker");
        format!("{}\t{}, {maker} ({:04x}:{:04x})\n", d.address, d.kind(), d.vendor, d.id)
    };
    computer.devices.iter().map(line).collect()
}

/// Number, threads, bytes of memory, microseconds of processor time, whether it
/// runs in the background, name and arguments.
fn programs() -> String {
    let line = |p: alloc::sync::Arc<process::Process>| {
        let place = if p.foreground { "front" } else { "back" };
        let (threads, memory, time) = (p.threads(), p.memory(), p.time());
        // Control characters would break the format.
        let arguments: String =
            p.arguments.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        format!("{}\t{threads}\t{memory}\t{time}\t{place}\t{}\t{arguments}\n", p.id, p.name)
    };
    process::all().into_iter().map(line).collect()
}
