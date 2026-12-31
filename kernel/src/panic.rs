//! What happens when the kernel hits an error it cannot recover from.

use core::fmt;
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use luxe_graphics::{Rect, palette};

use crate::arch::{apic, clock, cpu, interrupts, percpu};
use crate::display::DISPLAY;
use crate::drivers;
use crate::serial::SERIAL;
use crate::{VERSION, line, log};

/// The processor that reports the error.
static REPORTER: AtomicU32 = AtomicU32::new(u32::MAX);
static STOPPING: AtomicBool = AtomicBool::new(false);
/// Other processors that have stopped.
static STOPPED: AtomicUsize = AtomicUsize::new(0);

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let message = line!("{}", info.message());
    let place = match info.location() {
        Some(at) => line!("{}, line {}", at.file(), at.line()),
        None => line!("unknown location"),
    };
    stop(&message, &place, || {})
}

/// Whether some processor has stopped the system.
pub fn is_stopping() -> bool {
    STOPPING.load(Ordering::SeqCst)
}

/// Whether the current processor is the one that reports the error, or about to
/// find out.
pub fn is_reporter() -> bool {
    let reporter = REPORTER.load(Ordering::SeqCst);
    reporter == u32::MAX || reporter == apic::local_id()
}

/// Stops a processor because another one reports an error.
pub fn stop_quietly() -> ! {
    STOPPED.fetch_add(1, Ordering::SeqCst);
    cpu::halt_forever()
}

/// Adds a line to the report in the kernel log.
pub fn detail(text: fmt::Arguments) {
    log::write("panic", text);
}

/// Reports a fatal error and stops for good. `details` may add more lines to
/// the log, which has room for things that do not fit on the screen.
pub fn stop(reason: &str, place: &str, details: impl FnOnce()) -> ! {
    interrupts::disable();
    let own = apic::local_id();
    // A second error means the report itself failed. Stop at once.
    if STOPPING.swap(true, Ordering::SeqCst) {
        stop_quietly();
    }
    REPORTER.store(own, Ordering::SeqCst);
    // Wait until the others stand still. One that stops later could take a
    // lock with it. The limit is for processors that do not react any more.
    let others = percpu::all().count().saturating_sub(1);
    apic::stop_others();
    let start = clock::ticks();
    while STOPPED.load(Ordering::SeqCst) < others && clock::ticks() - start < 1_000_000_000 {
        core::hint::spin_loop();
    }
    // SAFETY: the other processors stop, and the code on this one never
    // continues.
    unsafe {
        SERIAL.force_unlock();
        log::RECENT.force_unlock();
        DISPLAY.force_unlock();
        drivers::graphics::restore_after_error();
    }
    // Serial first: it is the most likely to work.
    detail(format_args!("Luxe Kernel {VERSION} stopped"));
    detail(format_args!("reason: {reason}"));
    detail(format_args!("location: {place}"));
    details();
    draw(reason, place);
    detail(format_args!("PANIC REPORT COMPLETE"));
    cpu::halt_forever()
}

fn draw(reason: &str, place: &str) {
    let mut guard = DISPLAY.lock();
    let Some(display) = guard.as_mut() else { return };
    let s = display.scale;
    let bounds = display.surface.bounds();
    let left = (bounds.width - (1088 * s).min(bounds.width - 96 * s)) / 2;
    let width = bounds.width - 2 * left;
    let top = bounds.height / 3;

    let surface = &mut display.surface;
    let fonts = &display.fonts;
    surface.fill(bounds, palette::MIDNIGHT_BLACK);
    surface.fill(Rect::new(left, top - 56 * s, 48 * s, 2 * s), palette::ELECTRIC_PURPLE);
    surface.text(&fonts.title, left, top, palette::PLATINUM_WHITE, "Luxe OS has stopped");
    surface.text_within(
        &fonts.body,
        (left, top + 40 * s),
        width,
        palette::SECONDARY_TEXT,
        "The kernel found an error it cannot recover from. Turn the computer off and on again.",
    );
    for (row, (label, value)) in
        [("Reason", reason), ("Location", place), ("Version", VERSION)].into_iter().enumerate()
    {
        let y = top + (96 + 32 * row as i32) * s;
        surface.text(&fonts.body, left, y, palette::SECONDARY_TEXT, label);
        let indent = 112 * s;
        let at = (left + indent, y);
        surface.text_within(&fonts.body, at, width - indent, palette::PLATINUM_WHITE, value);
    }
    display.present(bounds);
}
