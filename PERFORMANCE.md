# Performance

Only real measurements go in this file, with the setup they came from.

## Targets

| Target | Goal | Status |
|---|---|---|
| Desktop idle memory | below 500 MB, stretch 250 MB | No desktop yet |
| Idle CPU use | below 1% | No desktop yet |
| Base installation | below 3 GB | No installer yet |
| Boot time | below 5 s on suitable hardware | Not measured on hardware |

## 0.0.1 (30 December 2026)

QEMU 8.2.2 with software emulation (no hardware acceleration), OVMF 2024.02, on
a cloud machine with 2 processors. Values are from one run of `cargo xtask test`.
Emulation is much slower than real hardware and varies from run to run, so
compare these numbers only with others from the same setup.

| Machine | Firmware | Bootloader | Kernel | 573 KB, of which about 340 KB is the logo and 170 KB is font data |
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

| Firmware | Bootloader | Kernel | 573 KB, of which about 340 KB is the logo and 170 KB is font data |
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
