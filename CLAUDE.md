# Luxe OS: notes for Claude sessions

Luxe OS is an operating system written from scratch in Rust, with its own kernel.
The owner works on Windows. Tagline: "More performance. Less noise."

## Status

Phases 1 and 2 are complete at version 0.0.2. **Do not start Phase 3 until the
owner says so.** The task list for it is in ROADMAP.md.

The owner tests in VirtualBox 7.2 on Windows (Ryzen 7 3700X). After each update,
replace `build/virtualbox/luxe-os.vdi` in their `Documents\luxe-os` folder, so
that they only have to press Start. The machine must be off for that. Leave
`luxe-os.vbox` alone, because VirtualBox keeps its settings there.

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
- Commit finished milestones. Never push without permission.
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
- Locks are always taken in this order: heap, kernel area, physical pages.
- `paging::unmap` only flushes the current processor. This must change before a
  second one runs.
- Interrupt handlers must not allocate memory or draw.
- Never log typed text outside the `input-test` feature. It is private.
- The first 1 MB of memory is kept free for starting other processors.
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
type is Geist. Left-aligned layouts, thin rules, small square marks, one purple
accent. No gradients, pills or decoration without a purpose.
