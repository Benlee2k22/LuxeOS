# Changelog

## 0.0.12 (31 December 2026)

The second part of phase 11: sound, screen sizes, network cards, batteries and sleep.

- Drivers for Intel HD Audio, which nearly every PC has, and for AC'97
- All programs can play at the same time, and one volume counts for all of them
- Volume in the panel above the clock, with the mouse wheel on the speaker in the
  taskbar, with the volume keys, in Settings and with the command `volume`
- Music plays MP3 and WAV files, one after the other
- The command `play` plays a file or a tone
- A soft sound for new messages, which can be turned off
- Chipsets without messages, such as the one of VirtualBox, now send interrupts for
  disks, network cards and USB over shared lines. Nothing has to be asked again and again
- A new version of Luxe OS that hangs is restarted by a watchdog, and the old version
  comes back without anybody's help
- The time from the internet also sets the clock on the mainboard, and the command
  `date 2027-01-31 18:30` sets both by hand
- Settings, Look changes the size of the screen, up to 3840 × 2160, in virtual machines
- Drivers for Intel's gigabit cards (82576, I350, I210, I211) and for Realtek cards
- Laptops: the taskbar shows the battery, and a message comes at 10%. Task Manager and
  the command `battery` show temperatures
- Sleep, in the menu of the power button and as the command `sleep`. A key or a mouse
  button wakes the computer

## 0.0.11 (31 December 2026)

The first part of phase 11: USB.

- A driver for USB 3 controllers (xHCI), which also handle all older devices
- USB keyboards, mice and tablets, also behind hubs, and next to PS/2 ones
- Everything can be plugged in and pulled out at any time
- Luxe OS starts from a USB stick and keeps its files there
- Sticks of other computers show up in Files under "USB stick", and in the terminal
  as `/usb`. Luxe OS only reads them and never writes to them
- Fixed: a virtual machine that stood still for a moment during the start could keep
  Luxe OS from starting
- Fixed: the check for lost memory at the start could fail when a device was found at
  the same moment

## 0.0.10 (31 December 2026)

- Luxe Store: find, install, open, update and remove programs
- The command `luxe` does the same in the terminal
- Packages are signed. What nobody trusted has signed, or what arrives damaged, is
  not installed
- Installing happens completely or not at all, also in a power cut, and `luxe undo`
  goes back
- Installed programs may only do what they ask for and you allow: the network, your
  files, or neither
- The first packages: Mines, Letters, Clock, Read page and a list of English words
- Luxe OS updates itself into a second copy. If the new version does not start, the old
  one does. You can also go back by hand
- Updates only fetch files that have changed
- Settings decides whether Luxe OS looks for updates on its own. It never restarts
- The list of all programs in the Start menu scrolls
- Fixed: space that a power cut had left marked as used on the boot partition is freed
  before every update of the system

## 0.0.9 (31 December 2026)

- Network: drivers for virtio and Intel cards, addresses from the router, names, TCP
- Downloads over HTTP and HTTPS, with checked certificates
- Commands: network, ping, lookup and download
- The network runs as a program of its own. If it fails, it starts again
- Settings has a network page, for addresses and name servers by hand
- Time from the internet, with 28 time zones and summer time
- Taskbar, status and Task Manager show the real network
- The kernel gives programs random numbers from the processor
- The machine for VirtualBox has a network adapter


## 0.0.8 (31 December 2026)

- Notes, a text editor with undo, searching and a question before text is lost
- Photos, for PNG, JPEG, BMP and QOI pictures, with zoom and your own wallpaper
- Calculator with exact decimal numbers, brackets, roots and percentages
- Task Manager with programs, graphs and facts about the computer
- Files copies, moves, renames, creates folders and restores from the bin. Large
  copies show their progress and can be stopped
- Settings has pages, with wallpaper, storage and facts about the computer
- Clipboard for texts and files, and selection in every text field
- The Print key saves a picture of the screen
- Leaving the desktop or shutting down closes programs first, so that they can ask
- The taskbar shows chosen programs and those that are open
- Luxe UI has lists, large keys, graphs and scrolling. Programs that draw themselves
  share menus, dialogs and buttons
