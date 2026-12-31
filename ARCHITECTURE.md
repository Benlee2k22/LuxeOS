# Architecture

## Start-up

1. The UEFI firmware runs `EFI/BOOT/BOOTX64.EFI`, the chooser. It starts the bootloader
   of one of the two copies of Luxe OS, `luxe/a/boot.efi` or `luxe/b/boot.efi`.
2. The bootloader reads `kernel.elf` from the same folder, checks it and copies each
   section to memory.
3. It builds new page tables, picks the screen mode, finds the ACPI tables and
   ends UEFI Boot Services.
4. It switches to the new page tables and stack and calls the kernel's `_start`.
   The bootloader is never used again.
5. The kernel installs its own segments and fault handlers, removes the
   bootloader's temporary mapping and checks all page permissions.
6. It takes over free memory, starts the heap, the interrupt controllers, the
   timer and the keyboard, and looks for PCI devices. Each step shows on the
   screen when it has finished.
7. It starts its first threads, the disk drivers and the other processors, then
   runs programs from the disk that test multitasking, files and isolation.
8. It opens the terminal and starts the shell, which opens the desktop if
   `/system/start-desktop` exists. Then it sleeps whenever nothing happens.

## Crates

| Folder | Crate | Role |
|---|---|---|
| `bootloader/` | `luxe-boot` | The chooser and the UEFI bootloader |
| `bootloader/protocol/` | `luxe-boot-protocol` | Data passed to the kernel, ELF reader, memory map, choice between the two copies |
| `kernel/` | `luxe-kernel` | The kernel |
| `architecture/acpi/` | `luxe-acpi` | ACPI table reader, no unsafe code |
| `memory/` | `luxe-memory` | Page allocator and heap |
| `drivers/keyboard/` | `luxe-keyboard` | Scan codes to keys, no unsafe code |
| `drivers/mouse/` | `luxe-mouse` | Mouse packets to movements, no unsafe code |
| `architecture/firmware/` | `luxe-firmware` | Batteries and temperatures from the firmware's programs, no unsafe code apart from handing out copies |
| `third-party/acpi/` | `acpi` | The interpreter for these programs, by others. `CHANGES.md` lists what is different |
| `drivers/sound/` | `luxe-sound` | Mixing, WAV files and the way through HD Audio chips, no unsafe code |
| `drivers/usb/` | `luxe-usb` | What USB devices say about themselves, their reports and the language of sticks, no unsafe code |
| `drivers/pci/` | `luxe-pci` | PCI device search and settings, no unsafe code |
| `filesystem/block/` | `luxe-block` | Disk interface, cache and partitions, no unsafe code |
| `filesystem/fat32/` | `luxe-fat32` | FAT32, no unsafe code |
| `networking/protocol/` | `luxe-network-protocol` | Messages between the network service and programs, no unsafe code |
| `networking/stack/` | `luxe-network` | The work of the network service, clock and time zones, no unsafe code |
| `networking/http/` | `luxe-http` | Web addresses, requests and answers, no unsafe code |
| `networking/tls/` | `luxe-tls` | Encrypted connections, no unsafe code |
| `networking/client/` | `luxe-web` | Connections and downloads for programs |
| `packages/format/` | `luxe-package` | Packages, signatures, repositories and what to install, no unsafe code |
| `packages/logic/` | `luxe-package-logic` | Rules of the games and tools in the store, no unsafe code |
| `packages/programs/` | `luxe-package-programs` | The programs in the packages |
| `scheduler/` | `luxe-scheduler` | Decides which thread runs next, no unsafe code |
| `sdk/abi/` | `luxe-abi` | Numbers and rules of the system calls |
| `sdk/` | `luxe-sdk` | What programs are written with |
| `userspace/programs/` | `luxe-programs` | The programs on the disk |
| `userspace/calculator/` | `luxe-calculator` | Calculates lines with decimal numbers, no unsafe code |
| `userspace/pictures/` | `luxe-pictures` | Reads and writes picture files, no unsafe code |
| `userspace/shell/` | `luxe-shell` | Command lines, editing and completion, no unsafe code |
| `terminal/` | `luxe-terminal` | Text screen with colours and scrolling, no unsafe code |
| `graphics/` | `luxe-graphics` | Software drawing, no unsafe code |
| `ui/` | `luxe-ui` | Interface elements, no unsafe code |
| `desktop/protocol/` | `luxe-desktop-protocol` | Messages between the desktop and windows, no unsafe code |
| `desktop/windows/` | `luxe-window-manager` | Places and order of windows, no unsafe code |
| `desktop/client/` | `luxe-window` | Opens a window and runs a program in it, no unsafe code |
| `scripts/xtask/` | `xtask` | Build, run and test tool for the host |

Other folders from the project plan are added when they get real contents.

