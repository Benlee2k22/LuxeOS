# Roadmap

A phase is done when its features work in a real boot and the tests pass.

| Phase | Subject | Status |
|---|---|---|
| 1 | Bootable foundation | Done, waiting for review |
| 2 | Kernel and memory | Next |
| 3 | Multitasking | Planned |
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

In this order, because each step needs the one before:

1. Own GDT and TSS, then an IDT with handlers for every CPU exception
2. Physical page allocator
3. Virtual memory manager with changeable mappings
4. Kernel heap
5. APIC and a timer interrupt
6. Keyboard input
7. PCI device detection

Later phases follow the project brief and get a detailed list when they start.
