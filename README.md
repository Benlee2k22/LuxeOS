# Luxe OS

More performance. Less noise.

Luxe OS is a new operating system written in Rust, with its own kernel. It is
not based on Linux, Windows or any other system.

![Two windows on the Luxe OS desktop in QEMU](docs/screenshots/phase-6-desktop.png)

**Version 0.0.6 has windows and a mouse.** Luxe OS starts with its terminal. Type
`desktop` to open the first two programs with windows. A taskbar, a start menu and
everyday apps do not exist yet.
See [ROADMAP.md](ROADMAP.md).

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

`help` lists all commands. Familiar names such as `ls`, `cd`, `cat` and `ps` work
as well.

| Command | What it does |
|---|---|
| `write note.txt Hello` | Saves a text file |
| `show note.txt` | Shows it |
| `list`, `go Notes`, `folder Notes` | Lists, enters and creates folders |
| `copy`, `move`, `delete` | Work on files and folders. `delete *.txt` takes several |
| `find note`, `search milk list.txt` | Find files by name, and lines by text |
| `programs`, `stop primes` | Show and stop programs |
| `system`, `devices`, `log` | Describe the computer |
| `restart`, `shutdown` | Do that |
| `primes &` | Counts primes on every core, in the background |
| `crash 0` to `crash 12` | Break a rule on purpose and get stopped |

`list | search note > found.txt` combines programs and saves the result. `"` keeps
names with spaces together. Tab completes names, the arrow keys bring back earlier
commands, Ctrl+C stops a command and Page Up scrolls.

The shell keeps earlier commands in `/settings/history.txt`, on this disk only. A
line that starts with a space is not kept, and `history clear` forgets all.

### Windows

`desktop` opens a window with controls. Click the empty background, or press F10,
for the menu: it opens **Sketch**, a small drawing program, and leads back to the
terminal.

| Action | Mouse | Keyboard |
|---|---|---|
| Move a window | Drag its title | |
| Change its size | Drag an edge or corner | |
| Half of the screen | Drag it to the left or right edge | Ctrl+Alt+Left, Ctrl+Alt+Right |
| Whole screen | Drag it to the top, or double-click its title | Ctrl+Alt+Up |
| Back to normal, then hide | | Ctrl+Alt+Down |
| Next window | Click it, or use the menu | Alt+Tab |
| Close | The cross | Alt+F4 |

Ctrl+Alt+Backspace ends the desktop if it ever stops reacting.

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
(`assets/fonts/source/LICENSE.txt`). The licence is also on the disk, next to the
fonts in `/system/fonts`.
