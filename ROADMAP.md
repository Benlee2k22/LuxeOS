# Roadmap

A phase is done when its features work in a real boot and the tests pass.

| Phase | Subject | Status |
|---|---|---|
| 1 | Bootable foundation | Done |
| 2 | Kernel and memory | Done, waiting for review |
| 3 | Multitasking | Next |
| 4 | Storage | Planned |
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

In this order:

1. Kernel threads and switching between them
2. Scheduler with priorities and time slices
3. Starting the other processors
4. Separate address spaces and user mode
5. System calls
6. Loading programs
7. Stopping a faulty program without stopping the system

Later phases follow the project brief and get a detailed list when they start.
