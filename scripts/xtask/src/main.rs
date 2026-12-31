//! `cargo xtask`: builds, runs and tests Luxe OS.
//!
//! Works the same on Windows, Linux and macOS. It only ever writes inside the
//! project folder, and the virtual machine only sees the disk image made here.

mod boot_test;
mod fonts;
mod image;
mod logo;
mod network_test;
mod package_test;
mod packages;
mod pictures;
mod qemu;
mod qmp;
mod sound_test;
mod sparse;
mod usb_test;
mod virtualbox;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
Usage: cargo xtask <command>

  run         Build Luxe OS and start it in QEMU. Files you save are kept
  build       Build the bootable disk image, build/luxe-os.img
  virtualbox  Build a disk and machine for VirtualBox
  test        Boot automatically, check the results and save screenshots.
              'test network', 'test packages', 'test sound', 'test usb' and 'test power' only
              test that
  packages    Make the packages and the system update in build/repository
  key         Create the key that signs packages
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
            build_image(&[], First::Desktop)?;
            qemu::run_window(
                &machine,
                &virtualbox::create(image::create(&contents(First::Desktop)?)?)?,
            )
        }
        // Names of kernel features make a test image that stays in the terminal.
        "build" if !rest.is_empty() => {
            let features: Vec<&str> = rest.iter().map(String::as_str).collect();
            build_image(&features, First::Terminal).map(|_| ())
        }
        "build" => build_image(&[], First::Desktop).map(|_| ()),
        "virtualbox" => {
            build_image(&[], First::Desktop)?;
            virtualbox::create(image::create(&contents(First::Desktop)?)?).map(|_| ())
        }
        "test" if rest == ["network"] => network_test::run(),
        "test" if rest == ["packages"] => package_test::run(),
        "test" if rest == ["sound"] => sound_test::run(),
        "test" if rest == ["usb"] => usb_test::run(),
        "test" if rest == ["power"] => boot_test::check_battery_and_sleep(),
        "test" => boot_test::run(),
        "packages" => {
            build_image(&[], First::Desktop)?;
            packages::publish()
        }
        "key" => packages::create_key(),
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

pub fn target_folder() -> PathBuf {
    root().join(std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into()))
}

/// The programs that go on the disk image, from `userspace/programs`.
const PROGRAMS: [&str; 46] = [
    "battery",
    "calculator",
    "check",
    "copy",
    "count",
    "crash",
    "date",
    "delete",
    "desktop",
    "devices",
    "download",
    "echo",
    "files",
    "find",
    "firmware",
    "folder",
    "gallery",
    "list",
    "log",
    "lookup",
    "luxe",
    "move",
    "music",
    "network",
    "networking",
    "notes",
    "photos",
    "ping",
    "play",
    "primes",
    "programs",
    "restart",
    "search",
    "settings",
    "shell",
    "show",
    "shutdown",
    "sketch",
    "sleep",
    "stop",
    "store",
    "system",
    "tasks",
    "terminal",
    "volume",
    "write",
];

/// Files next to the programs, and where they come from in `assets`.
const OTHER_FILES: [(&str, &str); 10] = [
    ("apps.txt", "apps.txt"),
    ("keys/luxe-os.txt", "keys/luxe-os.txt"),
    ("fonts/Inter-Regular.ttf", "fonts/source/Inter-Regular.ttf"),
    ("fonts/Inter-Medium.ttf", "fonts/source/Inter-Medium.ttf"),
    ("fonts/Inter-SemiBold.ttf", "fonts/source/Inter-SemiBold.ttf"),
    ("fonts/InterDisplay-Light.ttf", "fonts/source/InterDisplay-Light.ttf"),
    ("fonts/GeistMono-Regular.ttf", "fonts/source/GeistMono-Regular.ttf"),
    ("fonts/Inter-LICENSE.txt", "fonts/source/Inter-LICENSE.txt"),
    ("libraries-LICENSE.txt", "libraries-LICENSE.txt"),
    ("fonts/Geist-LICENSE.txt", "fonts/source/Geist-LICENSE.txt"),
];

/// Folders in `assets` whose PNG files become QOI files on the disk.
const PICTURES: [&str; 2] = ["icons", "wallpapers"];

