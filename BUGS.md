# Known problems and limits

## Open

| # | Problem | Plan |
|---|---|---|
| 1 | Only PS/2 keyboards and mice work. Virtual machines and most laptops have them, but USB ones do not work. | Phase 11 |
| 2 | Not tested on physical hardware, by design. | Phase 11 |
| 3 | Not tested with QEMU on Windows. `run.cmd` and the Windows paths in `xtask` are written but have not been run. | Next session on Windows |
| 4 | QEMU has only been tested with software emulation, not with KVM or WHPX. | When a machine with either is available |
| 5 | The bootloader refuses firmware that uses 5-level paging. It shows a message. | Phase 11 |
| 6 | Programs cannot use AVX instructions. The kernel only saves the older SSE registers. | Phase 13 |
| 7 | Secure Boot must be off, because the bootloader is not signed. | Phase 12 |
| 8 | No protection yet against processor flaws such as Meltdown and Spectre. Do not run programs you do not trust. | Phase 14, security review |
| 10 | Blocks above one page can use 1 GB of kernel addresses at most. | Phase 14, if it ever matters |
| 11 | All cores share one queue of threads and one lock. That is fine for some 16 cores, but not for very many. | Phase 14 |
| 12 | Freeing kernel stacks and program memory interrupts all cores. With more virtual cores than real ones, this gets slow. | Phase 14 |
| 13 | A power cut while files change can leave some disk space marked as used. No file is harmed. There is no repair tool yet that frees it. | Phase 8, disk utility |
| 14 | Only SATA, virtio and NVMe disks with sectors of 512 bytes work. No IDE, USB or CD drives. | Phase 11 |
| 15 | Each disk handles one request at a time. | Phase 14 |
| 16 | FAT32 has no permissions, so every program can change every file outside `/system`. Files are limited to 4 GB. | Own filesystem or permissions, to be decided with Phase 10 |
| 17 | Dates use the computer's clock as it is, without time zones. | Phase 8, settings |
| 18 | Combined characters, emoji and scripts such as Arabic or Chinese are not shown. The fonts have Latin letters. | Phase 8, with more fonts |
| 19 | When a program in the background writes while a command of several rows is being typed, the first rows of that command stay on the screen. | Phase 8, terminal app |
| 20 | `search`, `count` and `write` read their whole input into memory, so 64 MB is the limit. | When it matters |
| 21 | The driver for VirtualBox's own mouse has never run, because QEMU has no such device. If the device is missing or refuses, the PS/2 mouse is used, and VirtualBox captures the mouse after a click. | The owner's next test |
| 22 | Pictures are not in step with the screen's refresh, so fast movements can tear. UEFI screens offer no signal for it. | Phase 11, graphics drivers |
| 23 | Everything is drawn by the processor. There is no graphics acceleration. | Phase 11 |
| 33 | In VirtualBox, disks send no interrupts, because the PIIX3 chipset has no messages (MSI). The kernel looks every 60 µs instead. | Phase 11, interrupts over the I/O APIC |
| 27 | The wallpaper comes from the owner's reference picture (1672 × 941), with everything on it removed. It is a little soft on large screens. The original artwork would be better. | When the owner has it |
| 28 | The lock screen has no password, because there are no accounts. | Phase 10 |
| 29 | Files cannot copy, rename or restore from the bin. The terminal can. | Phase 8 |
| 30 | Lines in the terminal window are always 88 characters long. | Phase 8 |
| 31 | The logo key belongs to the host in most virtual machines. F10 and Ctrl+Escape open the Start menu as well. | None needed |
| 32 | 3840 × 2160 is not tested, because the test machine offers no such mode. | When a machine does |
| 24 | A desktop fits one screen, and its size cannot change while Luxe OS runs. | Phase 11 |
| 25 | Text fields have no selection and no clipboard. | Phase 8 |
| 26 | Any program can offer the service "desktop" while no desktop is running. | Phase 10, permissions |

## Fixed

| Problem | Cause | Fix |
|---|---|---|
| Memory of a program stayed in use for good, very rarely (found when a test machine stood still for a moment) | A thread could end before it was added to the list of its program. The list then kept both alive | The list does not own threads any more. 50 of 50 starts with forced pauses are clean, before it was about 3 in 4 |
| The title bar of a window could end up below the screen (found by a unit test) | Changing the size at the top had no limit downwards | It has one now |
| A program could still draw after giving the screen back (found by review) | The memory of the screen stayed mapped until the program ended | It is taken away together with the right to use it, and a boot test tries it |
| Dragging a window out of the screen ended the desktop | Shapes completely outside of a picture gave an impossible range | They count as empty, and a unit test repeats it |
| Writing 300 KB took 34 ms in QEMU | The table of used space was written four times per 4 KB | The table is changed in memory and written once per sector: 3 to 7 ms |
| About 1 in 5 starts failed with 8 or more cores (found by booting 100 times) | A core counted as running before it had joined the scheduler | It counts afterwards |
| Rare reset while a core started | It waited for a lock before its own data was set up | It takes no lock until then |
| Crash report stopped in the middle | Another core was stopped while it held the lock of the log | The report waits until the others have stopped |
| Shift would have stayed on after the left Shift key was released (found by a unit test) | Its release code is also the keyboard's "ready" message, which was ignored | The code now counts as a key |
| Processor faults reset the machine without a report | There were no exception handlers | Phase 2 added them |
| `fsck.fat` reported damaged folders on the boot partition | The `fatfs` library stores long names for `.` and `..`, which the FAT specification does not allow | Replaced it with our own FAT32 writer |
| VirtualBox's firmware crashed with a page fault while our bootloader ran | It treats memory types from 0x8000_0000 as negative numbers and reads outside a table | Kernel memory uses the standard loader data type |
| VirtualBox refused the disk with `VERR_VD_VDI_INVALID_HEADER` | The header holds the sector size twice, and the second copy was missing. QEMU does not check it | Both are written, and a unit test repeats VirtualBox's own checks |
| Platform said "Physical hardware" in VirtualBox | VirtualBox hides itself from the processor's feature list | The maker's name in the ACPI tables is checked as well. |
