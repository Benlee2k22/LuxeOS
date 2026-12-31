# Performance

Only real measurements go in this file, with the setup they came from.

## Targets

| Target | Goal | Status |
|---|---|---|
| Desktop idle memory | below 500 MB, stretch 250 MB | 33 MB at 1920 × 1080 in QEMU, without windows (0.0.7) |
| Idle CPU use | below 1% | 0.01% in QEMU |
| Base installation | below 3 GB | No installer yet |
| Boot time | below 5 s on suitable hardware | Not measured on hardware |

## 0.0.12 (31 December 2026)

Measured in QEMU without hardware acceleration:

| What | Result |
|---|---|
| Download of 5.7 MB, each of the five network cards | 11 to 14 MB/s |
| Answers to ping over a shared interrupt line | 0.3 to 0.7 ms |
| Interrupts on shared lines during a whole start | 31 to 57 |
| Processor time of the virtual machine while Luxe OS sleeps | 0.4% of one core |
| Reading battery and temperature once (host processor, imitated controller) | 0.01 ms |

What the virtual sound cards of QEMU have recorded, and what shared interrupts change:

| What | Result |
|---|---|
| Tone of 440 Hz, volume 100 | 440.0 Hz for 1.00 s, everything else at least 77 dB quieter |
| WAV file of 600 Hz while all cores count primes | 600.0 Hz, everything else at least 73 dB quieter |
| Answer to a ping, Intel card on the old chipset | 0.4 ms, before up to 10 ms |
| Wake-ups in two quiet seconds, same machine | 3, before about 100 |
| MP3 file of 8 s, 330 Hz | 330.0 Hz for 8.00 s, everything else at least 58 dB quieter |

## 0.0.11 (31 December 2026)

Same QEMU setup as 0.0.1 below.

| What | Result |
|---|---|
| 300 KB on a USB stick, virtual | written in 7.8 ms, read in 2.8 ms (one run) |
| Memory after plugging a stick in and out 125 times | 8524 KB before and after |
| Starts from a stick with 1, 2 and 8 processors | 60 of 60 |
| Starts while the machine is frozen for up to 0.8 s again and again | 96 of 96 |
| Devices pulled out at random moments, also while reading | 558 times, no crash and nothing missed |

The speed of a virtual stick says nothing about a real one.

## 0.0.10 (31 December 2026)

Same QEMU setup as 0.0.1 below, one run of `cargo xtask test`.

| Machine | Firmware and chooser | Bootloader | Kernel |
|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1402 ms | 27 ms | 467 ms |
| 128 MB, 1 CPU, 1024×768, SATA | 1411 ms | 19 ms | 372 ms |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 1497 ms | 30 ms | 970 ms |
| 512 MB, 2 CPUs, 2880×1800, SATA | 1508 ms | 33 ms | 415 ms |

The test computer has two processors, so the machine with four has to share them, and its
time changes a lot from run to run.

- The system takes 12.6 MB on the disk, with 1 MB of packages. As an update, packed, it has
  6.3 MB. An update in which only one small file is different sent 10 KB. A real one
  usually changes the kernel and many programs, so expect more.
- Mines is 85 KB to download and 168 KB on the disk. `read-page` has 1.7 MB, almost all of
  it for encryption.
- 28 of 28 power cuts at random moments, during installing, removing, undoing and updating
  the system, left a computer that started and passed `luxe repair`. The disks had no
  mistakes afterwards.
- 60 of 60 starts passed with 1, 2 and 8 processors, and 25 of 25 in which the virtual
  machine stood still for 1.4 seconds.
- One picture of the desktop at 1280×800 took 9.0 ms on average and 41 ms at most, over 263
  pictures.

## 0.0.9 (31 December 2026)

Same QEMU setup as 0.0.1 below, one run of `cargo xtask test`.

| Machine | Firmware | Bootloader | Kernel |
|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1292 ms | 26 ms | 440 ms |
| 128 MB, 1 CPU, 1024×768, SATA | 1456 ms | 20 ms | 433 ms |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 470 ms | 12 ms | 348 ms |
| 512 MB, 2 CPUs, 2880×1800, SATA | 1141 ms | 44 ms | 446 ms |

Downloading 3 MB from the same computer, saved to the disk:

| Card | HTTP | HTTPS |
|---|---|---|
| virtio | 0.3 s | 0.4 s |
| Intel 82540EM | 0.2 to 0.3 s | 0.4 s |
| Intel 82574L | 0.3 s | 0.4 s |

