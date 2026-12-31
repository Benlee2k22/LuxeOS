//! A small client for QEMU's control connection.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::Result;

pub struct Qmp {
    reader: BufReader<TcpStream>,
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl Qmp {
    pub fn connect(port: u16) -> Result<Self> {
        let deadline = Instant::now() + Duration::from_secs(20);
        let stream = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(stream) => break stream,
                Err(e) if Instant::now() > deadline => {
                    return Err(format!("QEMU did not start: {e}").into());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        let mut qmp = Self { reader: BufReader::new(stream) };
        qmp.read_line()?;
        qmp.send(r#"{"execute":"qmp_capabilities"}"#)?;
        Ok(qmp)
    }

    fn read_line(&mut self) -> Result<String> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err("QEMU closed its control connection".into());
        }
        Ok(line)
    }

    fn send(&mut self, command: &str) -> Result<String> {
        self.reader.get_mut().write_all(command.as_bytes())?;
        loop {
            let line = self.read_line()?;
            if line.starts_with(r#"{"return""#) {
                return Ok(line);
            }
            if line.starts_with(r#"{"error""#) {
                return Err(format!("QEMU refused {command}: {}", line.trim()).into());
            }
            // Anything else is an event.
        }
    }

    pub fn screenshot(&mut self, path: &Path, format: &str) -> Result<()> {
        let file = quoted(&path.display().to_string());
        self.send(&format!(
            r#"{{"execute":"screendump","arguments":{{"filename":{file},"format":"{format}"}}}}"#
        ))?;
        Ok(())
    }

    /// Runs a command from QEMU's text console, such as `info registers`.
    pub fn console(&mut self, command: &str) -> Result<String> {
        let command = quoted(command);
        self.send(&format!(
            r#"{{"execute":"human-monitor-command","arguments":{{"command-line":{command}}}}}"#
        ))
    }

    /// Plugs a device in. `options` look like on the command line of QEMU.
    pub fn plug_in(&mut self, options: &str) -> Result<()> {
        let answer = self.console(&format!("device_add {options}"))?;
        // The console has no other way to complain.
        if answer.contains("Error") { Err(answer.into()) } else { Ok(()) }
    }

    pub fn pull_out(&mut self, id: &str) -> Result<()> {
        self.console(&format!("device_del {id}")).map(|_| ())
    }

    /// Touches a tablet somewhere. Both numbers go up to 32767.
    pub fn touch(&mut self, x: u32, y: u32, is_down: bool) -> Result<()> {
        self.send(&format!(
            r#"{{"execute":"input-send-event","arguments":{{"events":[{{"type":"abs","data":{{"axis":"x","value":{x}}}}},{{"type":"abs","data":{{"axis":"y","value":{y}}}}},{{"type":"btn","data":{{"button":"left","down":{is_down}}}}}]}}}}"#
        ))
        .map(|_| ())
    }

    /// Waits until the machine stops and returns QEMU's reason for it.
    pub fn wait_for_stop(&mut self) -> Result<String> {
        loop {
            let line = self.read_line()?;
            if line.contains(r#""event": "SHUTDOWN""#) {
                return Ok(line);
            }
        }
    }

    pub fn quit(&mut self) -> Result<()> {
        self.send(r#"{"execute":"quit"}"#).map(|_| ())
    }
}
