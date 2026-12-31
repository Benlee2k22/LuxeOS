# Development

## Tools

| Tool | Windows | Ubuntu |
|---|---|---|
| Rust 1.95 or later | `winget install Rustlang.Rustup` | https://rustup.rs |
| C++ linker | Visual Studio with "Desktop development with C++" | `sudo apt install build-essential` |
| QEMU and UEFI firmware | `winget install SoftwareFreedomConservancy.QEMU` | `sudo apt install qemu-system-x86 ovmf` |

`rust-toolchain.toml` makes rustup install the two bare-metal targets by itself.
No nightly compiler is needed.

## Commands

| Command | Result |
|---|---|
| `cargo xtask run` | Builds and starts Luxe OS in a window, with the disk from `build/virtualbox/` |
| `cargo xtask build` | Creates `build/luxe-os.img` |
| `cargo xtask virtualbox` | Creates a disk and machine in `build/virtualbox/`. Keeps the files saved on an older disk there. Open `luxe-os.vbox` to use it |
| `cargo xtask test` | Boots several virtual machines and checks each one |
| `cargo xtask check` | Unit tests and linter, warnings are errors |
| `cargo xtask logo` | Makes the logo pictures again after the artwork changed |
| `cargo xtask fonts` | Renders the fonts again after a change |

`cargo xtask help` lists the options, such as memory and screen size.

## What the boot test checks

It starts QEMU without a window and reads the serial log, the processor state
and a screenshot. For each machine it confirms that:

- all start-up steps passed
- the memory size and processor count match what QEMU was given
- the processor is asleep at an address inside the Luxe Kernel
- the screen has the right size, background and accent colour

The machines cover 128 MB to 6 GB of memory, 1 to 4 processors, two chipsets,
virtio, SATA and NVMe disks, and 1024×768 to 2880×1800 pixels.

More tests type commands on the virtual keyboard, run and stop programs, let some
of them crash, check that the kernel sleeps when idle, and cause three fatal errors on purpose. One checks the
message for a damaged kernel. Another saves files, cuts the power, starts again
from the same disk and looks for them, also from outside with `fsck.fat`. One more
shuts down and restarts two kinds of machines from the inside. The last uses the
desktop with a virtual mouse and looks at the pixels, and checks that the normal disk
starts with it. Another one writes in Notes, copies a result from Calculator, takes a
picture of the screen, copies and deletes folders in Files, and then looks for all of
it in the terminal. The last ones use the network with three cards: they fetch files
from small servers on this computer, plain and encrypted, refuse an unknown
certificate, and stop the network service to see it come back. OpenSSL has to be
installed for the encrypted part. `cargo xtask test network` runs only these. Logs and screenshots are in `build/`.

## Writing a program with a window

Follow [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md). Add the program to `assets/apps.txt` with
its icon, so that it appears in the taskbar and the Start menu.

`userspace/programs/src/bin/calculator.rs` is the example to copy. Describe the
window in `view`, change your data in `update`, and Luxe UI draws what is
different. If a program needs its own drawing, as Photos does, use `Window` and
`toolkit.rs`.

## Writing a program

Add a file to `userspace/programs/src/bin` and its name to `PROGRAMS` in
`scripts/xtask/src/main.rs`:

```rust
#![no_std]
#![no_main]

luxe_sdk::program!(main);

fn main() {
    luxe_sdk::print!("Hello from Luxe OS");
}
```

The modules in `sdk/src` list what programs can do. To make it a command, add it to
`userspace/shell/src/commands.rs`.

To use the network, add `luxe-web`. `luxe_web::get` fetches a file, and
`luxe_web::Connection` is a TCP connection. `ping.rs` and `download.rs` are examples.

## Rules

- Never claim a feature works before a test or a real boot has shown it.
- Every `unsafe` block needs a `SAFETY` comment. The linter enforces this.
- Add a dependency only if writing it ourselves would be riskier.
- Put logic that needs no hardware in a library crate, so it gets unit tests.
- After changing dependencies, run `python3 scripts/licences.py`.
- Fix errors before starting the next feature.
- Write measurements to PERFORMANCE.md and problems to BUGS.md.
- Commit each finished milestone. Do not push without permission.

## Safety

The tools write only to `target/`, `build/` and, for `fonts`, `assets/fonts/`, and for
`logo`, `assets/logo/`.
The tests give QEMU the disk image in snapshot mode, so that it does not change.
`cargo xtask run` keeps the changes, on the disk image only.
Never write the image to a real disk during development.
