# Luxe OS: notes for Claude sessions

Luxe OS is an operating system written from scratch in Rust, with its own kernel.
The owner works on Windows. Tagline: "More performance. Less noise."

## Status

Phases 1 to 10 are complete. Phase 11 comes in parts: USB (0.0.11) and sound (0.0.12) are done,
and ROADMAP.md lists the rest. **Stop for review after each part.**

**The secret key** that signs packages is in `signing-key/luxe-os.key` on the owner's PC,
in their `Documents\luxe-os` folder. Copy it into your own `signing-key/` before you
build. Git ignores it. Never commit, print or publish it, and never make a new one:
every installed Luxe OS would refuse the next update. Without it, everything builds,
but the disk has no packages.

Packages are not on the internet yet. The owner was asked and does not want that now.

The owner tests in VirtualBox 7.2 on Windows (Ryzen 7 3700X). After each update,
replace `build/virtualbox/luxe-os.vdi` in their `Documents\luxe-os` folder, so
that they only have to press Start. The machine must be off for that. Leave
`luxe-os.vbox` alone, because VirtualBox keeps its settings there.

**Their disk holds their files.** Copy it into your own `build/virtualbox/` first
and then run `cargo xtask virtualbox`, which moves the files to the new disk. It
says "Kept the files on the old disk". Check that nothing has changed on their
side before you replace it.

The source is public under GPL-3.0 at github.com/Benlee2k22/LuxeOS. The owner
allowed pushing finished phases to `main`.

## Start here

1. Read ARCHITECTURE.md, then BUGS.md.
2. Run `cargo xtask check` and `cargo xtask test`. Both must pass before and
   after your work.
3. Look at the screenshots in `build/`, not only at the test result.

## Rules from the owner

- Real, working code only. No mock-ups, no web pages posing as the system.
- Never invent measurements or claim that untested things work.
- Do not base anything on Linux, Windows, Electron, Chromium or HTML.
- Never touch physical disks, the host bootloader or firmware settings.
- Commit finished milestones. Push only what the owner has allowed.
- Finish one phase, then stop for review.
- Update README, ROADMAP, CHANGELOG, BUGS, PERFORMANCE and this file as you go.

## Things that are easy to get wrong

- The live page tables, boot stack, `BootInfo`, region array and back buffer are
  all in regions marked `KERNEL`. Only `USABLE` memory is free.
- Never pass UEFI a memory type of 0x8000_0000 or above. VirtualBox's firmware
  crashes on it. OVMF does not, so the boot tests cannot catch this.
- `KERNEL_BASE` is in both `bootloader/protocol/src/lib.rs` and
  `kernel/linker.ld`. Change both.
- Raise `PROTOCOL_VERSION` when `BootInfo` changes.
- The kernel is built without SSE. Do not use floating point in it.
- The framebuffer is left out of the direct map. Use `FRAMEBUFFER_BASE`.
- `SpinLock` turns interrupts off while held. Keep those sections short, and
  never sleep inside one.
- Locks are always taken in this order: program memory or scheduler, heap, kernel
  area, kernel tables, physical pages. The serial and display locks come last.
- `percpu::this()` and every lock only work after `percpu::install`. A new
  processor must not even free memory before that.
- Removing a mapping takes three steps: `unmap`, `tlb::flush_everywhere`,
  `take_unmapped`. Never reuse a page before the flush.
- The top level of the kernel's page tables must not change after start-up,
  because every program has a copy of it.
- The kernel reaches program memory only through `AddressSpace`, never through a
  program's pointer. SMAP turns a mistake into a fault, but not every machine
  has it.
- Changes to threads or processors need many boots, not one. Boot with 2 to 16
  processors at least 100 times and look for anything but "15 of 15".
- `Mutex` (in `kernel/src/mutex.rs`) sleeps while it waits. Never use it, or drop
  a file, while holding a `SpinLock`. An assertion catches this.
- Everything that changes files must keep the order "contents, then folder entry".
  After changes to `luxe-fat32`, cut the power at random moments and run
  `fsck.fat`. Only unused space that is marked as used is acceptable.
- Only write to the two partitions of Luxe OS, and on the boot partition only to the
  copy that is not running and to the two `choice` files.
- `EFI/BOOT/BOOTX64.EFI` is the chooser. No update replaces it, so keep it small, and
  never change the format of the `choice` files without reading the old one.
- An update must start on a disk made by an older version. Test it with
  `cargo xtask test packages`.
- Raise the version in `Cargo.toml` and in `packages/luxe-os/info.txt` together, and
  write its news there. A test compares them.
- A package whose program changes needs a new version in its `info.txt`. Nobody gets the
  change otherwise.
- `kernel/src/rights.rs` decides what installed programs may do. A new system call that
  concerns others must ask it. Compare paths there without looking at the case of
  letters, as the disk does.
