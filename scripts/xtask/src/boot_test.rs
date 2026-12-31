//! Boots Luxe OS in QEMU without a window and checks what really happened.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use crate::qemu::{self, Machine};
use crate::qmp::Qmp;
use crate::sparse::SparseDisk;
use crate::{
    First, Result, build_image, contents, image, network_test, output, package_test, sound_test,
    usb_test,
};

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
pub const READY: &str = "waiting for events";

/// Receives the control connection and the path of the serial log.
pub type Actions<'a> = &'a dyn Fn(&mut Qmp, &Path) -> Result<()>;

fn no_actions(_: &mut Qmp, _: &Path) -> Result<()> {
    Ok(())
}

pub struct Report {
    pub log: String,
    registers: String,
    picture: Picture,
}

pub fn run() -> Result<()> {
    let disk = build_image(&[], First::Terminal)?;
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
                network: Some("e1000"),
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
                network: Some("e1000e"),
                ..Default::default()
            },
        ),
        // High-resolution screen, drawn at double size, and a SATA disk.
        (
            "boot-hidpi",
            Machine { size: (2880, 1800), disk: "ide-hd", network: None, ..Default::default() },
        ),
    ];
    for (name, machine) in &machines {
        let report = boot(name, machine, &disk, READY, &no_actions)?;
        check_boot(machine, &report).map_err(|e| format!("{name}: {e}\n\n{}", report.log))?;
        println!("passed: {name}");
        for line in report.log.lines().filter(|line| line.contains("timing:")) {
            println!("        {}", line.trim_start_matches("[info] "));
        }
    }

    check_lines()?;
    check_input()?;
    check_persistence()?;
    check_power()?;
    check_clock()?;
    check_desktop()?;
    check_sizes()?;
    check_battery_and_sleep()?;
    check_apps()?;
    check_desktop_at_start()?;
    network_test::run()?;
    package_test::run()?;
    usb_test::run()?;
    sound_test::run()?;

    // Each kind of fatal error must end in a report with the right reason.
    for (feature, reason) in [
        ("panic-test", "requested by the panic-test feature"),
        ("fault-test", "page fault reading from address 0x10: nothing is there"),
        ("overflow-test", "the kernel stack is full"),
    ] {
        let disk = build_image(&[feature], First::Terminal)?;
        let machine = Machine::default();
        let report = boot(feature, &machine, &disk, "PANIC REPORT COMPLETE", &no_actions)?;
        check_idle(&report)?;
        if !report.log.contains(&format!("reason: {reason}")) {
            return Err(format!("{feature}: '{reason}' is missing\n\n{}", report.log).into());
        }
        println!("passed: {feature}");
    }

    // A damaged kernel must give a clear message, not a crash.
    let damaged = output()?.join("damaged-kernel.img");
    let mut contents = contents(First::Terminal)?;
    contents.replace("kernel.elf", b"not a kernel".into());
    image::save(&image::create(&contents)?, &damaged)?;
    boot(
        "damaged-kernel",
        &Machine::default(),
        &damaged,
        "The kernel file is damaged",
        &no_actions,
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

/// Types on the virtual keyboard, which has the United Kingdom layout.
pub fn type_text(qmp: &mut Qmp, text: &str) -> Result<()> {
    for c in text.chars() {
        let keys = match c {
            ' ' => "spc".into(),
            ';' => "semicolon".into(),
            ':' => "shift-semicolon".into(),
            '\n' => "ret".into(),
            '\t' => "tab".into(),
            '|' => "shift-less".into(),
            '>' => "shift-dot".into(),
            '*' => "shift-8".into(),
            '&' => "shift-7".into(),
            '"' => "shift-2".into(),
            '-' => "minus".into(),
            '^' => "ctrl-c".into(),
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

/// Waits for a text in the log, behind the first `start` bytes.
pub fn wait_for_text_after(log: &Path, start: usize, text: &str) -> Result<()> {
    let started = Instant::now();
    let is_there = || {
        let log = std::fs::read(log)?;
        Ok::<_, std::io::Error>(
            String::from_utf8_lossy(&log[start.min(log.len())..]).contains(text),
        )
    };
    while !is_there()? {
        if started.elapsed() > TIMEOUT {
            return Err(format!("'{text}' did not appear in the log").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

pub fn wait_for_text(log: &Path, text: &str) -> Result<()> {
    wait_for_text_after(log, 0, text)
}

/// Uses devices that share the old interrupt lines.
fn check_lines() -> Result<()> {
    let disk = build_image(&["lines-test"], First::Terminal)?;
    for (name, chipset, cpus) in [("lines-old", "pc", 1), ("lines-new", "q35", 2)] {
        let extra = "-device nec-usb-xhci,id=usb -device usb-tablet,bus=usb.0";
        let machine = Machine {
            chipset,
            cpus,
            disk: "ide-hd",
            network: Some("e1000"),
            extra: extra.split(' ').map(str::to_owned).collect(),
            ..Default::default()
        };
        let actions: Actions = &|qmp, log| {
            // The address comes a moment after the start.
            std::thread::sleep(Duration::from_secs(3));
            type_text(qmp, "ping 10.0.2.2\n")?;
            wait_for_text(log, "screen: 10.0.2.2 answered after")?;
            std::thread::sleep(Duration::from_secs(8));
            Ok(())
        };
        let report = boot(name, &machine, &disk, READY, actions)?;
        let log = &report.log;
        let count = log.lines().find_map(|line| {
            line.split_once("disk: ")?.1.strip_suffix(" interrupts so far")?.parse::<u32>().ok()
        });
        // Many more than there are commands mean that nobody calms a device in time.
        if !count.is_some_and(|count| (1..500).contains(&count))
            || log.contains("nobody could calm")
            || !log.contains("15 of 15 steps")
        {
            return Err(format!("{name}: the shared lines do not work\n\n{log}").into());
        }
        // An answer that nobody notices waits until the next look, a second later.
        let times: Vec<f64> = log
            .lines()
            .filter_map(|line| line.split_once("answered after ")?.1.strip_suffix(" ms"))
            .filter_map(|time| time.trim().parse().ok())
            .collect();
        if times.len() < 4 || times.iter().any(|&time| time > 100.0) {
            return Err(format!("{name}: interrupts got lost, answers took {times:?} ms").into());
        }
        check_quiet(&report)?;
        println!("passed: {name}");
    }
    Ok(())
}

/// The last lines of the log cover seconds in which nothing happened. Returns the
/// last one.
fn check_quiet(report: &Report) -> Result<&str> {
    let quiet: Vec<_> = report.log.lines().filter(|line| line.contains("idle: ")).collect();
    let [.., line] = quiet[..] else { return Err("no idle times in the log".into()) };
    let numbers: Vec<u64> =
        line.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let [passed, asleep, wake_ups] = numbers[..] else { return Err("bad idle line".into()) };
    if asleep * 100 < passed * 99 || wake_ups > 10 {
        return Err(format!("the kernel does not sleep properly: {line}").into());
    }
    Ok(line)
}

/// Types commands and checks that programs run, crash alone and can be stopped.
/// Then leaves the machine alone and checks that it really sleeps.
fn check_input() -> Result<()> {
    let disk = build_image(&["input-test"], First::Terminal)?;
    let actions: Actions = &|qmp, log| {
        for (keys, answer) in [
            ("echo Luxe £23<\n", "screen: Luxe £2\r\n"),
            // The primes below one billion, counted on all processors, while
            // other programs crash.
            ("primes &\n", "screen: primes runs in the background"),
            ("crash 0\n", "screen: crash crashed: wrote to 0x8"),
            ("crash 2\n", "screen: crash crashed: wrote to 0xffff800000100000"),
            ("crash 5\n", "screen: crash crashed: forbidden instruction"),
            ("crash 8\n", "screen: crash crashed: wrote to 0x7ffff"),
            ("\n", "screen: 50,847,534 primes in"),
            ("check 7\n", "screen: All checks passed"),
            // Tab completes the command. Then Ctrl+C.
            ("prim\t\n", "% with"),
            ("^", "(primes): Some(Stopped)"),
            ("nonsense\n", "screen: There is no command called nonsense."),
            ("echo a\"\n", "screen: A quotation mark is missing at the end."),
        ] {
            type_text(qmp, keys)?;
            if answer != "% with" {
                wait_for_text(log, answer)?;
            } else {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        std::thread::sleep(Duration::from_secs(4));
        Ok(())
    };
    let report = boot("input", &Machine::default(), &disk, READY, actions)?;
    let line = check_quiet(&report)?;
    println!("passed: input");
    for line in report.log.lines().filter(|line| line.contains("screen: 50,847,534")).chain([line])
    {
        println!("        {}", line.trim_start_matches("[info] "));
    }
    Ok(())
}

/// Saves files, turns the machine off without warning, starts it again from the
/// same disk and looks for them. Also inspects the disk from the outside.
fn check_persistence() -> Result<()> {
    let image = output()?.join("persistence.img");
    std::fs::copy(build_image(&["input-test"], First::Terminal)?, &image)?;
    let machine = Machine { keep_changes: true, ..Default::default() };

    let actions: Actions = &|qmp, log| {
        for (command, answer) in [
            ("folder Notes", "screen: Created Notes"),
            ("write Notes/First.txt Hello World", "screen: Saved Notes/First.txt, 12 bytes"),
            ("write second.txt short lived", "screen: Saved second.txt"),
            ("move second.txt Notes", "screen: second.txt is now Notes/second.txt"),
            ("copy Notes \"Notes 2\"", "screen: Copied Notes to Notes 2, 2 files"),
            ("delete Notes", "screen: Notes is not empty."),
            ("delete Notes\t2/*.txt", "screen: Deleted Notes 2/second.txt"),
            ("write /system/kernel.elf x", "screen: Cannot write /system/kernel.elf: it cannot be"),
            ("list /system/programs | search sh > found.txt", ""),
            ("echo more >> found.txt", ""),
            ("count found.txt", "screen: 5 lines"),
            ("go Notes", ""),
            ("find first", "screen: First.txt"),
            ("show ../notes/first.txt", "screen: Hello World"),
        ] {
            type_text(qmp, &command.replace("Notes\t2", "\"Notes 2\""))?;
            type_text(qmp, "\n")?;
            if !answer.is_empty() {
                wait_for_text(log, answer)?;
            }
        }
        Ok(())
    };
    let first = boot("persistence-1", &machine, &image, READY, actions)?;
    let actions: Actions = &|qmp, log| {
        type_text(qmp, "show notes/first.txt\n")?;
        wait_for_text(log, "screen: Hello World")?;
        type_text(qmp, "list notes\n")?;
        wait_for_text(log, "screen: second.txt")?;
        type_text(qmp, "history\n")?;
        wait_for_text(log, "screen: count found.txt")
    };
    let second = boot("persistence-2", &machine, &image, READY, actions)?;
    for (report, starts) in [(&first, 1), (&second, 2)] {
        if !report.log.contains(&format!("detail: Starts: {starts} from this disk")) {
            return Err(format!("persistence: start {starts} was not counted").into());
        }
    }

    let mut disk = SparseDisk::read_raw(&image)?;
    if image::read_file(&mut disk, "Notes/First.txt")? != b"Hello World\n" {
        return Err("persistence: the file has other contents outside of Luxe OS".into());
    }
    check_filesystems(&image)?;
    println!("passed: persistence");
    Ok(())
}

/// Lets an independent program look for mistakes, where it is installed.
pub fn check_filesystems(image: &Path) -> Result<()> {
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

fn start(name: &str, machine: &Machine, image: &Path) -> Result<(Running, Qmp, PathBuf)> {
    let log_path = output()?.join(format!("{name}.log"));
    let _ = std::fs::remove_file(&log_path);
    let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();

    let mut command = qemu::command(machine, image)?;
    command
        .args(["-display", "none", "-serial"])
        .arg(format!("file:{}", log_path.display()))
        .args(["-qmp", &format!("tcp:127.0.0.1:{port},server=on,wait=off")])
        .stdin(Stdio::null());
    let running = Running(command.spawn().map_err(|e| format!("cannot start QEMU: {e}"))?);
    Ok((running, Qmp::connect(port)?, log_path))
}

fn wait_for_start(
    name: &str,
    running: &mut Running,
    qmp: &mut Qmp,
    log_path: &Path,
    until: &str,
) -> Result<()> {
    let started = Instant::now();
    loop {
        let log = std::fs::read(log_path).unwrap_or_default();
        let log = String::from_utf8_lossy(&log).into_owned();
        if log.contains(until) {
            return Ok(());
        }
        if let Some(status) = running.0.try_wait()? {
            return Err(format!("{name}: QEMU stopped early ({status})\n\n{log}").into());
        }
        if started.elapsed() > TIMEOUT {
            let _ = qmp.screenshot(&output()?.join(format!("{name}-timeout.png")), "png");
            return Err(format!("{name}: no result after {TIMEOUT:?}\n\n{log}").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Turns machines off and restarts them from the inside. QEMU says which of the
/// two happened.
fn check_power() -> Result<()> {
    let image = output()?.join("persistence.img");
    for (chipset, disk) in [("q35", "virtio-blk-pci"), ("pc", "ide-hd")] {
        for (command, reason) in [("shutdown", "guest-shutdown"), ("restart", "guest-reset")] {
            let machine = Machine { keep_changes: true, chipset, disk, ..Default::default() };
            let (mut running, mut qmp, log) = start(command, &machine, &image)?;
            wait_for_start(command, &mut running, &mut qmp, &log, READY)?;
            // A file that is written right before must be complete.
            type_text(&mut qmp, &format!("echo {chipset} {command} > last.txt ; {command}\n"))?;
            let event = qmp.wait_for_stop()?;
            if !event.contains(reason) {
                return Err(format!("{command}: {event}").into());
            }
            running.0.wait()?;
            let last = image::read_file(&mut SparseDisk::read_raw(&image)?, "last.txt")?;
            if last != format!("{chipset} {command}\n").as_bytes() {
                return Err(format!("{command}: the last file is not complete").into());
            }
        }
    }
    check_filesystems(&image)?;
    println!("passed: shutdown and restart");
    Ok(())
}

/// Sets the clock, restarts and looks whether the mainboard has kept it.
fn check_clock() -> Result<()> {
    let image = output()?.join("persistence.img");
    let machine = Machine { keep_changes: true, restarts: true, ..Default::default() };
    let actions: Actions = &|qmp, log| {
        type_text(qmp, "date 2031-02-29 07:08\n")?;
        wait_for_text(log, "screen: Write it like this")?;
        type_text(qmp, "date 2031-05-06 07:08\n")?;
        wait_for_text(log, "screen: 6 May 2031 07:08")?;
        let start = std::fs::read(log)?.len();
        type_text(qmp, "restart\n")?;
        wait_for_text_after(log, start, READY)?;
        std::thread::sleep(Duration::from_secs(1));
        type_text(qmp, "date\n")?;
        wait_for_text_after(log, start, "screen: 6 May 2031 07:0")
    };
    boot("clock", &machine, &image, READY, actions)?;
    println!("passed: clock");
    Ok(())
}

/// Gives the machine a battery that only a program of the firmware can read, and lets
/// it sleep while other programs work.
pub fn check_battery_and_sleep() -> Result<()> {
    let image = build_image(&["input-test"], First::Terminal)?;
    let table = crate::root().join("architecture/firmware/tests/machine.aml");
    let extra = vec!["-acpitable".into(), format!("file={}", table.display())];
    for cpus in [1, 4] {
        let machine = Machine { cpus, extra: extra.clone(), ..Default::default() };
        let actions: Actions = &|qmp, log| {
            // The answer needs a moment.
            std::thread::sleep(Duration::from_secs(1));
            type_text(qmp, "battery\n")?;
            wait_for_text(log, "screen: Battery 25%, in use, empty in 1:00 h")?;
            wait_for_text(log, "screen: CPUZ: 47.0")?;
            type_text(qmp, "primes &\n")?;
            for _ in 0..4 {
                let start = std::fs::read(log)?.len();
                type_text(qmp, "sleep\n")?;
                wait_for_text_after(log, start, "sleep: starts")?;
                std::thread::sleep(Duration::from_secs(1));
                see(qmp, "the sleeping computer", |pixel| {
                    (0..80).all(|x| (0..50).all(|y| pixel(x * 16, y * 16) == [0; 3]))
                })?;
                press(qmp, &["spc"])?;
                wait_for_text_after(log, start, "sleep: over")?;
                // The key that woke it is not typed.
                type_text(qmp, "echo awake\n")?;
                wait_for_text_after(log, start, "screen: awake")?;
            }
            Ok(())
        };
        boot("sleep", &machine, &image, READY, actions)?;
    }
    println!("passed: battery and sleep");
    Ok(())
}

/// Moves the virtual mouse and knows where the pointer is.
pub struct Hand {
    pub x: i32,
    pub y: i32,
}

impl Hand {
    fn go(&mut self, qmp: &mut Qmp, x: i32, y: i32) -> Result<()> {
        while (self.x, self.y) != (x, y) {
            let step = |from: i32, to: i32| (to - from).clamp(-60, 60);
            let (dx, dy) = (step(self.x, x), step(self.y, y));
            qmp.console(&format!("mouse_move {dx} {dy}"))?;
            (self.x, self.y) = (self.x + dx, self.y + dy);
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    }

    fn drag(&mut self, qmp: &mut Qmp, from: (i32, i32), to: (i32, i32)) -> Result<()> {
        self.go(qmp, from.0, from.1)?;
        qmp.console("mouse_button 1")?;
        std::thread::sleep(Duration::from_millis(60));
        self.go(qmp, to.0, to.1)?;
        qmp.console("mouse_button 0")?;
        std::thread::sleep(Duration::from_millis(60));
        Ok(())
    }

    fn click(&mut self, qmp: &mut Qmp, x: i32, y: i32) -> Result<()> {
        self.drag(qmp, (x, y), (x, y))
    }
}

/// Waits until the picture is right. `check` gets a function that returns the
/// red, green and blue parts of a pixel.
pub fn see(
    qmp: &mut Qmp,
    what: &str,
    check: impl Fn(&dyn Fn(usize, usize) -> [u8; 3]) -> bool,
) -> Result<()> {
    let path = output()?.join("desktop.ppm");
    let started = Instant::now();
    loop {
        qmp.screenshot(&path, "ppm")?;
        let picture = Picture::read(&std::fs::read(&path)?)?;
        let pixels = picture.pixels.as_chunks::<3>().0;
        if check(&|x, y| pixels[y * picture.width + x]) {
            std::fs::remove_file(&path)?;
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(20) {
            qmp.screenshot(&output()?.join("desktop-wrong.png"), "png")?;
            return Err(format!("desktop: {what} looks wrong, see desktop-wrong.png").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether the wallpaper, the taskbar and nothing else are on a screen of
/// 1280 × 800.
pub fn is_empty_desktop(pixel: &dyn Fn(usize, usize) -> [u8; 3]) -> bool {
    let is_light = |x, y| pixel(x, y).iter().map(|&part| u32::from(part)).sum::<u32>() > 250;
    let is_dark = |x, y| pixel(x, y).iter().all(|&part| part < 40);
    // A ribbon on the right, black on the left, and glass with a light edge.
    is_light(1050, 560) && is_dark(300, 300) && is_dark(640, 200) && is_light(300, 732)
}

pub fn press(qmp: &mut Qmp, keys: &[&str]) -> Result<()> {
    for key in keys {
        qmp.console(&format!("sendkey {key} 20"))?;
        std::thread::sleep(Duration::from_millis(120));
    }
    Ok(())
}

/// The normal disk must lead to the desktop without any typing.
fn check_desktop_at_start() -> Result<()> {
    let disk = build_image(&[], First::Desktop)?;
    let actions: Actions = &|qmp, _| {
        see(qmp, "the desktop after starting", is_empty_desktop)?;
        qmp.screenshot(&output()?.join("desktop.png"), "png")
    };
    boot("desktop-start", &Machine::default(), &disk, READY, actions)?;
    println!("passed: desktop at start");
    Ok(())
}

const CONTENT: [u8; 3] = [0x09, 0x09, 0x0b];
const CARD: [u8; 3] = [0x18, 0x18, 0x1b];

/// Opens Files on an empty desktop, moves its window around and closes it.
pub fn move_a_window(qmp: &mut Qmp, log: &Path, hand: &mut Hand) -> Result<()> {
    // The first program in the Start menu shows files.
    press(qmp, &["f10", "down", "ret"])?;
    see(qmp, "Files", |pixel| pixel(700, 500) == CONTENT && pixel(230, 500) == CARD)?;
    hand.drag(qmp, (600, 90), (500, 60))?;
    see(qmp, "the moved window", |pixel| pixel(130, 500) == CARD)?;
    hand.drag(qmp, (500, 60), (0, 400))?;
    see(qmp, "the window on the left", |pixel| pixel(20, 715) == CARD)?;
    // Double-click makes it as large as possible, and the cross closes it.
    hand.click(qmp, 300, 20)?;
    hand.click(qmp, 300, 20)?;
    see(qmp, "the large window", |pixel| pixel(1260, 500) == CONTENT)?;
    hand.click(qmp, 1255, 20)?;
    wait_for_text(log, "(files): Some(Finished(0))")?;
    see(qmp, "the desktop without the window", is_empty_desktop)
}

/// Uses the desktop with mouse and keyboard and looks at the pixels.
fn check_desktop() -> Result<()> {
    let disk = build_image(&["input-test"], First::Terminal)?;
    let actions: Actions = &|qmp, log| {
        let mut hand = Hand { x: 640, y: 400 };
        type_text(qmp, "desktop\n")?;
        wait_for_text(log, "screen: The desktop is open")?;
        see(qmp, "the empty desktop", is_empty_desktop)?;

        move_a_window(qmp, log, &mut hand)?;

        // Search finds programs. The second page is about the clock, and its
        // first control after the eight pages is the kind of clock.
        press(qmp, &["f10", "s", "e", "t", "t", "ret"])?;
        see(qmp, "Settings", |pixel| pixel(640, 625) == CONTENT && pixel(700, 190) == CARD)?;
        press(qmp, &["tab", "tab", "spc"])?;
        press(qmp, &["tab"; 7])?;
        press(qmp, &["spc", "alt-f4"])?;
        wait_for_text(log, "(settings): Some(Finished(0))")?;

        // The terminal runs commands in a window, and stops them.
        press(qmp, &["f10", "t", "e", "r", "ret"])?;
        see(qmp, "Terminal", |pixel| pixel(1000, 600) == CONTENT)?;
        std::thread::sleep(Duration::from_millis(500));
        type_text(qmp, "echo inside > inside.txt\n")?;
        wait_for_text(log, "(echo): Some(Finished(0))")?;
        type_text(qmp, "primes\n")?;
        std::thread::sleep(Duration::from_millis(1500));
        press(qmp, &["ctrl-c"])?;
        wait_for_text(log, "(primes): Some(Stopped)")?;
        type_text(qmp, "exit\n")?;
        wait_for_text(log, "(terminal): Some(Finished(0))")?;

        // The last item of the desktop's own menu leads back.
        hand.go(qmp, 1150, 400)?;
        qmp.console("mouse_button 2")?;
        std::thread::sleep(Duration::from_millis(60));
        qmp.console("mouse_button 0")?;
        std::thread::sleep(Duration::from_millis(300));
        press(qmp, &["up", "ret"])?;
        wait_for_text(log, "screen: Desktop 1280 × 800: ")?;
        type_text(qmp, "show /settings/desktop.txt\n")?;
        wait_for_text(log, "screen: 24-hour clock: no")?;
        type_text(qmp, "show inside.txt\n")?;
        wait_for_text(log, "screen: inside")?;

        // A program that gave the screen back must not reach it any more.
        type_text(qmp, "crash 13\n")?;
        wait_for_text(log, "(crash): Some(Fault(\"wrote to 0x10000")?;
        // The way out when a desktop does not react.
        type_text(qmp, "desktop\n")?;
        see(qmp, "the second desktop", is_empty_desktop)?;
        press(qmp, &["f10", "down", "ret"])?;
        see(qmp, "Files again", |pixel| pixel(700, 500) == CONTENT)?;
        press(qmp, &["ctrl-alt-backspace"])?;
        wait_for_text(log, "(desktop): Some(Stopped)")?;
        type_text(qmp, "echo still here\n")?;
        wait_for_text(log, "screen: still here")?;
        std::thread::sleep(Duration::from_secs(1));
        Ok(())
    };
    let report = boot("desktop-end", &Machine::default(), &disk, READY, actions)?;
    if report.log.matches("(files): Some(Finished(0))").count() != 2 {
        return Err("desktop: programs do not end with it".into());
    }
    println!("passed: desktop");
    for line in report.log.lines().filter(|line| line.contains("screen: Desktop ")) {
        println!("        {}", line.trim_start_matches("[info] screen: "));
    }
    Ok(())
}

/// The desktop takes another size of the screen, and the terminal gets its own back.
fn check_sizes() -> Result<()> {
    let disk = build_image(&["input-test"], First::Terminal)?;
    let actions: Actions = &|qmp, log| {
        let size = |qmp: &mut Qmp| -> Result<(usize, usize)> {
            let path = output()?.join("size.ppm");
            qmp.screenshot(&path, "ppm")?;
            let picture = Picture::read(&std::fs::read(&path)?)?;
            std::fs::remove_file(&path)?;
            Ok((picture.width, picture.pixels.len() / 3 / picture.width.max(1)))
        };
        let before = size(qmp)?;
        type_text(qmp, "write /settings/desktop.txt screen: 1920 x 1080\n")?;
        wait_for_text(log, "screen: Saved /settings/desktop.txt")?;
        type_text(qmp, "desktop\n")?;
        wait_for_text(log, "screen: The desktop is open")?;
        std::thread::sleep(Duration::from_secs(3));
        qmp.screenshot(&output()?.join("desktop-large.png"), "png")?;
        let during = size(qmp)?;
        press(qmp, &["ctrl-alt-backspace"])?;
        wait_for_text(log, "(desktop): Some(Stopped)")?;
        std::thread::sleep(Duration::from_secs(1));
        let after = size(qmp)?;
        if (before, during, after) != ((1280, 800), (1920, 1080), (1280, 800)) {
            return Err(format!("sizes: {before:?}, {during:?}, {after:?}").into());
        }
        type_text(qmp, "echo as before\n")?;
        wait_for_text(log, "screen: as before")
    };
    boot("sizes", &Machine::default(), &disk, READY, actions)?;
    println!("passed: sizes of the screen");
    Ok(())
}

/// Works with the programs that come with the desktop, and looks at the files
/// that this leaves behind.
fn check_apps() -> Result<()> {
    let disk = build_image(&["input-test"], First::Terminal)?;
    let actions: Actions = &|qmp, log| {
        let mut hand = Hand { x: 640, y: 400 };
        let open = |qmp: &mut Qmp, name: &str, what: &str| {
            press(qmp, &["f10"])?;
            std::thread::sleep(Duration::from_millis(400));
            type_text(qmp, name)?;
            press(qmp, &["ret"])?;
            see(qmp, what, |pixel| pixel(640, 540) != pixel(1270, 790))?;
            std::thread::sleep(Duration::from_millis(700));
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        type_text(qmp, "desktop\n")?;
        see(qmp, "the empty desktop", is_empty_desktop)?;

        // Closing asks about a new text, then for a name.
        open(qmp, "notes", "Notes")?;
        see(qmp, "an empty note", |pixel| pixel(640, 540) == CONTENT)?;
        type_text(qmp, "hello apps\nsecond line")?;
        press(qmp, &["alt-f4", "ret", "ret"])?;
        wait_for_text(log, "(notes): Some(Finished(0))")?;

        // A result goes from one program to another.
        open(qmp, "calculator", "Calculator")?;
        type_text(qmp, "12/5/3")?;
        press(qmp, &["ret", "ctrl-c", "alt-f4"])?;
        wait_for_text(log, "(calculator): Some(Finished(0))")?;
        open(qmp, "notes", "Notes again")?;
        press(qmp, &["ctrl-v", "ctrl-v", "ctrl-z", "ctrl-s"])?;
        std::thread::sleep(Duration::from_millis(300));
        type_text(qmp, "result\n")?;
        press(qmp, &["alt-f4"])?;
        see(qmp, "the desktop after Notes", is_empty_desktop)?;

        press(qmp, &["print"])?;
        std::thread::sleep(Duration::from_secs(2));
        open(qmp, "photos", "Photos")?;
        press(qmp, &["down", "ret", "alt-f4"])?;
        wait_for_text(log, "(photos): Some(Finished(0))")?;

        // Documents comes first. Copy it with everything in it, and move the
        // original to the bin.
        open(qmp, "files", "Files")?;
        press(qmp, &["down", "ctrl-c", "ctrl-v"])?;
        std::thread::sleep(Duration::from_secs(1));
        press(qmp, &["up", "up", "up", "delete"])?;
        std::thread::sleep(Duration::from_millis(500));
        press(qmp, &["alt-f4"])?;
        wait_for_text(log, "(files): Some(Finished(0))")?;

        open(qmp, "task", "Task Manager")?;
        press(qmp, &["alt-f4"])?;
        wait_for_text(log, "(tasks): Some(Finished(0))")?;

        // The Luxe Store looks for updates, installs a game and opens it. Without
        // the signing key, the disk has no packages.
        if contents(First::Terminal)?.files.iter().any(|(path, _)| path.starts_with("packages/")) {
            open(qmp, "store", "the Luxe Store")?;
            wait_for_text(log, "(luxe): Some(Finished(0))")?;
            std::thread::sleep(Duration::from_millis(500));
            type_text(qmp, "mines")?;
            press(qmp, &["down", "ret", "ret"])?;
            std::thread::sleep(Duration::from_secs(3));
            press(qmp, &["ret"])?;
            std::thread::sleep(Duration::from_secs(2));
            press(qmp, &["left", "ret", "alt-f4"])?;
            wait_for_text(log, "(mines): Some(Finished(0))")?;
            press(qmp, &["alt-f4"])?;
            wait_for_text(log, "(store): Some(Finished(0))")?;
        }

        // Leaving the desktop closes programs first, and one of them asks.
        open(qmp, "notes", "the last note")?;
        type_text(qmp, "lost")?;
        hand.go(qmp, 1150, 400)?;
        qmp.console("mouse_button 2")?;
        std::thread::sleep(Duration::from_millis(60));
        qmp.console("mouse_button 0")?;
        std::thread::sleep(Duration::from_millis(300));
        press(qmp, &["up", "ret"])?;
        std::thread::sleep(Duration::from_millis(500));
        press(qmp, &["tab", "ret"])?;
        wait_for_text(log, "screen: Desktop 1280 × 800: ")?;

        for (command, answer) in [
            ("show \"/Bin/Documents/hello apps.txt\"\n", "screen: second line"),
            ("show \"/Documents 2/result.txt\"\n", "screen: 0.8"),
            ("list /Pictures\n", ".png"),
        ] {
            type_text(qmp, command)?;
            wait_for_text(log, answer)?;
        }
        Ok(())
    };
    let report = boot("apps", &Machine::default(), &disk, READY, actions)?;
    // The start-up itself makes programs crash, to see that they are stopped.
    let after = report.log.split_once(READY).map_or("", |(_, after)| after);
    if after.contains("screen: 0.80.8") || after.contains("Some(Fault") {
        return Err("apps: something went wrong, see the log".into());
    }
    println!("passed: programs of the desktop");
    Ok(())
}

pub fn boot(
    name: &str,
    machine: &Machine,
    image: &Path,
    until: &str,
    actions: Actions,
) -> Result<Report> {
    let folder = output()?;
    let (mut running, mut qmp, log_path) = start(name, machine, image)?;

    wait_for_start(name, &mut running, &mut qmp, &log_path, until)?;
    actions(&mut qmp, &log_path)?;
    // Let the last instructions run, so the processor reaches its halt state.
    std::thread::sleep(Duration::from_millis(500));

    // One look can hit a short moment of work. A busy processor never sleeps.
    let mut registers = qmp.console("info registers")?;
    for _ in 0..10 {
        if registers.contains("HLT=1") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        registers = qmp.console("info registers")?;
    }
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
