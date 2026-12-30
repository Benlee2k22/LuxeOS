# Luxe OS

More performance. Less noise.

Luxe OS is a new operating system written in Rust, with its own kernel. It is
not based on Linux, Windows or any other system.

![The Luxe OS start screen in QEMU](docs/screenshots/phase-2-start.png)

**Version 0.0.2 has a working kernel core.** It manages memory, handles
interrupts, reads the keyboard and sleeps when there is nothing to do. There are
no programs, no storage and no desktop yet. See [ROADMAP.md](ROADMAP.md).

## Run it

Luxe OS runs in QEMU, a virtual machine. It never touches your real disks.

**VirtualBox:** open `build/virtualbox/luxe-os.vbox` and press Start. The
processor's virtualisation feature (AMD-V or VT-x) must be on in the BIOS.
`cargo xtask virtualbox` creates these files.

**Windows with QEMU:** install QEMU, then double-click `run.cmd`.

```
winget install SoftwareFreedomConservancy.QEMU
```

**Any system with Rust and QEMU:**

```
cargo xtask run
```

[DEVELOPMENT.md](DEVELOPMENT.md) covers building and testing.

## Documents

| File | Contents |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | How the system is put together |
| [DEVELOPMENT.md](DEVELOPMENT.md) | Tools, commands and rules |
| [ROADMAP.md](ROADMAP.md) | The 14 phases and their status |
| [PERFORMANCE.md](PERFORMANCE.md) | Targets and real measurements |
| [BUGS.md](BUGS.md) | Known problems and limits |
| [CHANGELOG.md](CHANGELOG.md) | What changed in each version |

The Geist typeface is used under the SIL Open Font License
(`assets/fonts/source/LICENSE.txt`). Luxe OS itself has no licence yet.
