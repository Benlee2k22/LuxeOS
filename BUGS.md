# Known problems and limits

## Open

| # | Problem | Plan |
|---|---|---|
| 1 | USB needs a USB 3 controller (xHCI). Those for USB 1 and 2 alone (UHCI, OHCI, EHCI) have no driver. PCs since about 2013 have the right one. In VirtualBox, it has to be chosen in the USB settings of the machine. | When somebody needs an older one |
| 2 | Not tested on physical hardware, by design. The USB driver has only met the two controllers of QEMU, and neither real devices nor VirtualBox. | When the owner decides to |
| 3 | Not tested with QEMU on Windows. `run.cmd` and the Windows paths in `xtask` are written but have not been run. | Next session on Windows |
| 4 | QEMU has only been tested with software emulation, not with KVM or WHPX. | When a machine with either is available |
| 5 | The bootloader refuses firmware that uses 5-level paging. It shows a message. | Phase 11 |
| 6 | Programs cannot use AVX instructions. The kernel only saves the older SSE registers. | Phase 13 |
| 7 | Secure Boot must be off, because the bootloader is not signed. | Phase 12 |
| 8 | No protection yet against processor flaws such as Meltdown and Spectre. Do not run programs you do not trust. | Phase 14, security review |
| 10 | Blocks above one page can use 1 GB of kernel addresses at most. | Phase 14, if it ever matters |
| 11 | All cores share one queue of threads and one lock. That is fine for some 16 cores, but not for very many. | Phase 14 |
| 12 | Freeing kernel stacks and program memory interrupts all cores. With more virtual cores than real ones, this gets slow. | Phase 14 |
| 13 | A power cut while files change can leave some disk space marked as used. No file is harmed. On the boot partition, the next update of the system frees it. For your files, nothing does yet. | Phase 12, with the disk tools of the installer |
| 14 | Only SATA, virtio, NVMe and USB disks with sectors of 512 bytes work. No IDE or CD drives. | Later |
| 15 | Each disk handles one request at a time. | Phase 14 |
| 16 | FAT32 has no permissions. The kernel keeps installed programs away from files that they may not use, but programs of the system may still change every file outside of `/system` and `/programs`. Files are limited to 4 GB. | Own filesystem, to be decided with Phase 12 |
| 18 | Combined characters, emoji and scripts such as Arabic or Chinese are not shown. The fonts have Latin letters. | When the fonts exist |
| 19 | When a program in the background writes while a command of several rows is being typed, the first rows of that command stay on the screen. | Later, terminal |
| 20 | `search`, `count` and `write` read their whole input into memory, so 64 MB is the limit. | When it matters |
| 22 | Pictures are not in step with the screen's refresh, so fast movements can tear. UEFI screens offer no signal for it. | With graphics drivers for real computers |
| 23 | Everything is drawn by the processor. There is no graphics acceleration. | With graphics drivers for real computers |
| 27 | The wallpaper comes from the owner's reference picture (1672 × 941), with everything on it removed. It is a little soft on large screens. The original artwork would be better. | When the owner has it |
| 28 | The lock screen has no password, because there are no accounts. | Phase 12, the installer creates the first one |
| 30 | Lines in the terminal window are always 88 characters long. | Later, terminal |
| 31 | The logo key belongs to the host in most virtual machines. F10 and Ctrl+Escape open the Start menu as well. | None needed |
| 26 | Programs of the system can take over the network card, set the clock or offer the services "desktop" and "network". Installed programs cannot. | None needed as long as only the system comes with such programs |
| 34 | Files can choose only one thing at a time. | Later |
| 35 | Notes opens texts up to 2 MB, and only UTF-8. | When it matters |
| 36 | Photos needs about four bytes of memory for every pixel, and a program may use 256 MB. Pictures above 24 million pixels are refused. Of animated pictures, only the first one shows. | When it matters |
| 37 | The Task Manager cannot show the graphics processor or services, and cannot change priorities. | With the parts it depends on |
| 38 | Ending a program in the Task Manager does not ask that program. What it has not saved is lost. The Task Manager says so first. | None needed |
| 41 | There is no IPv6. | When it matters |
| 42 | Programs cannot accept connections, neither from outside nor from this computer. Luxe OS does not answer to ping. | When something needs it. It also needs rules for who may do that |
| 43 | The calculations for HTTPS come from `rustls-rustcrypto`, which is a preview version. Nobody has audited it as a whole. Withdrawn certificates are not recognised. | Before release: use the audited `ring`, once it supports a target without floating point |
| 44 | Some of these libraries use code that a future version of Rust will refuse. Cargo says so at every build. | New versions of the libraries |
| 45 | HTTPS needs a processor with random numbers (RDRAND, since about 2012). Without it, only HTTP works. | None planned |
| 47 | A download, a package or an update cannot go on in the middle after it was interrupted. It starts again. | Later |
| 48 | There are no packages on the internet yet, only those on the disk. The default address answers with "no packages at this address yet". | When the owner publishes them |
| 49 | An installed program can open a window under the name and icon of another program. | Phase 14, security review |
| 50 | An installed program can ask the desktop to open a file or a program of the system for the person. It does not see the contents. | Phase 14, security review |
| 51 | A right that is taken away counts from the next start of the program. | None needed |
| 52 | Updates have no fixed time of day. The automatic look comes 90 seconds after the desktop opens and then once a day. | Later |
| 53 | An update cannot replace the small program that chooses between the two copies of the system. | Phase 12 |
| 55 | Packages are not split by processor, because there is only one kind so far. | With ARM64 |
| 56 | Files on sticks of other computers can be read and not changed, and only on FAT32. exFAT and NTFS, which many large sticks have, do not work. | Later, writing needs a safe way to pull a stick out |
| 57 | Only the first stick shows its files. A second one shows up when it is plugged in again after the first is gone. | Later |
| 58 | If a computer has Luxe OS on its disk and on a stick, the files of the disk are used, even after starting from the stick. | Phase 12, the installer |
| 59 | Keys for volume and other extras of USB keyboards do nothing, and the lights for Caps Lock stay dark. | Later |
| 65 | Shared interrupt lines have been tried in QEMU with both chipsets, and not yet in VirtualBox. Until the first such interrupt has come, the drivers look as often as before. | The owner's next test |
| 66 | The clock on the mainboard is kept in local time, as Windows does it. Other systems on the same computer may expect universal time. | A setting, when somebody needs it |
| 67 | After an update, a new version has three minutes to start before the watchdog restarts the computer. This only concerns the first start. | None needed |
| 61 | Sound goes to all sockets at once. Plugging in headphones does not silence the speakers. | Later |
| 62 | Sound has only been tried with the cards of QEMU. Real HD Audio chips differ from each other more than any other hardware here. | When the owner decides to test on real hardware |
| 63 | Nothing can record sound yet. | Later |
| 64 | Music knows MP3 and WAV. It reads a whole song into memory, 160 MB at most. | Later, FLAC and Ogg |
| 60 | No USB sound, cameras, game controllers, Bluetooth or Wi-Fi. | Later parts of phase 11 |
| 68 | The size of the screen only changes with the graphics of VirtualBox ("VBoxVGA") and QEMU. Real computers keep the size from their firmware. The size does not follow the window of VirtualBox by itself. | Graphics drivers |
| 69 | The driver for Realtek cards has only run with the RTL8139C+ of QEMU. The cards that most mainboards have (RTL8111, RTL8168, RTL8136) use the same lists in memory, but nobody has tried one. The log says so. Of the Intel cards, only the 82576 has run. | When the owner decides to test on real hardware |
| 70 | Batteries have only been read from imitated firmware, one with and one without an embedded controller, and from the published firmware program of VirtualBox with imitated ports. The firmware of real laptops is far more varied. If its programs fail three times, there is no battery display until the next start. | When the owner decides to test on a real laptop |
| 71 | The temperature that Intel and AMD processors measure themselves cannot be tested here, because virtual machines have no such sensor. The kernel only asks on computers that are certainly real. | As above |
| 72 | Sleep is light: programs stand still, the screen is black and the processors halt, but memory, disks and the light of the screen stay on. A laptop uses less power, but not as little as in deep sleep (S3). Closing the lid does nothing. | With real computers to test on |
| 73 | Connections to the network do not survive a long sleep, because the other side gives up. | None needed |
| 74 | The interpreter for the firmware's programs is a changed copy of the library `acpi` (`third-party/acpi`), because the published version needs an unfinished feature of the compiler. | When a version without it is published |

