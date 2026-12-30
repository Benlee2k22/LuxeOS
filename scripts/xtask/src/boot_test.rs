//! Boots Luxe OS in QEMU without a window and checks what really happened.

use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use crate::qemu::{self, Machine};
use crate::qmp::Qmp;
use crate::sparse::SparseDisk;
use crate::{Result, build_image, contents, image, output};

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

/// The kernel writes this when start-up is over.
const READY: &str = "waiting for events";

/// Receives the control connection and the path of the serial log.
type Actions = fn(&mut Qmp, &Path) -> Result<()>;

fn no_actions(_: &mut Qmp, _: &Path) -> Result<()> {
    Ok(())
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
        // Little memory, one processor, and an old chipset with a SATA
        // controller, like VirtualBox.
        (
            "boot-small",
            Machine {
                memory_mb: 128,
                cpus: 1,
                size: (1024, 768),
                disk: "ide-hd",
                chipset: "pc",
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
        // High-resolution screen, drawn at double size, and a SATA disk.
        ("boot-hidpi", Machine { size: (2880, 1800), disk: "ide-hd", ..Default::default() }),
    ];
    for (name, machine) in &machines {
        let report = boot(name, machine, &disk, READY, no_actions)?;
        check_boot(machine, &report).map_err(|e| format!("{name}: {e}\n\n{}", report.log))?;
        println!("passed: {name}");
        for line in report.log.lines().filter(|line| line.contains("timing:")) {
            println!("        {}", line.trim_start_matches("[info] "));
        }
    }

    check_input()?;
    check_persistence()?;

    // Each kind of fatal error must end in a report with the right reason.
    for (feature, reason) in [
        ("panic-test", "requested by the panic-test feature"),
        ("fault-test", "page fault reading from address 0x10: nothing is there"),
        ("overflow-test", "the kernel stack is full"),
    ] {
        let disk = build_image(&[feature])?;
        let machine = Machine::default();
        let report = boot(feature, &machine, &disk, "PANIC REPORT COMPLETE", no_actions)?;
        check_idle(&report)?;
        if !report.log.contains(&format!("reason: {reason}")) {
            return Err(format!("{feature}: '{reason}' is missing\n\n{}", report.log).into());
        }
        println!("passed: {feature}");
    }

    // A damaged kernel must give a clear message, not a crash.
    let damaged = output()?.join("damaged-kernel.img");
    let contents = image::Contents { kernel: b"not a kernel".into(), ..contents()? };
    image::save(&image::create(&contents)?, &damaged)?;
    boot(
        "damaged-kernel",
        &Machine::default(),
        &damaged,
        "The kernel file is damaged",
        no_actions,
    )?;
    println!("passed: damaged-kernel");
    println!("Screenshots and logs are in {}", output()?.display());
    Ok(())
}

fn check_boot(machine: &Machine, report: &Report) -> Result<()> {
    let expect = |text: &str| {
        if report.log.contains(text) { Ok(()) } else { Err(format!("'{text}' is missing")) }
    };
    expect("BOOT COMPLETE: 15 of 15 steps passed")?;
    expect(&format!("Cores: {0} of {0} running", machine.cpus))?;
    let (width, height) = machine.size;
    expect(&format!("display: {width} × {height}"))?;

    // Without interrupts the drivers still work, only slowly.
    if report.log.contains("disk: 0 interrupts") {
        return Err("the disk sends no interrupts".into());
    }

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

/// Types a line on the virtual keyboard. `|` stands for Enter.
fn type_text(qmp: &mut Qmp, text: &str) -> Result<()> {
    for c in text.chars() {
        let keys = match c {
            ' ' => "spc".into(),
            '|' => "ret".into(),
            '/' => "slash".into(),
            '.' => "dot".into(),
            '£' => "shift-3".into(),
            '<' => "backspace".into(),
            c if c.is_ascii_uppercase() => format!("shift-{}", c.to_ascii_lowercase()),
            c => c.to_string(),
        };
        qmp.console(&format!("sendkey {keys} 20"))?;
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn wait_for_text(log: &Path, text: &str) -> Result<()> {
    let started = Instant::now();
    while !String::from_utf8_lossy(&std::fs::read(log)?).contains(text) {
        if started.elapsed() > TIMEOUT {
            return Err(format!("'{text}' did not appear in the log").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Types commands and checks that programs run, crash alone and can be stopped.
/// Then leaves the machine alone and checks that it really sleeps.
fn check_input() -> Result<()> {
    let disk = build_image(&["input-test"])?;
    let actions: Actions = |qmp, log| {
        type_text(qmp, "Luxe £23<|")?;
        wait_for_text(log, "input: Luxe £2\r\n")?;
        // The primes below one billion, counted on all processors, while other
        // programs crash.
        type_text(qmp, "primes|")?;
        for rule in [0, 2, 5, 8] {
            type_text(qmp, &format!("crash {rule}|"))?;
        }
        wait_for_text(log, "output of primes: 50,847,534 primes in")?;
        type_text(qmp, "stop clock|")?;
        wait_for_text(log, "(clock): Some(Stopped)")?;
        type_text(qmp, "clock|check 7|")?;
        wait_for_text(log, "output of check: All checks passed\r\n[info]")?;
        std::thread::sleep(Duration::from_secs(4));
        Ok(())
    };
    let report = boot("input", &Machine::default(), &disk, READY, actions)?;
    for text in [
        "page fault writing to address 0x8: nothing is there",
        "page fault writing to address 0xffff800000100000: not allowed",
        "general protection fault",
        "page fault writing to address 0x7ffff",
    ] {
        // The start-up checks cause each of these as well.
        if report.log.matches(text).count() < 2 {
            return Err(format!("input: '{text}' is missing\n\n{}", report.log).into());
        }
    }

    // The last lines cover seconds in which nothing happened.
    let quiet: Vec<_> = report.log.lines().filter(|line| line.contains("idle: ")).collect();
    let [.., line] = quiet[..] else { return Err("input: no idle times in the log".into()) };
    let numbers: Vec<u64> =
        line.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let [passed, asleep, wake_ups] = numbers[..] else { return Err("bad idle line".into()) };
    if asleep * 100 < passed * 99 || wake_ups > 10 {
        return Err(format!("input: the kernel does not sleep properly: {line}").into());
    }
    println!("passed: input");
    for line in report.log.lines().filter(|line| line.contains("primes in")).chain([line]) {
        println!("        {}", line.trim_start_matches("[info] "));
    }
    Ok(())
}

/// Saves files, turns the machine off without warning, starts it again from the
/// same disk and looks for them. Also inspects the disk from the outside.
fn check_persistence() -> Result<()> {
    let image = output()?.join("persistence.img");
    std::fs::copy(build_image(&["input-test"])?, &image)?;
    let machine = Machine { keep_changes: true, ..Default::default() };

    let actions: Actions = |qmp, log| {
        for (command, answer) in [
            ("folder Notes|", "output of folder: Created Notes"),
            ("write Notes/First.txt Hello World|", "output of write: Saved Notes/First.txt, 11"),
            ("write second.txt short lived|", "output of write: Saved second.txt"),
            ("rename second.txt Notes/moved.txt|", "output of rename: Now called Notes/moved.txt"),
            ("write third.txt gone|", "output of write: Saved third.txt"),
            ("delete third.txt|", "output of delete: Deleted third.txt"),
            ("write /system/kernel.elf x|", "Cannot write /system/kernel.elf: it cannot be"),
        ] {
            type_text(qmp, command)?;
            wait_for_text(log, answer)?;
        }
        Ok(())
    };
    let first = boot("persistence-1", &machine, &image, READY, actions)?;
    let actions: Actions = |qmp, log| {
        type_text(qmp, "show notes/first.txt|")?;
        wait_for_text(log, "output of show: Hello World")?;
        type_text(qmp, "list notes|")?;
        wait_for_text(log, "output of list: 2: First.txt, moved.txt")?;
        type_text(qmp, "list|")?;
        wait_for_text(log, "output of list: 4: ")
    };
    let second = boot("persistence-2", &machine, &image, READY, actions)?;
    for (report, starts) in [(&first, 1), (&second, 2)] {
        if !report.log.contains(&format!("detail: Starts: {starts} from this disk")) {
            return Err(format!("persistence: start {starts} was not counted").into());
        }
    }

    let mut disk = SparseDisk::read_raw(&image)?;
    if image::read_file(&mut disk, "Notes/First.txt")? != b"Hello World" {
        return Err("persistence: the file has other contents outside of Luxe OS".into());
    }
    check_filesystems(&image)?;
    println!("passed: persistence");
    Ok(())
}

/// Lets an independent program look for mistakes, where it is installed.
fn check_filesystems(image: &Path) -> Result<()> {
    for entry in image::partitions(&mut SparseDisk::read_raw(image)?)? {
        let part = image.with_extension("part");
        let mut disk = SparseDisk::read_raw(image)?;
        std::fs::write(&part, image::partition_contents(&mut disk, &entry)?)?;
        let output = std::process::Command::new("fsck.fat").arg("-n").arg(&part).output();
        let _ = std::fs::remove_file(&part);
        match output {
            Ok(output) => {
                let text = String::from_utf8_lossy(&output.stdout).into_owned();
                if !output.status.success() || text.lines().count() != 2 {
                    return Err(format!("{}: {text}", entry.name).into());
                }
            }
            Err(_) => println!("        fsck.fat is not installed, so one check is left out"),
        }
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

fn boot(
    name: &str,
    machine: &Machine,
    image: &Path,
    until: &str,
    actions: Actions,
) -> Result<Report> {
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
    loop {
        let log = std::fs::read(&log_path).unwrap_or_default();
        let log = String::from_utf8_lossy(&log).into_owned();
        if log.contains(until) {
            break;
        }
        if let Some(status) = running.0.try_wait()? {
            return Err(format!("{name}: QEMU stopped early ({status})\n\n{log}").into());
        }
        if started.elapsed() > TIMEOUT {
            let _ = qmp.screenshot(&folder.join(format!("{name}-timeout.png")), "png");
            return Err(format!("{name}: no result after {TIMEOUT:?}\n\n{log}").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    actions(&mut qmp, &log_path)?;
    // Let the last instructions run, so the processor reaches its halt state.
    std::thread::sleep(Duration::from_millis(500));

    let registers = qmp.console("info registers")?;
    let log = String::from_utf8_lossy(&std::fs::read(&log_path)?).into_owned();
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
