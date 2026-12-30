# Architecture

## Start-up

1. The UEFI firmware runs `EFI/BOOT/BOOTX64.EFI`, our bootloader.
2. The bootloader reads `LUXE/KERNEL.ELF`, checks it and copies each section to
   memory.
3. It builds new page tables, picks the screen mode, finds the ACPI tables and
   ends UEFI Boot Services.
4. It switches to the new page tables and stack and calls the kernel's `_start`.
   The bootloader is never used again.
5. The kernel installs its own segments and fault handlers, removes the
   bootloader's temporary mapping and checks all page permissions.
6. It takes over free memory, starts the heap, the interrupt controllers, the
   timer and the keyboard, and looks for PCI devices. Each step shows on the
   screen when it has finished.
7. It starts its first threads and the other processors, then runs programs that
   test multitasking and isolation.
8. It shows the list of programs, takes commands and sleeps in between.

## Crates

| Folder | Crate | Role |
|---|---|---|
| `bootloader/` | `luxe-boot` | UEFI bootloader |
| `bootloader/protocol/` | `luxe-boot-protocol` | Data passed to the kernel, ELF reader, memory map |
| `kernel/` | `luxe-kernel` | The kernel |
| `architecture/acpi/` | `luxe-acpi` | ACPI table reader, no unsafe code |
| `memory/` | `luxe-memory` | Page allocator and heap |
| `drivers/keyboard/` | `luxe-keyboard` | Scan codes to keys, no unsafe code |
| `drivers/pci/` | `luxe-pci` | PCI device search, no unsafe code |
| `scheduler/` | `luxe-scheduler` | Decides which thread runs next, no unsafe code |
| `sdk/abi/` | `luxe-abi` | Numbers and rules of the system calls |
| `sdk/` | `luxe-sdk` | What programs are written with |
| `userspace/programs/` | `luxe-programs` | The programs on the disk |
| `graphics/` | `luxe-graphics` | Software drawing, no unsafe code |
| `scripts/xtask/` | `xtask` | Build, run and test tool for the host |

Other folders from the project plan are added when they get real contents.

The kernel uses no third-party crates. The bootloader uses `uefi`, and the build
tool uses `fontdue` and `png`.

## Virtual memory

| Address | Contents | Access |
|---|---|---|
| `0x1_0000` to `0x7fff_fffe_ffff` | The current program | per section |
| `0xffff_8000_0000_0000` | All physical memory | read, write |
| `0xffff_c000_0000_0000` | Large heap blocks and device registers, 1 GiB | read, write |
| `0xffff_ff00_0000_0000` | Framebuffer, write-combining | read, write |
| `0xffff_ffff_8000_0000` | Kernel image | per section |
| below `0xffff_ffff_f000_0000` | Boot stack, 64 KiB, with an unmapped page below | read, write |

No page is both writable and executable. The kernel checks every entry at
start-up and panics if one is.

## Memory

- **Pages.** One bit per 4 KB page says whether it is in use. That costs 32 KB
  per gigabyte.
- **Heap.** Requests up to 1 KB share a page with others of the same size. Pages
  that become empty go back at once. Larger requests get their own pages, with
  an unmapped page behind them that catches overruns.
- Pages may come from anywhere in memory, so large requests work even when free
  memory is in small pieces.

## Interrupts and time

- Every vector has a handler. Faults in the kernel end in a report. Serious
  faults have their own stack, so a full stack is reported too.
- There is no regular tick. The timer is set for the next thing that has to
  happen, and the processor sleeps until then.
- The keyboard handler only stores the byte. Everything else happens outside
  the handler.

## Threads

- **One queue for all cores.** Each thread has a virtual clock that advances while
  it runs, more slowly for important threads. The thread that is furthest behind
  goes first. Nobody can be shut out completely.
- A time slice lasts 5 ms, but only while other threads are waiting. A thread
  that is alone is never interrupted.
- An idle core sleeps until another core sends it work or one of its own threads
  wants to wake up.
- The scheduler lock stays closed during a switch, so no core can continue a
  thread that another one is still leaving.

## Programs

- A program is an ELF file. Its sections are readable, writable or executable,
  but never writable and executable.
- Each program has its own page tables. The kernel's half is the same in all of
  them and closed to programs.
- Memory is allocated when it is first used, up to 64 MB per program.
- A program enters the kernel with the `syscall` instruction. The kernel copies
  data through its own map after checking that the program owns the address.
- Breaking a rule ends the program, not the system. Its memory goes back, which
  the start-up checks verify to the byte.
- For now the bootloader loads all programs in one archive. From Phase 4 on they
  are files.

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