Packages use `ed25519-dalek`, `sha2` and
`miniz_oxide`. The kernel uses no third-party crates. The bootloader uses `uefi`, `luxe-pictures`
uses `miniz_oxide` and `zune-jpeg`, and the build tool uses `fontdue` and `png`. The
network service uses `smoltcp`, and HTTPS uses `rustls` with `rustls-rustcrypto` and
`webpki-roots`. `scripts/licences.py` collects their licences.

## Virtual memory

| Address | Contents | Access |
|---|---|---|
| `0x1_0000` to `0x7fff_fffe_ffff` | The current program | per section |
| `0xffff_8000_0000_0000` | All physical memory | read, write |
| `0xffff_c000_0000_0000` | Large heap blocks and device registers, 1 GiB | read, write |
| `0xffff_ff00_0000_0000` | Framebuffer, write-combining | read, write |
| `0xffff_ffff_8000_0000` | Kernel image | per section |
| below `0xffff_ffff_f000_0000` | Boot stack, 64 KiB, with an unmapped page below | read, write |

No page is both writable and executable. The kernel checks every entry at
start-up and panics if one is.

## Memory

- **Pages.** One bit per 4 KB page says whether it is in use. That costs 32 KB
  per gigabyte.
- **Heap.** Requests up to 1 KB share a page with others of the same size. Pages
  that become empty go back at once. Larger requests get their own pages, with
  an unmapped page behind them that catches overruns.
- Pages may come from anywhere in memory, so large requests work even when free
  memory is in small pieces.

## Interrupts and time

- Every vector has a handler. Faults in the kernel end in a report. Serious
  faults have their own stack, so a full stack is reported too.
- There is no regular tick. The timer is set for the next thing that has to
  happen, and the processor sleeps until then.
- The keyboard handler only stores the byte. Everything else happens outside
  the handler.

## Threads

- **One queue for all cores.** Each thread has a virtual clock that advances while
  it runs, more slowly for important threads. The thread that is furthest behind
  goes first. Nobody can be shut out completely.
- A time slice lasts 5 ms, but only while other threads are waiting. A thread
  that is alone is never interrupted.
- An idle core sleeps until another core sends it work or one of its own threads
  wants to wake up.
- The scheduler lock stays closed during a switch, so no core can continue a
  thread that another one is still leaving.

## Programs

- A program is an ELF file. Its sections are readable, writable or executable,
  but never writable and executable.
- Each program has its own page tables. The kernel's half is the same in all of
  them and closed to programs.
- Memory is allocated when it is first used, up to 256 MB per program.
- A program enters the kernel with the `syscall` instruction. The kernel copies
  data through its own map after checking that the program owns the address.
- Breaking a rule ends the program, not the system. Its memory goes back, which
  the start-up checks verify to the byte.
- Programs are files in `/system/programs`, and in `/programs` those from the Luxe Store.

## Storage

From bottom to top:

1. **Drivers** (`kernel/src/drivers`) for SATA, virtio, NVMe and USB. A thread that
   waits for a disk sleeps until the disk sends an interrupt. It also looks once
   per millisecond, so a lost interrupt costs time but nothing else.
2. **Cache.** Recently used parts of a disk stay in memory. Writes go to the disk
   at once.
3. **Partitions.** The kernel only ever writes to the partition type made for
   Luxe OS. It never changes disks of other systems.
4. **FAT32.** Changes happen in an order that keeps the disk usable if the power
   fails in between: contents first, then the folder entry that leads to them.
5. **Files** (`kernel/src/files.rs`). `/` is the data partition. `/system` is the
   running copy of Luxe OS on the boot partition, and it is read-only. `/update` is
   the other copy.
6. **System calls.** Programs hold handles. The kernel closes them when the
   program ends, in whatever way.

The filesystem and the cache know nothing about the kernel. The build tool uses
the same code to create disk images, and unit tests run it against a simple model
and `fsck.fat`.

## Interrupts of devices

Modern devices send messages, one kind for each driver. Older chipsets only have a few
wires that devices share, and only a program of the firmware knows who is on which one.
`kernel/src/drivers/lines.rs` avoids that question: it listens to all of them. A wire
that speaks is muted, all drivers with devices on wires look at them, and `rearm` lets
the wire speak again. A wire that nobody can calm is left alone for five seconds.

A network card on such a wire only sends interrupts while it is quiet. While frames are
flowing, looking every 0.3 ms collects them in batches, which costs much less.

## Watchdog

The first start of an update is a trial. During it, the old timer of the mainboard sends
18 signals per second that no code can turn off (NMI). Their handler counts, without any
lock. Once the shell or the desktop runs, it tells the kernel that this version works,
and the signals stop. Otherwise the computer restarts after three minutes, and after two
such tries the chooser goes back to the old version.

