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
| 8 | Native applications | Done, waiting for review |
| 9 | Networking | Next |
| 10 | Package management | Planned |
| 11 | Physical hardware | Planned |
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
read them. A disk repair tool moves to Phase 12, and time zones to Phase 9, where the
clock can also be set over the network.

## Phase 9: networking

1. Network cards of QEMU and VirtualBox (virtio, Intel E1000)
2. Ethernet, ARP, IPv4, ICMP and DHCP
3. UDP, DNS and TCP
4. Sockets for programs, with a rule for who may use them
5. Commands: network, ping and download
6. Network page in Settings, and a real status in the taskbar
7. Time over the network, and time zones

Later phases follow the project brief and get a detailed list when they start.
