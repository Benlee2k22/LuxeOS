//! Installs packages and updates the system in the virtual machine, from a
//! small repository that runs here. Everything is signed with a key that only
//! the test image trusts.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use luxe_package::{Entry, Info, Need, Rights, Signer, Version};

use crate::boot_test::{READY, boot, check_filesystems, type_text, wait_for_text_after};
use crate::packages::{INDEX, repository, seal};
use crate::qemu::Machine;
use crate::qmp::Qmp;
use crate::{First, Result, build_image, contents, image, output, packages};

type Files = Vec<(String, Vec<u8>)>;

/// Repositories by name, and the bytes that were sent.
struct Server {
    files: BTreeMap<String, Vec<u8>>,
    sent: AtomicU64,
}

impl Server {
    fn answer(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        let mut path = String::new();
        let mut range = None;
        for line in BufReader::new(stream.try_clone()?).lines() {
            let line = line?;
            if line.is_empty() {
                break;
            }
            if let Some(rest) = line.strip_prefix("GET ") {
                path = rest.split(' ').next().unwrap_or("").into();
            }
            if let Some(rest) = line.strip_prefix("Range: bytes=") {
                let mut numbers = rest.split('-').filter_map(|n| n.trim().parse::<usize>().ok());
                range = numbers.next().zip(numbers.next());
            }
        }
        let Some(file) = self.files.get(&path) else {
            return write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        };
        // One of the repositories does not know about ranges.
        let range = range.filter(|_| !path.starts_with("/simple/"));
        let (body, head) = match range {
            Some((from, to)) => {
                let to = (to + 1).min(file.len());
                let total = file.len();
                let head = format!(
                    "206 Partial Content\r\nContent-Range: bytes {from}-{}/{total}",
                    to - 1
                );
                (&file[from.min(to)..to], head)
            }
            None => (&file[..], "200 OK".into()),
        };
        write!(stream, "HTTP/1.1 {head}\r\nContent-Length: {}\r\n\r\n", body.len())?;
        // The other side may have enough before the end.
        if stream.write_all(body).is_ok() {
            self.sent.fetch_add(body.len() as u64, Ordering::Relaxed);
        }
        Ok(())
    }

    fn start(self: Arc<Self>) -> Result<u16> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let server = self.clone();
                std::thread::spawn(move || _ = server.answer(&mut stream));
            }
        });
        Ok(port)
    }
}

fn info(name: &str, version: Version, title: &str) -> Info {
    Info {
        name: name.into(),
        version,
        title: title.into(),
        summary: "For the test".into(),
        ..Info::default()
    }
}

/// Programs of the system under other names show what a package may do.
fn small_packages(
    system: &Files,
    version: Version,
    rights: Rights,
    signer: &Signer,
) -> Result<Vec<(Entry, Vec<u8>)>> {
    let program = |name: &str| {
        let path = format!("programs/{name}");
        let file = system.iter().find(|(other, _)| *other == path);
        Ok::<_, String>(file.ok_or(format!("{path} is missing"))?.1.clone())
    };
    let peek = Info {
        commands: vec!["peek".into(), "turn".into()],
        needs: vec![Need { name: "peek-data".into(), version: Version(1, 0, 0) }],
        rights,
        ..info("peek", version, "Peek")
    };
    let mut data = info("peek-data", Version(1, 0, 0), "Data");
    data.kind = luxe_package::Kind::Data;
    // The same programs in every version do not have to be sent again.
    let own: Vec<u8> = (0..40_000u32)
        .map(|n| (n.wrapping_mul(2_654_435_761 + u32::from(version.1)) >> 11) as u8)
        .collect();
    let programs = vec![
        ("peek".into(), program("show")?),
        ("turn".into(), program("restart")?),
        ("own.bin".into(), own),
    ];
    Ok(vec![
        seal(&peek, &programs, signer)?,
        seal(&data, &vec![("some/data.txt".into(), b"from the package\n".to_vec())], signer)?,
    ])
}

