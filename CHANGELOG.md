# Changelog

## Unreleased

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