- `let mounts = f(&mounts)` keeps the old lock until the end of the function. Close it
  in a block of its own.
- Old QEMU machines (`pc`) have an IDE disk, for which there is no driver. The
  tests add a SATA controller.
- Everything that waits for another program goes through `WaitList`. It gives up
  when the program is stopped, so a new kind of waiting must use it as well.
- Never drop an `Arc<Process>`, a handle or a thread while holding a `SpinLock`.
- A new command needs an entry in `userspace/shell/src/commands.rs`, a program and
  its name in `PROGRAMS` in xtask. A unit test compares them.
- The desktop trusts nothing that a client sends. Check sizes and places before
  using them, and never wait for a client.
- Pixels in shared memory can change at any time. Copy them, never keep references.
- Mark every changed area as damage, including where something was before.
  Forgotten areas leave traces that a full redraw hides.
- QEMU has no VirtualBox mouse. `kernel/src/drivers/vmmdev.rs` can only be tested
  on the owner's PC.
- Never keep an `Arc<Thread>` in a `Process`. Threads hold their program, so both
  would stay forever.
- Virtual machines can stand still for seconds. Pause them on purpose (SIGSTOP to
  QEMU) to find races that normal starts never show.
- The desktop draws glass from a backdrop. In the best quality, everything that
  changes below a panel makes the whole panel new: see `update_glass`.
- `/settings/desktop.txt` belongs to the person. Read it again before writing it,
  because Settings, Files and the desktop all change it.
- A window that has something to save must answer a wish to close: end, or call
  `window.stay()`. Otherwise shutting down waits for a minute.
- Picture files and the clipboard come from anywhere. Never trust sizes in them.
- Everything from the network is hostile. Parse it only in the network service or in
  the program that asked, never in the kernel, and give every length a limit.
- After every step in `luxe-network`, something else can be ready. Call `poll` again when
  it says so, with a new time, or events stay unnoticed for seconds.
- `rustls` must see the bytes of a record again until it says how many to discard. Do
  not clear them after an error, or it panics.
- QEMU's `-nic` gives virtio cards no interrupts. Use `-netdev` and `-device`.
- After changes to the USB driver, plug devices in and out at random moments, also while
  a file is being read. QEMU deletes a `-drive` with its device, so use `-blockdev`.
- The thread that listens to USB keyboards must never wait for anything else.
- Signals that cannot be turned off (NMI) can come while a lock is held or before `swapgs`.
  Their handler must use neither locks nor `percpu`.
- A driver on a shared interrupt line must calm its device and then call `lines::rearm`,
  or all others on that line stay deaf.
- Never remove the number of a shared line while it is turned off, or the I/O APIC waits for
  an answer forever. Everybody on a line calls `lines::rearm` with its own index, and
  `Signal::begin` comes before the command that causes the interrupt.
- `third-party/` holds changed copies of libraries. Keep changes small, and list every one in
  `CHANGES.md` there. It is neither formatted nor linted.
- The kernel must never run or interpret code of the firmware. That is the job of the program
  `firmware`.
- While the computer sleeps, threads of programs stand still wherever they are, maybe with a
  mutex. What wakes the computer must not need one.
- A program with the whole screen must draw everything again after `InputEvent::Woken`.
- Interrupt handlers must not allocate memory or draw.
- The `input-test` build copies the screen to the log as lines with `screen:`.
- Never log typed text outside the `input-test` feature. It is private.
- The first 1 MB of memory is only for starting other processors.
- `xtask` finds text such as `BOOT COMPLETE` in the serial log. Keep these lines,
  or change `scripts/xtask/src/boot_test.rs` with them.

## Working without access to static.rust-lang.org

Some sandboxes block it, so rustup cannot install the bare-metal targets. Get
`library/` from the matching tag of github.com/rust-lang/rust, put it in
`<sysroot>/lib/rustlib/src/rust/`, build `core` and `alloc` with
`RUSTC_BOOTSTRAP=1 RUSTFLAGS=-Cembed-bitcode=yes cargo build -Zbuild-std=core,alloc`
for both targets, and copy the `.rlib` files to `<sysroot>/lib/rustlib/<target>/lib/`.
Set `RUSTUP_TOOLCHAIN` to the installed toolchain so that `rust-toolchain.toml`
does not start a download.

## Design

Colours are in `graphics/src/color.rs`, the logo artwork in `assets/logo/luxe-os.png`.
The logo came from the owner. Do not redraw it: `cargo xtask logo` resizes it. The
look is called Luxe Glass. Read DESIGN_SYSTEM.md before any work on something that
people see, and compare the result with `docs/screenshots/phase-8-*.png`. The owner
decided on this look with two reference pictures: similar, not exact. Do not redesign
it. The type is Inter. The kernel's own screens still use Geist.