fn system_update(version: Version, files: &Files, signer: &Signer) -> Result<(Entry, Vec<u8>)> {
    let mut info = packages::system_description()?;
    info.version = version;
    seal(&info, files, signer)
}

/// Types commands and waits for what must appear.
fn talk(qmp: &mut Qmp, log: &Path, commands: &[(String, &str)]) -> Result<()> {
    for (command, answer) in commands {
        let before = std::fs::read(log)?.len();
        type_text(qmp, &format!("{command}\n"))?;
        let result = wait_for_text_after(log, before, answer);
        result.map_err(|e| {
            let text = std::fs::read(log).unwrap_or_default();
            let text = String::from_utf8_lossy(&text[before..]);
            // What the kernel says about its sleep would hide everything else.
            let is_quiet = |line: &&str| line.contains("idle: ") || line.contains("in use: ");
            let text: Vec<&str> = text.lines().filter(|line| !is_quiet(line)).collect();
            let text = text.join("\n");
            format!("{command}: {e}\n\n{text}")
        })?;
    }
    Ok(())
}

pub fn run() -> Result<()> {
    let signer = Signer::new(*b"Only the test image trusts this.");
    let stranger = Signer::new([9; 32]);

    // A system whose kernel stops with an error, and one that works.
    build_image(&["panic-test"], First::Terminal)?;
    let mut panics = contents(First::Terminal)?;
    build_image(&["hang-test"], First::Terminal)?;
    let mut hangs = contents(First::Terminal)?;
    build_image(&["input-test"], First::Terminal)?;
    let mut system = contents(First::Terminal)?;
    for contents in [&mut panics, &mut hangs, &mut system] {
        contents.replace("keys/test.txt", signer.public_text().into_bytes());
    }
    let image = output()?.join("packages.img");
    image::save(&image::create(&system)?, &image)?;

    let Version(major, minor, patch) = packages::system_description()?.version;
    let later = |by: u16| Version(major, minor, patch + by);
    let first = Version(1, 0, 0);
    let second = Version(1, 1, 0);
    let no_rights = Rights::default();
    let files_right = Rights { files: true, ..no_rights };
    let old = small_packages(&system.files, first, no_rights, &signer)?;
    let new = small_packages(&system.files, second, files_right, &signer)?;
    let mut damaged = new.clone();
    let place = damaged[0].1.len() - 1000;
    damaged[0].1[place] ^= 1;

    let mut next = image::Contents { chooser: Vec::new(), files: system.files.clone() };
    next.replace("news.txt", b"This file is new\n".to_vec());
    let mut broken = image::Contents { chooser: Vec::new(), files: system.files.clone() };
    broken.replace("kernel.elf", b"not a kernel".to_vec());

    let mut files = BTreeMap::new();
    let mut add = |name: &str, all: Files| {
        for (path, file) in all {
            files.insert(format!("/{name}/{path}"), file);
        }
    };
    add("old", repository(old.clone(), (1, 0), &signer));
    add("new", repository(new.clone(), (2, 0), &signer));
    add("simple", repository(new.clone(), (1, 0), &signer));
    add("damaged", repository(damaged, (1, 0), &signer));
    add("forged", repository(new, (1, 0), &stranger));
    add("next", repository(vec![system_update(later(1), &next.files, &signer)?], (1, 0), &signer));
    let broken = system_update(later(2), &broken.files, &signer)?;
    add("broken", repository(vec![broken], (1, 0), &signer));
    let panics = system_update(later(3), &panics.files, &signer)?;
    add("panics", repository(vec![panics], (1, 0), &signer));
    let hangs = system_update(later(4), &hangs.files, &signer)?;
    add("hangs", repository(vec![hangs], (1, 0), &signer));
    // An old index at the address of a newer one.
    let old_index = files[&format!("/old/{INDEX}")].clone();

    let server = Arc::new(Server { files, sent: AtomicU64::new(0) });
    let port = server.clone().start()?;
    let machine = Machine { keep_changes: true, ..Default::default() };
    let use_place = |name: &str| {
        let command = format!("write /settings/repositories.txt http://10.0.2.2:{port}/{name}");
        (command, "Saved /settings/repositories.txt")
    };
    let say = |command: &str, answer: &'static str| (command.to_string(), answer);
    let start = |name: &str, commands: &[(String, &str)]| -> Result<String> {
        let name = format!("packages-{name}");
        let actions = |qmp: &mut Qmp, log: &Path| talk(qmp, log, commands);
        let report = boot(&name, &machine, &image, READY, &actions)?;
        let after = report.log.split_once(READY).map_or("", |(_, after)| after);
        if after.contains("Some(Fault") {
            return Err(format!("{name}: a program crashed\n\n{after}").into());
        }
        println!("passed: {name}");
        Ok(report.log)
    };

    start(
        "programs",
        &[
            say("ping 10.0.2.2 1", "10.0.2.2 answered"),
            say("write note.txt hello there", "Saved note.txt"),
            use_place("forged"),
            say("luxe update", "not signed by anybody"),
            say("luxe install peek", "There is no package called peek"),
            use_place("old"),
            say("luxe update", "Everything is up to date"),
            say("luxe install peek", "Installed Peek 1.0.0"),
            // It may read the system and packages, and nothing else.
            say("peek /programs/peek-data/1.0.0/some/data.txt", "from the package"),
            say("peek note.txt", "the program has no right to do this"),
            say("peek /settings/repositories.txt", "the program has no right to do this"),
            say("turn", "the program has no right to do this"),
            say("luxe remove peek-data", "peek-data is needed by peek"),
            // Nobody but the package manager changes packages.
            say("delete /programs --all", "the program has no right to do this"),
            say("write /update/kernel.elf x", "the program has no right to do this"),
            use_place("damaged"),
            say("luxe update", "peek 1.1.0"),
            say("luxe upgrade", "Cannot get Peek: own.bin arrived damaged"),
            use_place("simple"),
            say("luxe update", "peek 1.1.0"),
            say("luxe upgrade", "Updated Peek 1.1.0"),
            say("peek note.txt", "hello there"),
            say("peek /settings/repositories.txt", "the program has no right to do this"),
            say("luxe forbid peek files", "Peek may not use: files"),
            say("peek note.txt", "the program has no right to do this"),
            say("luxe allow peek files", "Peek may use: files"),
            say("peek note.txt", "hello there"),
            say("luxe undo", "Undone: Updated Peek 1.1.0"),
            say("peek note.txt", "the program has no right to do this"),
            say("luxe repair", "Everything is as it should be"),
            say("luxe remove peek", "Nobody needs peek-data any more"),
            say("peek note.txt", "There is no command called peek"),
            say("luxe clean", "Removed peek-data"),
        ],
    )?;

    // An update of the system, and the way back.
    let before = server.sent.load(Ordering::Relaxed);
    let ready = "is ready. It starts the next time";
    start(
        "update",
        &[
            say("ping 10.0.2.2 1", "10.0.2.2 answered"),
            use_place("next"),
            say("luxe update", "luxe upgrade luxe-os"),
            say("luxe upgrade luxe-os", ready),
            say("show /system/news.txt", "it does not exist"),
        ],
    )?;
    let sent = server.sent.load(Ordering::Relaxed) - before;
    let whole = server.files.iter().find(|(path, _)| path.starts_with("/next/luxe-os"));
    let whole = whole.map_or(0, |(_, file)| file.len() as u64);
    println!("        {} of {} KiB were sent for the update", sent / 1024, whole / 1024);
    if sent * 4 > whole {
        return Err("packages: files that are there already were sent again".into());
    }
    let shown = format!("This is the first start of Luxe OS {}", later(1));
    let log = start(
        "updated",
        &[
            say("show /system/news.txt", "This file is new"),
            say("luxe undo luxe-os", "starts the next time you start the computer"),
        ],
    )?;
    expect(&log, &shown)?;
    start(
        "back",
        &[
            say("show /system/news.txt", "it does not exist"),
            say("luxe undo luxe-os", "starts the next time you start the computer"),
        ],
    )?;
    start(
        "forward",
        &[
            say("show /system/news.txt", "This file is new"),
            use_place("broken"),
            say("ping 10.0.2.2 1", "10.0.2.2 answered"),
            say("luxe update", "luxe upgrade luxe-os"),
            say("luxe upgrade luxe-os", ready),
        ],
    )?;

    // A new version that cannot even begin. The old one starts in its place.
    let log = start(
        "broken-update",
        &[
            say("show /system/news.txt", "This file is new"),
            use_place("panics"),
            say("ping 10.0.2.2 1", "10.0.2.2 answered"),
            say("luxe update", "luxe upgrade luxe-os"),
            say("luxe upgrade luxe-os", ready),
        ],
    )?;
    expect(&log, "The kernel file is damaged")?;
    expect(&log, "The new version did not start")?;

    // One that starts and then stops with an error gets two tries.
    for number in 1..=2 {
        let name = format!("packages-panic-{number}");
        boot(&name, &machine, &image, "PANIC REPORT COMPLETE", &|_, _| Ok(()))?;
        println!("passed: {name}");
    }
    let log = start("after-panic", &[say("show /system/news.txt", "This file is new")])?;
    expect(&log, "The new version did not start")?;

    // One that hangs has to be restarted by the watchdog, twice, without anybody's
    // help. The machine starts again on its own.
    start(
        "before-hang",
        &[
            use_place("hangs"),
            say("ping 10.0.2.2 1", "10.0.2.2 answered"),
            say("luxe update", "luxe upgrade luxe-os"),
            say("luxe upgrade luxe-os", ready),
        ],
    )?;
    let restarts = Machine { restarts: true, ..machine.clone() };
    let report =
        boot("packages-hang", &restarts, &image, "The new version did not start", &|_, _| Ok(()))?;
    if report.log.matches("this version hangs, restarting").count() != 2 {
        return Err(format!("packages-hang: wrong number of restarts\n\n{}", report.log).into());
    }
    println!("passed: packages-hang");

    check_filesystems(&image)?;

    // Somebody in between hands out an index from last week.
    let index = server.files[&format!("/new/{INDEX}")].clone();
    let port =
        Arc::new(Moving { indexes: [index, old_index], count: AtomicU64::new(0) }).start()?;
    start(
        "old-index",
        &[
            (
                format!("write /settings/repositories.txt http://10.0.2.2:{port}/new"),
                "Saved /settings/repositories.txt",
            ),
            say("ping 10.0.2.2 1", "10.0.2.2 answered"),
            say("luxe update", "Everything is up to date"),
            say("luxe update", "the server sends an older list than before"),
        ],
    )?;
    Ok(())
}

fn expect(log: &str, text: &str) -> Result<()> {
    if log.contains(text) { Ok(()) } else { Err(format!("'{text}' is missing\n\n{log}").into()) }
}

/// Sends a good index the first time and an older one after that.
struct Moving {
    indexes: [Vec<u8>; 2],
    count: AtomicU64,
}

impl Moving {
    fn start(self: Arc<Self>) -> Result<u16> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let count = self.count.fetch_add(1, Ordering::Relaxed);
                let index = self.indexes[count.min(1) as usize].clone();
                let files = BTreeMap::from([(format!("/new/{INDEX}"), index)]);
                let _ = Server { files, sent: AtomicU64::new(0) }.answer(&mut stream);
            }
        });
        Ok(port)
    }
}
