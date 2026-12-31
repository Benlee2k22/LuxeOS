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
| 7 | Desktop environment | Done, waiting for review |
| 8 | Native applications | Next |
| 9 | Networking | Planned |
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

Tabs and themes follow with the windows of Phase 8.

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

1. Notes, with selection and clipboard
2. Photos
3. Calculator
4. Files: copy, rename and restore from the bin
5. Task manager and disk utility
6. Dropdown lists, dialogs and scrolling in Luxe UI
7. More settings: wallpaper, time zone, screen

Later phases follow the project brief and get a detailed list when they start.
