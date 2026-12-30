//! `cargo xtask`: builds, runs and tests Luxe OS.
//!
//! Works the same on Windows, Linux and macOS. It only ever writes inside the
//! project folder, and the virtual machine only sees the disk image made here.

mod boot_test;
mod fat32;
mod fonts;
mod image;
mod logo;
mod qemu;
mod qmp;
mod virtualbox;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
Usage: cargo xtask <command>

  run         Build Luxe OS and start it in QEMU
  build       Build the bootable disk image, build/luxe-os.img
  virtualbox  Build a disk and machine for VirtualBox
  test        Boot automatically, check the results and save screenshots
  check       Run the unit tests and the linter
  fonts       Rebuild the bitmap fonts in assets/fonts
  logo        Rebuild the logo pictures from assets/logo/luxe-os.png

Options for run:
  --memory <MB>      Memory for the virtual machine (default 512)
  --cpus <N>         Processors (default 2)
  --size <WxH>       Screen size, for example 1920x1080 (default 1280x800)
  --accel <NAME>     Hardware acceleration: whpx (Windows), kvm (Linux), hvf (macOS)

QEMU and its firmware are found automatically. To choose them yourself, set
LUXE_QEMU, LUXE_OVMF_CODE and LUXE_OVMF_VARS.";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(arguments: &[String]) -> Result<()> {
    let (command, rest) = arguments.split_first().ok_or(HELP)?;
    match command.as_str() {
        "run" => {
            let machine = qemu::Machine::from_arguments(rest)?;
            qemu::run_window(&machine, &build_image(&[])?)
        }
        "build" => build_image(&[]).map(|_| ()),
        "virtualbox" => virtualbox::create(&build_image(&[])?).map(|_| ()),
        "test" => boot_test::run(),
        "check" => check(),
        "fonts" => fonts::generate(),
        "logo" => logo::generate(),
        "help" | "--help" | "-h" => {
            println!("{HELP}");
            Ok(())
        }
        other => Err(format!("unknown command '{other}'\n\n{HELP}").into()),
    }
}

pub fn root() -> PathBuf {
    // This file is at <root>/scripts/xtask/src/main.rs.
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("project folder").to_path_buf()
}

/// Folder for everything that is generated. Git ignores it.
pub fn output() -> Result<PathBuf> {
    let folder = root().join("build");
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

pub fn execute(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .map_err(|e| format!("cannot start {}: {e}", command.get_program().display()))?;
    if status.success() { Ok(()) } else { Err(format!("{command:?} failed").into()) }
}

fn cargo() -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(root());
    command
}

fn target_folder() -> PathBuf {
    root().join(std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into()))
}

pub fn bootloader_path() -> PathBuf {
    target_folder().join("x86_64-unknown-uefi/release/luxe-boot.efi")
}

/// The programs that go on the disk image, from `userspace/programs`.
const PROGRAMS: [&str; 4] = ["check", "clock", "crash", "primes"];

/// Builds everything and puts them on a disk image.
///
/// Images with extra kernel features get their own file name, so a test build
/// never replaces the normal one.
pub fn build_image(kernel_features: &[&str]) -> Result<PathBuf> {
    println!("Building the bootloader, kernel and programs");
    execute(cargo().args([
        "build",
        "--release",
        "--package",
        "luxe-boot",
        "--target",
        "x86_64-unknown-uefi",
    ]))?;
    execute(cargo().args([
        "build",
        "--release",
        "--package",
        "luxe-programs",
        "--target",
        "x86_64-unknown-none",
    ]))?;
    let mut kernel = cargo();
    kernel.args([
        "build",
        "--release",
        "--package",
        "luxe-kernel",
        "--target",
        "x86_64-unknown-none",
    ]);
    if !kernel_features.is_empty() {
        kernel.args(["--features", &kernel_features.join(",")]);
    }
    execute(&mut kernel)?;

    let bootloader = std::fs::read(bootloader_path())?;
    let kernel = std::fs::read(target_folder().join("x86_64-unknown-none/release/luxe-kernel"))?;

    let programs = PROGRAMS
        .iter()
        .map(|&name| {
            let path = target_folder().join("x86_64-unknown-none/release").join(name);
            Ok((name, std::fs::read(path)?))
        })
        .collect::<Result<Vec<_>>>()?;
    let programs = image::archive(&programs)?;

    let name = ["luxe-os"].iter().chain(kernel_features).copied().collect::<Vec<_>>().join("-");
    let path = output()?.join(format!("{name}.img"));
    image::create(&path, &bootloader, &kernel, &programs)?;
    println!(
        "Created {} (bootloader {} KiB, kernel {} KiB, programs {} KiB)",
        path.display(),
        bootloader.len().div_ceil(1024),
        kernel.len().div_ceil(1024),
        programs.len().div_ceil(1024)
    );
    Ok(path)
}

fn check() -> Result<()> {
    let libraries = [
        "luxe-acpi",
        "luxe-boot-protocol",
        "luxe-graphics",
        "luxe-keyboard",
        "luxe-memory",
        "luxe-pci",
        "luxe-scheduler",
        "xtask",
    ];
    execute(cargo().arg("test").args(libraries.iter().flat_map(|name| ["--package", name])))?;
    for (package, target) in [
        ("luxe-boot", "x86_64-unknown-uefi"),
        ("luxe-kernel", "x86_64-unknown-none"),
        ("luxe-programs", "x86_64-unknown-none"),
    ] {
        execute(cargo().args([
            "clippy",
            "--release",
            "--package",
            package,
            "--target",
            target,
            "--",
            "-D",
            "warnings",
        ]))?;
    }
    execute(
        cargo()
            .args(["clippy", "--all-targets"])
            .args(libraries.iter().flat_map(|name| ["--package", name]))
            .args(["--", "-D", "warnings"]),
    )
}