These times are rounded to tenths of a second, and nothing is known about real cards or
the internet yet.

- Idle in the terminal with a virtio card: 99.98% of the time asleep, 3 wake-ups in two
  seconds. With an Intel 82540EM, which has to be asked: 99.8 to 99.9%, 100 wake-ups.
- One picture of the desktop at 1280×800 took 9.6 ms on average and 39 ms at most, over
  254 pictures.
- `download` has 1,730 KB, almost all of it for encryption. The network service has
  183 KB, `ping` 45 KB.

Reliability:

- 60 starts out of 60 passed all checks with an Intel card: 12 each with 1, 2, 4, 8 and
  16 processors. 25 more with one processor passed although they were stopped in the
  middle.
- 24 downloads of 3 MB in a row, with names, pings and errors in between: all of them
  worked, and memory in use stayed between 13.2 and 13.3 MB. Afterwards the network service was
  stopped six times.
- Three soak tests with random mouse movements, clicks and keys on the desktop with a
  network card. No program failed.
- The network code read 60,000 rounds of damaged and random frames in a unit test. The
  encryption noticed every wrong bit that changed the contents.

## 0.0.8 (31 December 2026)

Same QEMU setup as 0.0.1 below, one run of `cargo xtask test`.

| Machine | Firmware | Bootloader | Kernel |
|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1339 ms | 25 ms | 425 ms |
| 128 MB, 1 CPU, 1024×768, SATA | 1372 ms | 18 ms | 371 ms |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 1425 ms | 34 ms | 926 ms |
| 512 MB, 2 CPUs, 2880×1800, SATA | 1420 ms | 34 ms | 434 ms |

- Memory in use at 1920×1080, as the Task Manager shows it: 38.3 MB with only its own
  window, 44.4 MB together with Notes and Calculator.
- The Task Manager showed 0.2 to 0.4% processor use while it was the only thing that
  changed.
- One picture of the desktop at 1280×800 took 9.4 ms on average and 43 ms at most, over
  258 pictures, most of them animations.
- `desktop` has 733 KB, Photos 593 KB, Files 291 KB, Notes 227 KB, Task Manager 213 KB,
  Settings 203 KB and Calculator 187 KB. The first two contain the code for picture files.

Reliability:

- 60 starts out of 60 passed all checks: 12 each with 1, 2, 4, 8 and 16 processors. 25
  more with one processor passed although they were stopped in the middle.
- Three soak tests with 11,106 random mouse movements, clicks and keys opened and closed
  all programs. None of them failed.
- 22 desktops in a row, each with six programs: memory in the terminal rose from 11.2 to
  16.7 MB while files were copied, and then stayed there. That is the disk cache, which
  has a limit.
- 12 more power cuts while programs changed files. `fsck.fat` found no damage.

## 0.0.7 (31 December 2026)

Same QEMU setup as 0.0.1 below, one run of `cargo xtask test`.

| Machine | Firmware | Bootloader | Kernel |
|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1361 ms | 26 ms | 463 ms |
| 128 MB, 1 CPU, 1024×768, SATA | 1373 ms | 18 ms | 345 ms |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 903 ms | 19 ms | 678 ms |
| 512 MB, 2 CPUs, 2880×1800, SATA | 1452 ms | 35 ms | 420 ms |

- Memory in use with the desktop at 1920×1080: 32.5 MB without windows, 37.4 MB with
  one Terminal. Pictures of the whole screen take 8 MB each, and the desktop holds
  two of them.
- Idle desktop: 99.99% of the time asleep, 1 wake-up in two seconds.
- One picture of the desktop at 1280×800 took 9.4 ms on average and 48 ms at most,
  over 252 pictures. Most of them were animations. This is software emulation, which
  is many times slower than a real processor.
- The drawing code alone, on the processor of the cloud machine without emulation, at
  1920×1080: glass of the taskbar 1.4 ms, glass of the Start menu 3.8 ms, one step of
  its movement 4.2 ms, blurring the whole wallpaper 4.2 ms (once at the start).
- `desktop` has 338 KB, Files 205 KB, Settings 148 KB and Terminal 100 KB.

Reliability:

- 60 starts out of 60 passed all checks: 12 each with 1, 2, 4, 8 and 16 processors.
  50 more with one processor passed although they were stopped for 1.4 seconds in the
  middle.
