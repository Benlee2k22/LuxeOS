//! Lets Luxe OS use the network of the virtual machine: it gets an address from
//! QEMU and files from small servers that run here.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::boot_test::{READY, boot, type_text, wait_for_text};
use crate::qemu::Machine;
use crate::qmp::Qmp;
use crate::sparse::SparseDisk;
use crate::{First, Result, build_image, image, output, root};

/// Large enough to need many round trips.
fn contents() -> Vec<u8> {
    (0..3_000_000u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect()
}

/// Answers one request over HTTP.
fn answer(stream: &mut TcpStream) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let first = lines.next().unwrap_or_else(|| Ok(String::new()))?;
    while lines.next().is_some_and(|line| line.is_ok_and(|line| !line.is_empty())) {}
    let mut send = |head: &str, body: &[u8]| {
        write!(stream, "HTTP/1.1 {head}\r\nConnection: close\r\n\r\n")?;
        stream.write_all(body)
    };
    let body = contents();
    match first.split(' ').nth(1).unwrap_or("") {
        "/data.bin" => send(&format!("200 OK\r\nContent-Length: {}", body.len()), &body),
        "/moved" => send("302 Found\r\nLocation: /pieces/other.bin", b""),
        "/pieces/other.bin" => {
            send("200 OK\r\nTransfer-Encoding: chunked", b"")?;
            for piece in body.chunks(70_001) {
                write!(stream, "{:x}\r\n", piece.len())?;
                stream.write_all(piece)?;
                write!(stream, "\r\n")?;
            }
            write!(stream, "0\r\n\r\n")
        }
        // Promises more than it sends.
        "/short" => send("200 OK\r\nContent-Length: 1000", &body[..500]),
        "/authority.der" => {
            let file = std::fs::read(root().join("networking/tls/tests/authority.der"))?;
            send(&format!("200 OK\r\nContent-Length: {}", file.len()), &file)
        }
        _ => send("404 Not Found\r\nContent-Length: 0", b""),
    }
}

/// Starts a server and returns its port.
fn start_server() -> Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            // The test looks at the other side, so problems show up there.
            std::thread::spawn(move || _ = answer(&mut stream));
        }
    });
    Ok(port)
}

struct SecureServer(Child);

impl Drop for SecureServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts an encrypted server with OpenSSL, where that is installed.
fn start_secure_server() -> Result<Option<(SecureServer, u16)>> {
    let folder = output()?.join("web");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("data.bin"), contents())?;
    let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
    let file = |name: &str| root().join("networking/tls/tests").join(name);
    let server = Command::new("openssl")
        .args(["s_server", "-quiet", "-WWW", "-accept", &format!("127.0.0.1:{port}")])
        .args(["-certform", "DER", "-cert"])
        .arg(file("good.der"))
        .args(["-keyform", "DER", "-key"])
        .arg(file("server.key"))
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if server.is_err() {
        println!("        OpenSSL is not installed, so encryption is only tested in unit tests");
    }
    Ok(server.ok().map(|server| (SecureServer(server), port)))
}

pub fn run() -> Result<()> {
    let web = start_server()?;
    let secure = start_secure_server()?;
    let empty = build_image(&["input-test"], First::Terminal)?;
    for (card, chipset, disk) in [
        ("virtio-net-pci", "q35", "virtio-blk-pci"),
        ("e1000", "pc", "ide-hd"),
        ("e1000e", "q35", "virtio-blk-pci"),
        ("igb", "q35", "nvme,serial=luxe"),
        ("rtl8139", "pc", "ide-hd"),
    ] {
        let image = output()?.join("network.img");
        std::fs::copy(&empty, &image)?;
        let machine = Machine {
            network: Some(card),
            keep_changes: true,
            chipset,
            disk,
            ..Default::default()
        };
        let secure_port = secure.as_ref().map(|(_, port)| *port);
        let name = format!("network-{card}");
        let actions = |qmp: &mut Qmp, log: &Path| use_network(qmp, log, web, secure_port);
        let report = boot(&name, &machine, &image, READY, &actions)?;

        let mut files = vec!["data.bin", "other.bin"];
        if secure_port.is_some() {
            files.push("secure.bin");
        }
        let mut disk = SparseDisk::read_raw(&image)?;
        for file in files {
            if image::read_file(&mut disk, file)? != contents() {
                return Err(format!("{name}: {file} is not what the server sent").into());
            }
        }
        if image::read_file(&mut disk, "short").is_ok() {
            return Err(format!("{name}: half a file was kept").into());
        }
        let after = report.log.split_once(READY).map_or("", |(_, after)| after);
        if after.contains("Some(Fault") {
            return Err(format!("{name}: a program crashed").into());
        }
        println!("passed: {name}");
        for line in report.log.lines().filter(|line| line.contains("screen: Saved")) {
            println!("        {}", line.trim_start_matches("[info] screen: "));
        }
    }
    Ok(())
}

fn use_network(qmp: &mut Qmp, log: &Path, web: u16, secure: Option<u16>) -> Result<()> {
    // The address comes a moment after the start.
    std::thread::sleep(Duration::from_secs(2));
    let web = format!("http://10.0.2.2:{web}");
    for (command, answer) in [
        ("network".into(), "screen: Address       10.0.2.15/24, from the router"),
        ("ping 10.0.2.2 2".into(), "screen: 10.0.2.2 answered after"),
        (format!("download {web}/data.bin"), "screen: Saved data.bin, 2.9 MB in"),
        (format!("download {web}/moved"), "screen: Saved other.bin, 2.9 MB in"),
        (format!("download {web}/none"), "the server has no such page"),
        (format!("download {web}/short"), "the server stopped in the middle"),
        ("download 10.0.2.2:1/x".into(), "the other computer refused the connection"),
        // The service comes back when it is stopped.
        ("stop networking".into(), "screen: Stopped networking"),
        ("ping 10.0.2.2 1".into(), "there is no network"),
    ] {
        type_text(qmp, &(command + "\n"))?;
        wait_for_text(log, answer)?;
    }
    let Some(secure) = secure else { return Ok(()) };
    std::thread::sleep(Duration::from_secs(3));
    let secure = format!("download https://10.0.2.2:{secure}/data.bin secure.bin");
    for (command, answer) in [
        (secure.clone(), "nobody trustworthy vouches for this server"),
        ("folder /settings/certificates".into(), "screen: Created /settings/certificates"),
        (
            format!("download {web}/authority.der /settings/certificates"),
            "screen: Saved /settings/certificates/authority.der",
        ),
        (secure, "screen: Saved secure.bin, 2.9 MB in"),
    ] {
        type_text(qmp, &(command + "\n"))?;
        wait_for_text(log, answer)?;
    }
    Ok(())
}
