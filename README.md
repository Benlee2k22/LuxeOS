# Luxe OS

More performance. Less noise.

Luxe OS is a new operating system written in Rust, with its own kernel. It is
not based on Linux, Windows or any other system.

![The Luxe OS start screen in QEMU](docs/screenshots/phase-4-files.png)

**Version 0.0.4 saves files.** Programs create, read, change and delete files and
folders, and everything is still there after a restart. Several programs run at
once, each in its own protected memory. There is no terminal and no desktop yet. See [ROADMAP.md](ROADMAP.md).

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

## Try it

Type a program's name and press Enter:

| Command | What it does |
|---|---|
| `write note.txt Hello` | Saves a text file |
| `show note.txt` | Shows the first line of a text file |
| `list` or `list system` | Lists a folder |
| `folder Notes` | Creates a folder |
| `rename note.txt Notes/first.txt` | Renames or moves a file or folder |
| `delete Notes/first.txt` | Deletes a file or an empty folder |
| `primes` | Counts the primes below one billion on every core |
| `crash 0` to `crash 12` | Breaks a rule on purpose and is stopped |
| `check` | Tests the kernel from inside a program |
| `clock` | Shows how long the system has been running |
| `stop primes` | Ends a program |

Put names with spaces in quotation marks: `write "Shopping list.txt" Milk`.

## Documents

| File | Contents |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | How the system is put together |
| [DEVELOPMENT.md](DEVELOPMENT.md) | Tools, commands and rules |
| [ROADMAP.md](ROADMAP.md) | The 14 phases and their status |
| [PERFORMANCE.md](PERFORMANCE.md) | Targets and real measurements |
| [BUGS.md](BUGS.md) | Known problems and limits |
| [CHANGELOG.md](CHANGELOG.md) | What changed in each version |

## Licence

Luxe OS is free software under the GNU General Public License, version 3. You may
use, study, share and change it. If you pass on a changed version, you must share
its source code under the same licence. It comes without any warranty. See
[LICENSE](LICENSE).

The Geist typeface is used under the SIL Open Font License
(`assets/fonts/source/LICENSE.txt`).
