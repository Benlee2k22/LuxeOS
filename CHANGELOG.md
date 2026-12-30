# Changelog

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
