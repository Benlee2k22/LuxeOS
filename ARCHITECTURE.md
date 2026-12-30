# Architecture

## Start-up

1. The UEFI firmware runs `EFI/BOOT/BOOTX64.EFI`, our bootloader.
2. The bootloader reads `LUXE/KERNEL.ELF`, checks it and copies each section to
   memory.
3. It builds new page tables, picks the screen mode, finds the ACPI tables and
   ends UEFI Boot Services.
4. It switches to the new page tables and stack and calls the kernel's `_start`.
   The bootloader is never used again.
5. The kernel removes the bootloader's temporary mapping, checks all page
   permissions, reads the memory map, processor and ACPI tables, and measures
   its clock. Each step shows on the screen when it has finished.
6. The kernel halts the processor. Nothing polls.

## Crates

| Folder | Crate | Role |
|---|---|---|
| `bootloader/` | `luxe-boot` | UEFI bootloader |
| `bootloader/protocol/` | `luxe-boot-protocol` | Data passed to the kernel, ELF reader, memory map |
| `kernel/` | `luxe-kernel` | The kernel |
| `architecture/acpi/` | `luxe-acpi` | ACPI table reader, no unsafe code |
| `graphics/` | `luxe-graphics` | Software drawing, no unsafe code |
| `scripts/xtask/` | `xtask` | Build, run and test tool for the host |

Other folders from the project plan are added when they get real contents.

The kernel uses no third-party crates. The bootloader uses `uefi`, and the build
tool uses `fontdue` and `png`.

## Virtual memory

| Address | Contents | Access |
|---|---|---|
| `0x0` to `0x7fff_ffff_ffff` | Empty. Will hold user programs | none |
| `0xffff_8000_0000_0000` | All physical memory | read, write |
| `0xffff_ff00_0000_0000` | Framebuffer, write-combining | read, write |
| `0xffff_ffff_8000_0000` | Kernel image | per section |
| below `0xffff_ffff_f000_0000` | Boot stack, 64 KiB, with an unmapped page below | read, write |

No page is both writable and executable. The kernel checks every entry at
start-up and panics if one is.

## Main decisions

**The kernel does not know UEFI.** The bootloader turns everything into
`BootInfo`. A bootloader for ARM64 can fill in the same structure.

**The bootloader sets up paging.** The kernel starts at its final address with
its final permissions and needs no early assembly.

**Text is drawn from prepared bitmaps.** The kernel needs no font parser and no
floating point. The logo is stored the same way. Together they
take about 510 KB of the kernel image. This moves out of
the kernel once user programs can draw.

**Drawing goes to a back buffer.** Only changed rectangles are copied to the
screen. The later compositor will work the same way.

**The boot protocol has a version.** Raise `PROTOCOL_VERSION` when `BootInfo`
changes. The kernel refuses to start with a different version.