/// What the computer shows after starting.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum First {
    Desktop,
    Terminal,
}

/// Builds everything and puts them on a disk image.
///
/// Images with extra kernel features get their own file name, so a test build
/// never replaces the normal one.
pub fn build_image(kernel_features: &[&str], first: First) -> Result<PathBuf> {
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
        "--package",
        "luxe-package-programs",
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

    let contents = contents(first)?;
    let first = (first == First::Terminal && kernel_features.is_empty()).then_some("terminal");
    let name = ["luxe-os"]
        .iter()
        .chain(kernel_features)
        .chain(&first)
        .copied()
        .collect::<Vec<_>>()
        .join("-");
    let path = output()?.join(format!("{name}.img"));
    image::save(&image::create(&contents)?, &path)?;
    let size = |start: &str| {
        let files = contents.files.iter().filter(|(path, _)| path.starts_with(start));
        files.map(|(_, file)| file.len()).sum::<usize>().div_ceil(1024)
    };
    println!(
        "Created {} (system {} KiB: kernel {}, programs {}, packages {})",
        path.display(),
        size(""),
        size("kernel.elf"),
        size("programs/"),
        size("packages/")
    );
    Ok(path)
}

/// Collects what was built last.
pub fn contents(first: First) -> Result<image::Contents> {
    let folder = target_folder().join("x86_64-unknown-none/release");
    let boot = target_folder().join("x86_64-unknown-uefi/release");
    let mut files = vec![
        ("boot.efi".into(), std::fs::read(boot.join("luxe-boot.efi"))?),
        ("kernel.elf".into(), std::fs::read(folder.join("luxe-kernel"))?),
    ];
    for name in PROGRAMS {
        files.push((format!("programs/{name}"), std::fs::read(folder.join(name))?));
    }
    let assets = root().join("assets");
    for (name, source) in OTHER_FILES {
        files.push((name.into(), std::fs::read(assets.join(source))?));
    }
    for folder in PICTURES {
        let mut paths = std::fs::read_dir(assets.join(folder))?
            .map(|entry| Ok(entry?.path()))
            .collect::<Result<Vec<_>>>()?;
        paths.retain(|path| path.extension().is_some_and(|ending| ending == "png"));
        paths.sort();
        for path in paths {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            files.push((format!("{folder}/{name}.qoi"), pictures::convert(&path)?));
        }
    }
    for (name, file) in packages::on_the_disk()? {
        files.push((format!("packages/{name}"), file));
    }
    if first == First::Desktop {
        // The shell looks for this file.
        files.push(("start-desktop".into(), b"The desktop opens when Luxe OS starts.\n".to_vec()));
    }
    Ok(image::Contents { chooser: std::fs::read(boot.join("luxe-choose.efi"))?, files })
}

fn check() -> Result<()> {
    let libraries = [
        "luxe-abi",
        "luxe-acpi",
        "luxe-block",
        "luxe-boot-protocol",
        "luxe-calculator",
        "luxe-desktop-protocol",
        "luxe-fat32",
        "luxe-firmware",
        "luxe-graphics",
        "luxe-http",
        "luxe-keyboard",
        "luxe-memory",
        "luxe-mouse",
        "luxe-network",
        "luxe-network-protocol",
        "luxe-package",
        "luxe-package-logic",
        "luxe-pci",
        "luxe-pictures",
        "luxe-scheduler",
        "luxe-shell",
        "luxe-terminal",
        "luxe-tls",
        "luxe-ui",
        "luxe-music",
        "luxe-sound",
        "luxe-usb",
        "luxe-window-manager",
        "xtask",
    ];
    execute(cargo().arg("test").args(libraries.iter().flat_map(|name| ["--package", name])))?;
    for (package, target) in [
        ("luxe-boot", "x86_64-unknown-uefi"),
        ("luxe-kernel", "x86_64-unknown-none"),
        ("luxe-programs", "x86_64-unknown-none"),
        ("luxe-package-programs", "x86_64-unknown-none"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_program() {
        for command in luxe_shell::COMMANDS {
            assert!(command.built_in != PROGRAMS.contains(&command.name), "{}", command.name);
        }
    }
}