- Four soak tests with 35,752 random mouse movements, clicks and keys opened 16
  desktops. No program failed and the kernel reported no error. The last test ran
  after the memory fix, the others before it.

## 0.0.6 (31 December 2026)

Same QEMU setup as 0.0.1 below, one run of `cargo xtask test`.

| Machine | Firmware | Bootloader | Kernel |
|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1371 ms | 26 ms | 531 ms |
| 128 MB, 1 CPU, 1024×768, SATA | 1393 ms | 18 ms | 633 ms |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 1467 ms | 30 ms | 1152 ms |
| 512 MB, 2 CPUs, 2880×1800, SATA | 1470 ms | 33 ms | 552 ms |

- Memory in use at 1280×800 with the desktop and one window: 15.1 MB, compared to
  about 7 MB in the terminal.
- Idle desktop with one window: 99.99% of the time asleep, 1 wake-up in two
  seconds.
- Drawing one picture of the desktop at 1280×800 took 1.1 ms on average and 7.2 ms
  at most, over 59 pictures while a test moved a window and clicked. This is the
  time inside the desktop program, from the first change to the last pixel sent to
  the screen, without the time that other programs need for their own windows. The
  goal of 60 pictures per second leaves 16.7 ms.
- The kernel file is 1,155 KB. The desktop program has 147 KB, Controls 134 KB and
  Sketch 86 KB, without fonts and logo.

Reliability:

- 100 starts out of 100 passed all checks: 28 each with 2, 4 and 8 processors, 16
  with 16.
- Four soak tests with 24,434 random mouse movements, clicks and keys opened 33
  desktops and 84 windows. No program failed and the kernel reported no error. The
  terminal used the same memory after 3 desktops as after 7.
- 12 more power cuts while programs changed files. `fsck.fat` found no damage.

## 0.0.5 (30 December 2026)

Same QEMU setup as 0.0.1 below, one run of `cargo xtask test`.

| Machine | Firmware | Bootloader | Kernel |
|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1343 ms | 25 ms | 519 ms |
| 128 MB, 1 CPU, 1024×768, SATA | 1363 ms | 17 ms | 611 ms |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 1428 ms | 30 ms | 1115 ms |
| 512 MB, 2 CPUs, 2880×1800, SATA | 1437 ms | 33 ms | 526 ms |

- Start-up takes about 250 ms longer than in 0.0.4 in this emulation. The four
  test programs now also start other programs, use pipes and fill 80 MB of memory
  each, piece by piece.
- Memory in use at 1280×800: 7.6 MB after start-up. The shell takes 160 KB of it.
- Idle: 99.99% of the time asleep, 1 wake-up in one second. The clock program that
  woke every second is gone.
- The kernel file is 1,124 KB, of which 149 KB is the new terminal font.

Reliability:

- 118 starts out of 118 passed all checks: 35 each with 2 and 4 processors, 16
  each with 3, 8 and 16.
- Two soak tests of 100 seconds ran 1,220 typed commands with pipes, background
  programs and Ctrl+C. The kernel reported no error.
- 25 more power cuts while programs changed files. `fsck.fat` found no damage.

## 0.0.4 (30 December 2026)

Same QEMU setup as 0.0.1 below, one run of `cargo xtask test`.

| Machine | Firmware | Bootloader | Kernel |
|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1392 ms | 24 ms | 298 ms |
| 128 MB, 1 CPU, 1024×768, SATA | 1407 ms | 16 ms | 229 ms |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 1471 ms | 29 ms | 565 ms |
| 512 MB, 2 CPUs, 2880×1800, SATA | 1502 ms | 32 ms | 308 ms |

- Start-up takes about 200 ms longer than in 0.0.3. The kernel now starts the
  disk, tests it with 300 KB, reads every program from it, and runs four programs
  that create, read and delete 32 files of 20 KB in total.
- Writing 300 KB took 3 to 7 ms with a temporary disk image and 29 to 35 ms with
  one that keeps its contents. Reading it back took 1.5 to 4.2 ms.
- Memory in use at 1280×800: 7.0 MB after start-up. The disk cache grows with
  use, up to a sixteenth of the memory and 32 MB at most.
- Idle: 99.95% of the time asleep, 3 wake-ups in one second.
- The kernel file is 924 KB.

Reliability:

- 140 starts out of 140 passed all checks: 40 each with 2 and 4 processors, 20
  each with 3, 8 and 16.
- Two soak tests of 100 seconds ran 1,464 typed commands. The kernel reported no
  error.