## Sound

A program opens a sound and writes frames into it, 48,000 per second. `kernel/src/sound.rs`
adds the sounds of all programs up, a hundred times per second, and writes the sum into
a ring in memory, 60 ms ahead of the card. The card plays the ring in circles. When
nothing plays, card and mixer stop, so silence costs nothing.

The two drivers only know how to play a ring and where the card is in it. For HD Audio,
`luxe-sound` finds the way from a converter through mixers and switches to each socket.

Reading files is the work of programs: `userspace/music` (`luxe-music`) reads WAV and,
with the library `nanomp3`, MP3.

## Size of the screen

Graphics cards of real computers need drivers that Luxe OS does not have. Those that
VirtualBox and QEMU imitate have a few registers for the size
(`kernel/src/drivers/graphics.rs`). The program with the screen may change it: it gives its
picture memory back and gets the new one. The desktop then places and scales everything
again. When it ends, the first size returns for the kernel's own screens.

## Batteries and temperatures

A battery can only be read by running code that the maker of the computer has put into the
firmware (ACPI's AML). Such code can do anything and is often faulty, so the kernel does not
run it. The program `firmware` does, with an interpreter. It asks the kernel for every
access, and the kernel refuses memory in use and the ports of devices that have a driver.

The program first only looks whether there is a battery, a power supply or a temperature
zone. If not, it ends and none of the firmware's code has run. Otherwise it reads them every
15 seconds and hands the result to the kernel, where every program of the system finds it
(`REPORT_POWER`). If it fails, only this display is missing.

Processors also measure their own temperature. The kernel reads it directly, but only if the
computer is certainly not a virtual machine.

## Sleep

`power::sleep` marks all programs as frozen. The scheduler then sets their threads aside
instead of running them, wherever they are, while threads of the kernel go on. The screen
turns black, and since nothing runs, the processors halt. The next key or mouse button puts
the threads back in the queue, and the program with the screen gets the event `Woken` and
draws everything again. The time goes on during sleep, so nothing has to be corrected.

A new version on trial cannot sleep until the desktop has confirmed it, because the watchdog
would take that for hanging.

## USB

1. `kernel/src/drivers/xhci.rs` talks to the controller. It knows rings, slots and
   transfers, and nothing about what is plugged in.
2. `kernel/src/drivers/usb.rs` finds out what a device is. Each controller has two
   threads: one for the ports and hubs, which may have to wait, and one for keyboards
   and mice, which never waits. Reading a stick happens in the thread that needs the
   file.
3. `luxe-usb` reads everything that a device says. A device can be broken or hostile,
   so this part has no unsafe code and is tested on its own.

Keys become the same codes as those of PS/2 keyboards, so the rest of the system sees
no difference. Whoever waits for a device also watches its port, because controllers do
not report transfers to something that was pulled out.

Disks inside of the computer come first. Only without Luxe OS on any of them does the
start-up wait for USB. All other sticks become guests: `/usb` shows the first one with
FAT32, read-only.

## Packages

A package is one file: `LUXEPKG1`, a signature, the length of the description, the
description, and then each file packed with DEFLATE. The description is plain text with
the name, version, needs, rights and news, and the size and SHA-256 of every file. The
Ed25519 signature covers the description, and so everything. An index lists the packages
of a repository with a hash of each description. It is signed too, and its number only
grows, so that nobody can hide an update behind an old list. The keys that count are in
`/system/keys`.

Only the program `luxe` changes what is installed. The Luxe Store starts it and shows
what it says. Each version gets a folder, `/programs/NAME/VERSION`. When all files are
there, one write changes the list of what is installed. The list exists twice, and the
older one is replaced, so there is always a good one, and the other is the way back.

**Rights** (`kernel/src/rights.rs`). What a program may do depends on where its file is:

| From | May |
|---|---|
| `/system/programs` | Everything except changing `/programs` and `/update` |
| `/system/programs/luxe` | That as well |
| `/programs/NAME/VERSION` | Show windows, keep settings in `/settings/programs/NAME`, read `/system` and `/programs`. The network and the files of the person only if its description asks for it and nobody took it away |
| Anywhere else | Show windows, read `/system` and `/programs` |

Installed programs can never read or change other settings, start or stop programs, turn
the computer off or read the kernel log.

**Updates of the system.** The boot partition has two complete copies. An update goes
into the one that rests: files that have not changed are copied, only the others come
from the network. Then a small file says that this copy starts next, with two tries. The
chooser counts them. When the desktop has been open for ten seconds, or the terminal
waits for a command, the new copy counts as good. If that never happens, the old one
starts again, and says so. `luxe undo luxe-os` goes back on purpose.

## Terminal and shell

- **The console** (`kernel/src/console.rs`) keeps the text in memory and has one
  thread that takes keys and draws changed rows, 60 times per second at most. It
  becomes a program with a window in Phase 8.
- **Two modes.** Normally the console offers simple editing and hands programs
  whole lines. The shell asks for every key instead.
- **The shell** is an ordinary program. If it ends, the kernel starts it again.
- **Streams.** Every program has an input, an output and a place for errors. Each
  can be the console, a file or a pipe, and the program does not need to know.
- **Pipes** hold 64 KB. Whoever writes to a full one waits, and whoever writes
  when nobody reads gets an error, so long pipelines end by themselves.
- **Ctrl+C** stops every program in the foreground, except the shell.
- **Turning off.** The kernel ends all programs, flushes the disk, locks it for
  good and then uses the ACPI ports. The "off" value comes from the firmware's
  tables, without an interpreter for the firmware's own programs.

## Network

From bottom to top:

1. **Drivers** in the kernel send and receive Ethernet frames. That is all the kernel
   knows about the network.
2. **The network service** (`networking`) is a normal program, and the only one that has
   the card. It does everything else: ARP, DHCP, DNS, TCP and the time. Whatever
   comes from outside is taken apart here, so a mistake cannot harm the kernel or
   other programs. The kernel starts it, and starts it again if it ends.
3. **Channels.** Every connection of a program is a channel to the service. Both sides
   say how many bytes they can take, so a slow program holds up nobody else.
4. **Encryption** happens in the program that wants it, not in the service. The service
   only sees bytes that nobody can read.

`/settings/network.txt` and `/settings/time-zone.txt` hold the settings.

## Windows

- **One program owns the screen.** The kernel gives it the screen's memory, the
  mouse and the keyboard, and takes them back when it ends. The console waits
  meanwhile. Ctrl+Alt+Backspace always works, because the kernel handles it.
- **The desktop** is that program. It places the windows, draws their frames and
  puts everything together. The kernel knows nothing about windows.
- **Each window is a channel.** The program draws into shared memory and tells the
  desktop which part has changed. The desktop copies that part, so a program that
  hangs or crashes cannot hold up the others.
- **Damage.** Everything that changes adds a rectangle to a list. Only these areas
  are drawn, first in memory and then on the screen.
- **Luxe UI.** A program describes its window as a tree of elements. Luxe UI
  compares the result with the one before and draws the difference.
- **Text and shapes** are outlines that become smooth masks in whole numbers,
  without floating point. Programs read the fonts from `/system/fonts`.

## Desktop

- The desktop program draws wallpaper, icons, taskbar, Start menu and menus itself.
  Only programs have windows of their own.
- **Glass** reads from a blurred copy of the wallpaper, made once and stored at a
  sixteenth of its size. Only panels above windows need a fresh blur.
- **Movements** are one picture of the thing that moves, scaled and faded over the
  rest. Programs do not notice them.
- **Terminal** starts a second shell and connects it with two pipes.
- `/system/apps.txt` lists programs with windows. `/settings/desktop.txt` holds the
  settings, `/settings/recent.txt` the files opened last, and `/Bin` deleted files.
- **The clipboard** belongs to the desktop. Contents travel in shared memory, and only
  the window that gets the keys can read them.
- **Opening files.** A program sends a path, and the desktop starts the program for it.
- **Leaving.** The desktop asks every window to close and waits. A program with
  something to save can ask its question, or say that it stays.
- Notes, Photos and Files draw themselves with `toolkit.rs`. Calculator, Task Manager
  and Settings use Luxe UI. `ui/src/document.rs` holds the text of Notes: lines, undo
  and searching, without anything about windows.
- `/settings/bin.txt` remembers where the files in the bin came from, and
  `/settings/wallpaper.png` is the person's own wallpaper.
- Pictures are PNG files in `assets`. The build tool turns them into QOI files, which
  are easy to read.

## Main decisions

**FAT32 comes first.** UEFI needs it anyway, and other systems can read the
files. A filesystem with permissions can be added next to it, because the layers
above only know files and folders.

**The kernel does not know UEFI.** The bootloader turns everything into
`BootInfo`. A bootloader for ARM64 can fill in the same structure.

**The bootloader sets up paging.** The kernel starts at its final address with
its final permissions and needs no early assembly.

**Text is drawn from prepared bitmaps.** The kernel needs no font parser and no
floating point. The logo is stored the same way. Together they
take about 510 KB of the kernel image. Programs
draw text from font files instead. The bitmaps stay for the start screen, the
terminal and fault reports, which must work without a disk.

**Drawing goes to a back buffer.** Only changed rectangles are copied to the
screen. The desktop works the same way.

**The boot protocol has a version.** Raise `PROTOCOL_VERSION` when `BootInfo`
changes. The kernel refuses to start with a different version.
