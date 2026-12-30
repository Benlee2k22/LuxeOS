# Roadmap

A phase is done when its features work in a real boot and the tests pass.

| Phase | Subject | Status |
|---|---|---|
| 1 | Bootable foundation | Done |
| 2 | Kernel and memory | Done |
| 3 | Multitasking | Done, waiting for review |
| 4 | Storage | Next |
| 5 | Command line | Planned |
| 6 | Graphics engine | Planned |
| 7 | Desktop environment | Planned |
| 8 | Native applications | Planned |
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

1. A common interface for block devices
2. Drivers for AHCI (SATA, used by VirtualBox), virtio and NVMe disks
3. A virtual filesystem
4. FAT32, reading and writing
5. System calls for files, and programs loaded from files

Later phases follow the project brief and get a detailed list when they start.