- 55 power cuts at random moments while programs changed files, on one disk after
  another. Every start afterwards passed all checks. `fsck.fat` found no damage. In
  20 cases it found space that was marked as used without need.

## 0.0.3 (30 December 2026)

Same QEMU setup as 0.0.1 below, one run of `cargo xtask test`.

| Machine | Firmware | Bootloader | Kernel |
|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1364 ms | 24 ms | 102 ms |
| 128 MB, 1 CPU, 1024×768, IDE | 1530 ms | 98 ms | 77 ms |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 1059 ms | 21 ms | 139 ms |
| 512 MB, 2 CPUs, 2880×1800, SATA | 1433 ms | 31 ms | 123 ms |

- The kernel time now includes starting the other processors and running 17
  programs that test multitasking and isolation.
- Memory in use at 1280×800, with programs that have ended still in the list:
  6.4 MB.
- Idle, with one program that wakes up every second: over 1 second on 2
  processors they slept for 99.96% of the time and woke 5 times.
- `primes` took 10.5 s on 2 emulated processors.
- The kernel file is 741 KB.

Reliability: 200 starts out of 200 passed all checks, 40 each with 2, 3, 4, 8 and
16 processors. Two soak tests of 100 seconds ran 1,529 typed commands and ended 945
programs, 235 of them by crashing. The kernel reported no error.

## 0.0.2 (30 December 2026)

Same QEMU setup as 0.0.1 below, one run of `cargo xtask test`.

| Machine | Firmware | Bootloader | Kernel | Memory kept by the bootloader for the kernel |
|---|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1386 ms | 23 ms | 46 ms | 4.7 MB |
| 128 MB, 1 CPU, 1024×768, IDE | 1543 ms | 77 ms | 35 ms | 3.8 MB |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 1248 ms | 23 ms | 71 ms | 8.7 MB |
| 512 MB, 2 CPUs, 2880×1800, SATA | 1480 ms | 31 ms | 67 ms | 20.6 MB |

- The kernel does much more at start-up than in 0.0.1: it builds the page map,
  tests the heap, starts interrupts, waits 2 ms for a test interrupt and scans
  PCI.
- After start-up the kernel uses less than 1 MB on top of this. The start screen
  shows the live figure, which was 4.7 MB in total at 1280×800.
- Idle: over one second without input the processor slept for 99.96% of the
  time and woke 2 time(s), to update the clock on the screen.
- The kernel file is 653 KB.

## 0.0.1 (30 December 2026)

QEMU 8.2.2 with software emulation (no hardware acceleration), OVMF 2024.02, on
a cloud machine with 2 processors. Values are from one run of `cargo xtask test`.
Emulation is much slower than real hardware and varies from run to run, so
compare these numbers only with others from the same setup.

| Machine | Firmware | Bootloader | Kernel | Kernel memory |
|---|---|---|---|---|
| 512 MB, 2 CPUs, 1280×800, virtio | 1346 ms | 21 ms | 33 ms | 4.3 MB |
| 128 MB, 1 CPU, 1024×768, SATA | 1352 ms | 10 ms | 27 ms | 3.4 MB |
| 6 GB, 4 CPUs, 1920×1080, NVMe | 1213 ms | 30 ms | 55 ms | 8.3 MB |
| 512 MB, 2 CPUs, 2880×1800, virtio | 1371 ms | 25 ms | 54 ms | 20.2 MB |

- "Kernel" is the time from `_start` to the "Kernel ready" text. About 15 ms of
  it is the clock measurement.
- Kernel memory includes the image, stack, page tables and back buffer. The back
  buffer grows with the screen: 3.9 MB at 1280×800 and 19.8 MB at 2880×1800.

### VirtualBox on the owner's PC

VirtualBox 7.2.24 with AMD-V, Windows 11, Ryzen 7 3700X, 512 MB, 2 processors,
1024×768. One run, before the logo was replaced.

| Firmware | Bootloader | Kernel | Kernel memory |
|---|---|---|---|
| 514 ms | 12 ms | 35 ms | 3.4 MB |

### File sizes

| File | Size |
|---|---|
| Kernel | 573 KB, of which about 340 KB is the logo and 170 KB is font data |
| Bootloader | 40 KB |

The logo doubled the kernel from 281 KB. The pictures are not compressed. They
move to a file on the disk once the kernel can read one.

After start-up the processor is halted (`HLT=1` in QEMU's register dump, checked
in every boot test).
