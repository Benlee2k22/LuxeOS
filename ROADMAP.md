# Roadmap

A phase is done when its features work in a real boot and the tests pass.

| Phase | Subject | Status |
|---|---|---|
| 1 | Bootable foundation | Done |
| 2 | Kernel and memory | Done |
| 3 | Multitasking | Done |
| 4 | Storage | Done |
| 5 | Command line | Done |
| 6 | Graphics engine | Done |
| 7 | Desktop environment | Done |
| 8 | Native applications | Done |
| 9 | Networking | Done |
| 10 | Package management | Done, waiting for review |
| 11 | Physical hardware | Next |
| 12 | Installer | Planned |
| 13 | Application compatibility | Planned |
| 14 | Optimisation and release | Planned |

## Phase 1: bootable foundation

- [x] Development environment and Cargo workspace
- [x] QEMU with UEFI firmware
- [x] UEFI bootloader that loads the Luxe Kernel
- [x] Kernel keeps running after Boot Services end
- [x] Framebuffer graphics and smooth text
- [x] Serial log
- [x] Panic report on screen and on the serial port
- [x] Start-up screen with real status and system information
- [x] Bootable disk image
- [x] One command to build and start
- [x] Automatic boot tests

## Phase 2: kernel and memory

- [x] Own segments and a separate stack for serious faults
- [x] Reports for every processor exception, including a full kernel stack
- [x] Physical page allocator
- [x] Changeable kernel mappings with guard pages
- [x] Kernel heap that gives unused memory back
- [x] Local APIC and I/O APIC
- [x] Timer without a regular tick, so the processor sleeps between events
- [x] Keyboard input with the United Kingdom layout
- [x] PCI device detection

## Phase 3: multitasking

- [x] Kernel threads and switching between them
- [x] Scheduler with priorities and time slices
- [x] All processor cores in use
- [x] Separate address spaces and user mode
- [x] System calls
- [x] Loading programs, with memory allocated on first use
- [x] Programs with several threads
- [x] A faulty program is stopped without harm to the rest

## Phase 4: storage

- [x] A common interface for disks, with a cache
- [x] Drivers for SATA (AHCI, used by VirtualBox), virtio and NVMe disks
- [x] GPT partitions
- [x] FAT32, reading and writing, with long names
- [x] Virtual filesystem with `/` for files and `/system`, which is read-only
- [x] System calls for files and folders, with handles that close by themselves
- [x] Programs are loaded from files
- [x] Files stay after a restart and after a sudden power cut
- [x] Dates from the computer's clock

## Phase 5: command line

- [x] Terminal with colours, cursor movement and 2,000 lines of scrolling
- [x] Shell with history, completion, editing of long lines and `*` patterns
- [x] Pipes, files as input and output, programs in the background
- [x] Commands for files, folders, programs and hardware
- [x] Ctrl+C stops a program, Ctrl+D ends its input
- [x] Programs can start other programs and wait for them
- [x] Shut down and restart, with all files safe
- [x] Memory for `Vec` and `String` in programs

Tabs and themes are not planned for a certain phase yet.

## Phase 6: graphics engine

- [x] Mouse support: PS/2, and VirtualBox's own mouse (not tested yet)
- [x] Shapes, pictures, shadows and text for programs
- [x] Font rendering at any size from TrueType files
- [x] Shared memory and messages between programs
- [x] Compositor that draws only what has changed
- [x] Window manager: move, resize, hide, close, half and full screen
- [x] The first native interface elements

## Phase 7: desktop environment

- [x] Luxe Glass and a design system for all programs
- [x] Desktop with wallpaper and icons, opened at start-up
- [x] Taskbar with open windows, clock and status
- [x] Start menu with search, recent files, lock and power
- [x] Messages, and settings for look and clock
- [x] Short animations, with a setting that turns them off
- [x] Files, Terminal and Settings, as far as the desktop needs them
- [ ] Pictures from VirtualBox compared with the owner's reference

## Phase 8: native applications

