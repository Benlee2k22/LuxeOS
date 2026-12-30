//! Boots Luxe OS in QEMU without a window and checks what really happened.

use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use crate::qemu::{self, Machine};
use crate::qmp::Qmp;
use crate::{Result, bootloader_path, build_image, image, output};

const TIMEOUT: Duration = Duration::from_secs(120);
const KERNEL_START: u64 = 0xffff_ffff_8000_0000;
const MIDNIGHT_BLACK: [u8; 3] = [0x09, 0x09, 0x0b];
const ELECTRIC_PURPLE: [u8; 3] = [0x8b, 0x5c, 0xf6];

/// Stops QEMU even when a check fails.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Report {
    log: String,
    registers: String,
    picture: Picture,
}

pub fn run() -> Result<()> {
    let disk = build_image(&[])?;
    let machines = [
        ("boot", Machine::default()),
        // Little memory, one processor, SATA disk.
        (
            "boot-small",
            Machine {
                memory_mb: 128,
                cpus: 1,
                size: (1024, 768),
                disk: "ide-hd",
                ..Default::default()
            },
        ),
        // Memory above 4 GiB, more processors, large screen, NVMe disk.
        (
            "boot-large",
            Machine {
                memory_mb: 6144,
                cpus: 4,
                size: (1920, 1080),
                disk: "nvme,serial=luxe",
                ..Default::default()
            },
        ),
        // High-resolution screen, drawn at double size.
        ("boot-hidpi", Machine { size: (2880, 1800), ..Default::default() }),
    ];
    for (name, machine) in &machines {
        let report = boot(name, machine, &disk, "idle, processor halted")?;
        check_boot(machine, &report).map_err(|e| format!("{name}: {e}\n\n{}", report.log))?;
        println!("passed: {name}");
        for line in report.log.lines().filter(|line| line.contains("timing:")) {
            println!("        {}", line.trim_start_matches("[info] "));
        }
    }

    let disk = build_image(&["panic-test"])?;
    let report = boot("panic", &Machine::default(), &disk, "PANIC REPORT COMPLETE")?;
    check_idle(&report)?;
    for text in ["requested by the panic-test feature", "location: kernel"] {
        if !report.log.contains(text) {
            return Err(format!("panic: '{text}' is missing\n\n{}", report.log).into());
        }
    }
    println!("passed: panic");

    // A damaged kernel must give a clear message, not a crash.
    let damaged = output()?.join("damaged-kernel.img");
    let bootloader = std::fs::read(bootloader_path())?;
    image::create(&damaged, &bootloader, b"not a kernel")?;
    boot("damaged-kernel", &Machine::default(), &damaged, "The kernel file is damaged")?;
    println!("passed: damaged-kernel");
    println!("Screenshots and logs are in {}", output()?.display());
    Ok(())
}

fn check_boot(machine: &Machine, report: &Report) -> Result<()> {
    let expect = |text: &str| {
        if report.log.contains(text) { Ok(()) } else { Err(format!("'{text}' is missing")) }
    };
    expect("BOOT COMPLETE: 7 of 7 steps passed")?;
    expect(&format!("acpi: {} logical processors", machine.cpus))?;
    let (width, height) = machine.size;
    expect(&format!("Display: {width} × {height}"))?;

    // The firmware keeps a little memory to itself and does not report it.
    let total: u64 = report
        .log
        .split_once("memory: total ")
        .and_then(|(_, rest)| rest.split_once(' '))
        .ok_or("no memory total")?
        .0
        .parse()?;
    let given = u64::from(machine.memory_mb) * 1024;
    if total > given || total < given - 8 * 1024 {
        return Err(format!("{total} KiB found, but the machine has {given} KiB").into());
    }

    check_idle(report)?;
    let picture = &report.picture;
    if (picture.width, picture.height) != (width as usize, height as usize) {
        return Err(format!("the screen is {} by {}", picture.width, picture.height).into());
    }
    if picture.pixels.get(..3) != Some(&MIDNIGHT_BLACK[..]) {
        return Err("the background is not midnight black".into());
    }
    if !picture.pixels.as_chunks::<3>().0.contains(&ELECTRIC_PURPLE) {
        return Err("there is no electric purple on the screen".into());
    }
    Ok(())
}