- The kernel reports how busy processors, memory and disks are

## 0.0.7 (31 December 2026)

- Luxe Glass: transparent, blurred surfaces with light on their edges
- Desktop with wallpaper, icons that can be moved, and a large clock
- Floating taskbar with programs, open windows, tooltips, clock and status
- Start menu with search, all programs, recent files, lock and power
- Status panel with messages, for example when a program has crashed
- Programs: Files, Terminal and Settings
- Windows and menus appear and disappear smoothly
- Three levels of visual quality
- New typeface Inter, with kerning
- The desktop opens when the computer starts
- Programs may use 256 MB of memory instead of 64 MB, and can wait for pipes and
  other programs together with everything else
- Disks that cannot send interrupts, as in VirtualBox, are asked much more often
- Fixed: memory of a program could stay in use for good if it ended very quickly
- Fixed: the title bar of a window could leave the screen while resizing

## 0.0.6 (31 December 2026)

- Mouse support, also for the wheel in the terminal
- The `desktop` command opens windows that can be moved, resized, hidden, closed
  and placed on half of the screen or all of it
- Compositor that draws only what has changed
- Own font reader and shape drawing, sharp at every size
- Luxe UI, the first interface elements: buttons, switches, sliders, text fields,
  choices and progress bars, all usable with the keyboard
- Programs with windows: Controls and Sketch
- 9 more system calls, for shared memory, messages between programs and the screen
- Ctrl+Alt+Backspace ends a program that keeps the screen

## 0.0.5 (30 December 2026)

- Terminal and shell replace the list of programs
- History, completion with Tab, pipes, files as input and output, and programs in
  the background
- Commands: copy, count, date, devices, echo, find, go, help, history, log, move,
  programs, restart, search, shutdown, stop and system
- list, show, write and delete can do more
- Shut down and restart through ACPI
- Programs can start others, wait for them and connect them with pipes
- The software kit has a heap, streams and functions for other programs
- `rename` is now part of `move`, and `clock` became `date`

## 0.0.4 (30 December 2026)

- Files and folders that stay after a restart
- Disk drivers for SATA, virtio and NVMe
- Own FAT32 filesystem with long names, and a disk cache
- 11 more system calls, for files and for the text behind a command
- Programs: list, show, write, delete, folder and rename
- Programs are loaded from files instead of an archive
- The disk has a second partition of 512 MB for files. Updating the VirtualBox
  disk keeps its contents
- Start-up checks for the disk and for files

IDE disks no longer work, because the kernel now needs a driver for the disk it
starts from. The settings for VirtualBox use SATA.

## 0.0.3 (30 December 2026)

- Programs run in user mode, each with its own memory
- Scheduler with priorities, on all processor cores
- 11 system calls and a software kit for writing programs in Rust
- Programs: clock, primes, crash and check
- Commands to start and stop programs
- Start-up checks for multitasking and isolation

## 0.0.2 (30 December 2026)

- Processor faults are reported on the screen and in the log
- Page allocator, kernel heap and guard pages
- Interrupts through the APIC
- Timer without a regular tick, and a processor that sleeps when idle
- Keyboard input, United Kingdom layout
- PCI device detection
- Live memory use, processor use and running time on the start screen

- The official Luxe OS logo replaces the placeholder
- Runs in VirtualBox 7.2
- Recognises VirtualBox as a virtual machine
- `cargo xtask virtualbox` creates a disk and machine for VirtualBox

## 0.0.1 (30 December 2026)

First bootable version.

- UEFI bootloader that checks and loads the kernel
- Luxe Kernel at a fixed high address with strict memory permissions
- Start-up screen with logo, live status and detected system information
- Smooth text, with double-size drawing on high-resolution screens
- Serial log and panic report
- Detection of processor, memory, ACPI processors, firmware and hypervisor
- `cargo xtask` tool: disk image, QEMU, boot tests and fonts