- [x] Files: copy, move, rename, new folders, restore from the bin, a menu for the
      right mouse button
- [x] Notes: a text editor with selection, undo, searching and lines that fit the window
- [x] Photos: shows PNG, JPEG, BMP and QOI pictures, alone or side by side
- [x] Calculator with exact decimal numbers
- [x] Task Manager: programs, processor, memory and disk, and ending programs
- [x] Settings: wallpaper, effects, clock, name, storage and facts about the computer
- [x] A clipboard for texts and files that works between programs
- [x] Pictures of the screen with the Print key
- [x] Dialogs, menus, lists, graphs and scrolling for all programs

The Task Manager does not show the graphics processor, network, temperatures, services
or programs that start by themselves, because Luxe OS has none of these yet or cannot
read them. A disk repair tool moves to Phase 12, and time zones to Phase 9.

## Phase 9: networking

- [x] Drivers for the network cards of virtual machines: virtio, and Intel 8254x as
      in VirtualBox, and 82574L
- [x] A network service outside of the kernel, which starts again if it fails
- [x] Ethernet, ARP, IPv4, ICMP, UDP and TCP, with the library `smoltcp`
- [x] Addresses from the router (DHCP) or chosen by hand, and names (DNS)
- [x] Connections, questions and downloads for programs
- [x] HTTP, and HTTPS with checked certificates
- [x] Commands: network, ping, lookup and download
- [x] Network page in Settings, and the real state in the taskbar and Task Manager
- [x] Time from the internet, and time zones with summer time
- [ ] Tried in VirtualBox on the owner's PC

Wi-Fi and network cards of real computers belong to Phase 11. IPv6 and accepting
connections from outside follow when something needs them.

## Phase 10: package management

- [x] A format for packages, with signatures (Ed25519) and checksums (SHA-256)
- [x] `luxe`: install, remove, update, upgrade, search, list, info, clean, repair, undo
- [x] Packages that need others, and removing those that nobody needs
- [x] Installing from a file, without a network
- [x] Repositories in a folder or on the web, with a signed list that cannot go back
- [x] Changes that happen completely or not at all
- [x] Rules for installed programs, kept by the kernel: network, files, or neither
- [x] Two copies of the system, updates in the one that rests, and the way back
- [x] Updates that only fetch what has changed
- [x] Luxe Store, and a page for updates in Settings
- [x] Automatic updates for those who want them. Off until somebody turns them on
- [x] The first packages
- [ ] Packages on the internet, once the owner agrees
- [x] Tried in VirtualBox on the owner's PC

A lock screen with a password needs accounts, which come with the installer.

## Phase 11: physical hardware

This phase comes in parts, each with its own version.

USB (0.0.11):

- [x] USB 3 controllers, hubs, plugging in and pulling out
- [x] Keyboards, mice and tablets
- [x] Starting from a USB stick
- [x] Reading sticks of other computers
- [ ] Tried in VirtualBox on the owner's PC

Sound (0.0.12):

- [x] Drivers for HD Audio and AC'97
- [x] Mixing, volume, message sounds
- [x] Music, for MP3 and WAV
- [ ] Heard on the owner's PC

Foundation (0.0.12):

- [x] Interrupts over shared lines for old chipsets
- [x] The clock on the mainboard
- [x] A watchdog for new versions that hang

Screen, network and power (0.0.12):

- [x] The size of the screen, in VirtualBox and QEMU
- [x] Network cards of real computers: Intel gigabit
- [x] Realtek, where only the oldest kind could be tried in QEMU
- [x] Batteries and temperatures, with the firmware's own programs in a separate process
- [x] Light sleep: programs stand still, the screen is black, processors halt

Not done, because it needs real computers to work with:

- [ ] Graphics drivers. The screen of a real computer keeps the size from its firmware
- [ ] Deep sleep (S3), where only the memory has power
- [ ] Wi-Fi and Bluetooth

Later phases follow the project brief and get a detailed list when they start.