/// The first processor must be halted inside our kernel, not in the firmware.
fn check_idle(report: &Report) -> Result<()> {
    let value = |name: &str| -> Result<&str> {
        let (_, rest) = report.registers.split_once(name).ok_or("incomplete register dump")?;
        Ok(rest.split(|c: char| !c.is_ascii_hexdigit()).next().unwrap_or(""))
    };
    let rip = u64::from_str_radix(value("RIP=")?, 16)?;
    if rip < KERNEL_START {
        return Err(format!("the processor is at {rip:#x}, outside the kernel").into());
    }
    if value("HLT=")? != "1" {
        return Err("the processor is not halted".into());
    }
    Ok(())
}

fn boot(name: &str, machine: &Machine, image: &Path, until: &str) -> Result<Report> {
    let folder = output()?;
    let log_path = folder.join(format!("{name}.log"));
    let _ = std::fs::remove_file(&log_path);
    let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();

    let mut command = qemu::command(machine, image)?;
    command
        .args(["-display", "none", "-serial"])
        .arg(format!("file:{}", log_path.display()))
        .args(["-qmp", &format!("tcp:127.0.0.1:{port},server=on,wait=off")])
        .stdin(Stdio::null());
    let mut running = Running(command.spawn().map_err(|e| format!("cannot start QEMU: {e}"))?);
    let mut qmp = Qmp::connect(port)?;

    let started = Instant::now();
    let log = loop {
        let log = std::fs::read(&log_path).unwrap_or_default();
        let log = String::from_utf8_lossy(&log).into_owned();
        if log.contains(until) {
            break log;
        }
        if let Some(status) = running.0.try_wait()? {
            return Err(format!("{name}: QEMU stopped early ({status})\n\n{log}").into());
        }
        if started.elapsed() > TIMEOUT {
            let _ = qmp.screenshot(&folder.join(format!("{name}-timeout.png")), "png");
            return Err(format!("{name}: no result after {TIMEOUT:?}\n\n{log}").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    // Let the last instructions run, so the processor reaches its halt state.
    std::thread::sleep(Duration::from_millis(500));

    let registers = qmp.console("info registers")?;
    qmp.screenshot(&folder.join(format!("{name}.png")), "png")?;
    let raw = folder.join(format!("{name}.ppm"));
    qmp.screenshot(&raw, "ppm")?;
    let picture = Picture::read(&std::fs::read(&raw)?)?;
    std::fs::remove_file(&raw)?;
    let _ = qmp.quit();
    Ok(Report { log, registers, picture })
}

struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Picture {
    /// Reads the binary PPM files that QEMU writes.
    fn read(bytes: &[u8]) -> Result<Self> {
        let mut parts = bytes.splitn(4, |b| b.is_ascii_whitespace());
        let mut next = || parts.next().ok_or("incomplete screenshot");
        if next()? != b"P6" {
            return Err("unexpected screenshot format".into());
        }
        let width = std::str::from_utf8(next()?)?.parse()?;
        let height = std::str::from_utf8(next()?)?.parse()?;
        let pixels = next()?.strip_prefix(b"255\n").ok_or("unexpected colour depth")?.to_vec();
        if pixels.len() != width * height * 3 {
            return Err("incomplete screenshot".into());
        }
        Ok(Self { width, height, pixels })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_screenshots() {
        let picture = Picture::read(b"P6\n2 1\n255\n\n\x01\x02\x03\x04\x05").unwrap();
        assert_eq!((picture.width, picture.height), (2, 1));
        assert_eq!(picture.pixels, b"\n\x01\x02\x03\x04\x05");
        assert!(Picture::read(b"P6\n2 2\n255\n\0").is_err());
    }
}