## Fixed

| Problem | Cause | Fix |
|---|---|---|
| Interrupts over shared lines got lost now and then, only during the work on 0.0.12 (found by starting again and again) | Turning a line off also removed its number, and the chip then waited for an answer forever | The number stays |
| Shared lines kept a processor busy, only during the work on 0.0.12 | The first driver that had looked opened the line again, before the others had | It opens when all of them have looked |
| Windows became tiny after a change to 3840 × 2160, only during the work on 0.0.12 | They kept their size in pixels | They keep the size that a person sees |
| Keyboards stood still for up to a minute, and sticks were missed, only during the work on 0.0.11 (found by pulling devices out at random) | Requests to a device that was gone each waited for five seconds | The driver looks at the port while it waits, and keyboards have a thread of their own |
| The start-up check for lost memory failed now and then with USB (found by the boot test) | A device that was found at that moment took memory | Only a loss that happens every time counts |
| Luxe OS refused to start if the virtual machine stood still for a moment while the clock was measured (found by freezing it on purpose) | One failed measurement was final | It is repeated up to five times. Two checks that had time limits are more patient |
| The two items about the Intel network card and VirtualBox's mouse, which had only been tried in QEMU or not at all | | Both work in VirtualBox on the owner's PC |
| Shutting down stopped with a kernel error, only during the work on 0.0.10 (found by the boot test) | A lock was still held while waiting for the disk | It is released first |
| The boot test sometimes found an awake processor | It looked once and could hit a short moment of work | It looks up to ten times. A busy processor never sleeps |
| New connections sometimes waited for up to two seconds (found in a recording of the traffic) | What arrived in the last step of a round was only noticed at the next regular look | The service goes on until nothing changes any more |
| Downloads lost packets (found by measuring) | The queue of the network card was shorter than the window of a connection | 256 places instead of 64 |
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
