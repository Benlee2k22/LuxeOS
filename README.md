# Luxe OS

More performance. Less noise.

Luxe OS is a new operating system written in Rust, with its own kernel. It is
not based on Linux, Windows or any other system.

![Notes, Task Manager and Calculator on the Luxe OS desktop, in QEMU](docs/screenshots/phase-8-programs.png)

**Version 0.0.12 has sound**, changes the size of the screen, shows the battery of a laptop and can sleep. Music plays MP3 and WAV files. USB keyboards, mice and
sticks work, behind hubs as well, and can be plugged in at any time. Luxe OS itself starts from a stick. Programs from the store only
do what you allow, and every change can be taken back. The desktop has Files, Notes, Photos, Calculator, Task Manager,
Settings, Terminal and Sketch. There is no web browser yet.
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

![The Luxe Store with four programs, in QEMU](docs/screenshots/phase-10-store.png)

- **Start menu:** click the logo, or press F10 or the logo key. Type to search
  programs and files.
- **Icons:** drag them to another place, double-click to open, right-click for more.
- **Files** copies, moves, renames and deletes. The bin gives things back.
- **USB sticks** of other computers show up in Files. Luxe OS reads them (FAT32) and never
  writes to them.
- **Notes** writes texts. It asks before something is lost.
- **Photos** shows PNG, JPEG, BMP and QOI pictures, and can make one your wallpaper.
- **Music** plays the MP3 and WAV files in the folder Music.
- **Calculator** works out a whole line, such as `2 × (3 + 4.5)`.
- **Task Manager** shows what uses the processor, memory and disk, and ends programs.
- **Settings** has the wallpaper, the size of the screen (in virtual machines), three levels of visual quality, animations, the
  clock, the network, your name and storage.
- **Luxe Store** installs, updates and removes programs. It starts with Mines, Letters,
  Clock and Read page, which are on the disk, so they need no network.
- **The clipboard** takes texts and files from one program to another.
- **The Print key** saves a picture of the screen in Pictures.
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
| `network` | Shows address, router and name servers |
| `ping example.com`, `lookup example.com` | Test the connection |
| `download example.com/picture.png` | Saves a file from the web |
| `luxe install mines`, `luxe remove mines` | Install and remove programs. `luxe` alone shows the rest |
| `battery` | Shows batteries and temperatures |
| `play song.mp3`, `volume 50` | Plays a file, and sets the volume |
| `date 2027-01-31 18:30` | Sets the clock. `date` alone shows it |
| `sleep`, `restart`, `shutdown` | Do that. A key wakes the computer |
| `primes &` | Counts primes on every core, in the background |
| `crash 0` to `crash 12` | Break a rule on purpose and get stopped |

`list | search note > found.txt` combines programs and saves the result. `"` keeps
names with spaces together. Tab completes names, the arrow keys bring back earlier
commands, Ctrl+C stops a command and Page Up scrolls.

The shell keeps earlier commands in `/settings/history.txt`, on this disk only. A
line that starts with a space is not kept, and `history clear` forgets all.

### Programs and updates

Every package is signed, and Luxe OS refuses all others. The store shows what a program may
do before you install it, and you can take rights away later. `luxe undo` goes back to how
it was before the last change.

A new version of Luxe OS goes into a second copy next to the running one and starts the
next time you start the computer. Luxe OS never restarts by itself. If the new version does
not start, the old one comes back after two tries. Settings, Updates decides whether Luxe
OS looks for updates on its own, which it does not at first.

There are no packages on the internet yet.

### Sound in VirtualBox

Choose the machine while it is off, then Settings, Audio. Turn on "Enable Audio" and
"Enable Audio Output". Luxe OS knows both "ICH AC97" and "Intel HD Audio", which
have only been tried in QEMU so far.

### The network

VirtualBox: choose the machine, then Settings, Network, and turn on the first adapter
with "NAT". New machines from `cargo xtask virtualbox` have it on.

Luxe OS connects to nothing by itself, except to ask `time.cloudflare.com` for the time
twice a day. Settings, Clock turns that off. The Luxe Store asks GitHub for new packages
when you open it, and tells it nothing about you or your computer. Nobody can connect to Luxe OS from
outside.

`download` uses HTTPS unless you write `http://`, and refuses servers that cannot prove
who they are. To trust more certificates, put them into `/settings/certificates`.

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

### In programs

| Action | Keyboard |
|---|---|
| Copy, cut, paste | Ctrl+C, Ctrl+X, Ctrl+V |
| Take back, do again | Ctrl+Z, Ctrl+Y |
| Select all | Ctrl+A |
| Save, find (Notes) | Ctrl+S, Ctrl+F |
| Rename, new folder (Files) | F2, Ctrl+N |
| Picture of the screen | Print |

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

Some parts are libraries of others, above all `smoltcp` for TCP/IP, `rustls` and the
RustCrypto project for encryption and signatures, Mozilla's list of trusted authorities, and
`miniz_oxide` and `zune-jpeg` for pictures. All licences are in
`assets/libraries-LICENSE.txt` and on the disk.
