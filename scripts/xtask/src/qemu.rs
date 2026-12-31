//! Finds QEMU and its UEFI firmware and builds the command line.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Result, execute, output};

#[derive(Clone)]
pub struct Machine {
    pub memory_mb: u32,
    pub cpus: u32,
    pub size: (u32, u32),
    pub accel: Option<String>,
    /// The QEMU device that holds the disk.
    pub disk: &'static str,
    /// `q35` is a modern PC, `pc` an old one like VirtualBox imitates.
    pub chipset: &'static str,
    /// The QEMU device for the network, if there is one.
    pub network: Option<&'static str>,
    /// More options, for devices that only some tests need.
    pub extra: Vec<String>,
    /// Whether it may start again after a restart, instead of stopping.
    pub restarts: bool,
    /// Whether changes to the disk stay after the machine stops.
    pub keep_changes: bool,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            memory_mb: 512,
            cpus: 2,
            size: (1280, 800),
            accel: None,
            disk: "virtio-blk-pci",
            chipset: "q35",
            network: Some("virtio-net-pci"),
            extra: Vec::new(),
            restarts: false,
            keep_changes: false,
        }
    }
}

impl Machine {
    pub fn from_arguments(arguments: &[String]) -> Result<Self> {
        let mut machine = Self::default();
        let mut rest = arguments.iter();
        while let Some(option) = rest.next() {
            let value = rest.next().ok_or_else(|| format!("{option} needs a value"))?;
            match option.as_str() {
                "--memory" => machine.memory_mb = value.parse()?,
                "--cpus" => machine.cpus = value.parse()?,
                "--accel" => machine.accel = Some(value.clone()),
                "--size" => {
                    let (w, h) = value.split_once('x').ok_or("--size looks like 1920x1080")?;
                    machine.size = (w.parse()?, h.parse()?);
                }
                other => return Err(format!("unknown option '{other}'").into()),
            }
        }
        Ok(machine)
    }
}

const MISSING_QEMU: &str = "QEMU was not found.
  Windows: winget install SoftwareFreedomConservancy.QEMU
  Ubuntu:  sudo apt install qemu-system-x86 ovmf
  macOS:   brew install qemu
Or set LUXE_QEMU to the full path of qemu-system-x86_64.";

const MISSING_FIRMWARE: &str = "The UEFI firmware for QEMU was not found.
Set LUXE_OVMF_CODE and LUXE_OVMF_VARS to the two firmware files.";

fn find_qemu() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("LUXE_QEMU") {
        return Ok(path.into());
    }
    let name = format!("qemu-system-x86_64{}", std::env::consts::EXE_SUFFIX);
    let mut folders: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    // The Windows installer does not add QEMU to the PATH.
    for variable in ["ProgramFiles", "ProgramW6432"] {
        folders.extend(std::env::var_os(variable).map(|p| PathBuf::from(p).join("qemu")));
    }
    folders
        .into_iter()
        .map(|folder| folder.join(&name))
        .find(|path| path.is_file())
        .ok_or_else(|| MISSING_QEMU.into())
}

fn find_firmware(qemu: &Path) -> Result<(PathBuf, PathBuf)> {
    if let (Some(code), Some(vars)) =
        (std::env::var_os("LUXE_OVMF_CODE"), std::env::var_os("LUXE_OVMF_VARS"))
    {
        return Ok((code.into(), vars.into()));
    }
    let program = qemu.canonicalize().unwrap_or_else(|_| qemu.to_path_buf());
    let folder = program.parent().unwrap_or(Path::new("."));
    // Each code file must be paired with the variable store of its own build.
    let pairs = [
        // Shipped with QEMU for Windows.
        (folder.join("share/edk2-x86_64-code.fd"), folder.join("share/edk2-i386-vars.fd")),
        // Homebrew and other builds from source.
        (
            folder.join("../share/qemu/edk2-x86_64-code.fd"),
            folder.join("../share/qemu/edk2-i386-vars.fd"),
        ),
        ("/usr/share/OVMF/OVMF_CODE_4M.fd".into(), "/usr/share/OVMF/OVMF_VARS_4M.fd".into()),
        ("/usr/share/OVMF/OVMF_CODE.fd".into(), "/usr/share/OVMF/OVMF_VARS.fd".into()),
        (
            "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
            "/usr/share/edk2/x64/OVMF_VARS.4m.fd".into(),
        ),
    ];
    pairs
        .into_iter()
        .find(|(code, vars)| code.is_file() && vars.is_file())
        .ok_or_else(|| MISSING_FIRMWARE.into())
}

/// QEMU splits option values at commas. A doubled comma is a literal one.
fn escaped(path: &Path) -> String {
    path.display().to_string().replace(',', ",,")
}

/// The virtual machine. The caller adds the display and serial options.
pub fn command(machine: &Machine, image: &Path) -> Result<Command> {
    let qemu = find_qemu()?;
    let (code, vars) = find_firmware(&qemu)?;
    // The firmware writes to its variables, so give it a fresh copy.
    let own_vars = output()?.join("firmware-vars.fd");
    let _ = std::fs::remove_file(&own_vars);
    std::fs::write(&own_vars, std::fs::read(vars)?)?;

    let (width, height) = machine.size;
    let mut command = Command::new(qemu);
    command
        .args(["-name", "Luxe OS", "-machine", machine.chipset])
        .args(["-accel", machine.accel.as_deref().unwrap_or("tcg")])
        .args(["-cpu", "max"])
        .args(["-m", &machine.memory_mb.to_string(), "-smp", &machine.cpus.to_string()])
        .arg("-drive")
        .arg(format!("if=pflash,format=raw,unit=0,readonly=on,file={}", escaped(&code)))
        .arg("-drive")
        .arg(format!("if=pflash,format=raw,unit=1,file={}", escaped(&own_vars)))
        // Without keep_changes, writes go to a temporary file that QEMU deletes.
        .arg("-drive")
        .arg(format!(
            "if=none,id=boot,format={},snapshot={},file={}",
            if image.extension().is_some_and(|e| e == "vdi") { "vdi" } else { "raw" },
            if machine.keep_changes { "off" } else { "on" },
            escaped(image)
        ));
    let mut disk = machine.disk.to_owned();
    if machine.disk == "ide-hd" && machine.chipset == "pc" {
        // The old chipset has no SATA controller of its own. VirtualBox adds
        // the same one.
        command.args(["-device", "ahci,id=sata"]);
        disk += ",bus=sata.0";
    }
    command
        .args(&machine.extra)
        .args(["-device", &format!("{disk},drive=boot,bootindex=0")])
        .args(["-vga", "none", "-device"])
        .arg(format!("VGA,vgamem_mb=64,edid=on,xres={width},yres={height}"));
    if !machine.restarts {
        command.arg("-no-reboot");
    }
    match machine.network {
        // QEMU plays the router. Nobody outside can reach the machine.
        // With the shorter `-nic`, virtio cards would have no interrupts.
        Some(card) => {
            command.args(["-netdev", "user,id=net", "-device", &format!("{card},netdev=net")])
        }
        None => command.args(["-nic", "none"]),
    };
    Ok(command)
}

pub fn run_window(machine: &Machine, image: &Path) -> Result<()> {
    let machine = Machine { keep_changes: true, ..machine.clone() };
    println!("Starting Luxe OS. Close the QEMU window to stop.");
    execute(command(&machine, image)?.args(["-serial", "stdio"]))
}
