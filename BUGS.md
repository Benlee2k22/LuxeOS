# Known problems and limits

## Open

| # | Problem | Plan |
|---|---|---|
| 1 | A CPU exception, such as a bad memory access, resets the machine without a report. Only Rust panics are reported. | Phase 2, first task |
| 2 | Not tested on physical hardware, by design. | Phase 11 |
| 3 | Not tested with QEMU on Windows. `run.cmd` and the Windows paths in `xtask` are written but have not been run. | Next session on Windows |
| 4 | QEMU has only been tested with software emulation, not with KVM or WHPX. | When a machine with either is available |
| 5 | The bootloader refuses firmware that uses 5-level paging. It shows a message. | Phase 2 |
| 6 | Only one processor is used. The others stay where the firmware left them. | Phase 3 |
| 7 | Secure Boot must be off, because the bootloader is not signed. | Phase 12 |
| 8 | The clock measurement waits about 15 ms in a loop. | Phase 2, timer interrupts |
| 9 | Text has no kerning. | Phase 6 |

## Fixed

| Problem | Cause | Fix |
|---|---|---|
| `fsck.fat` reported damaged folders on the boot partition | The `fatfs` library stores long names for `.` and `..`, which the FAT specification does not allow | Replaced it with our own FAT32 writer |
| VirtualBox's firmware crashed with a page fault while our bootloader ran | It treats memory types from 0x8000_0000 as negative numbers and reads outside a table | Kernel memory uses the standard loader data type |
| VirtualBox refused the disk with `VERR_VD_VDI_INVALID_HEADER` | The header holds the sector size twice, and the second copy was missing. QEMU does not check it | Both are written, and a unit test repeats VirtualBox's own checks |
| Platform said "Physical hardware" in VirtualBox | VirtualBox hides itself from the processor's feature list | The maker's name in the ACPI tables is checked as well. Not yet confirmed in VirtualBox |
