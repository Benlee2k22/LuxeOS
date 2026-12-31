# Luxe OS

More performance. Less noise.

Luxe OS is a new operating system written in Rust, with its own kernel. It is
not based on Linux, Windows or any other system.

![The Luxe OS desktop with the Start menu, in QEMU](docs/screenshots/phase-7-start.png)

**Version 0.0.7 has a desktop.** Luxe OS starts with a wallpaper, a glass taskbar, a
Start menu and the programs Files, Terminal, Sketch, Controls and Settings. There is
no network, no sound and no web browser yet.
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

## The desktop

- **Start menu:** click the logo, or press F10 or the logo key. Type to search
  programs and files.
- **Icons:** drag them to another place, double-click to open, right-click for more.
- **Files** shows folders and texts, and moves things to the bin.
- **Settings** has three levels of visual quality, turns animations off and changes
  the clock.
- The clock at the bottom right opens messages from programs.

## Commands

Open the Terminal from the taskbar.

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

| Action | Mouse | Keyboard |
|---|---|---|
| Move a window | Drag its title | |
| Change its size | Drag an edge or corner | |
| Half of the screen | Drag it to the left or right edge | Ctrl+Alt+Left, Ctrl+Alt+Right |
| Whole screen | Drag it to the top, or double-click its title | Ctrl+Alt+Up |
| Back to normal, then hide | | Ctrl+Alt+Down |
| Next window | Click it, or use the menu | Alt+Tab |
| Close | The cross | Alt+F4 |

Ctrl+Alt+Backspace ends the desktop if it ever stops reacting. The terminal without
windows appears, and `desktop` opens it again.

## Documents

| File | Contents |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | How the system is put together |
| [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md) | Luxe Glass, the look of Luxe OS |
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

The typefaces Inter and Geist are used under the SIL Open Font License. Both licences
are in `assets/fonts/source` and on the disk, next to the fonts in `/system/fonts`.
