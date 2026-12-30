//! What happens when the kernel hits an error it cannot recover from.

use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

use luxe_graphics::{Rect, palette};

use crate::arch::cpu;
use crate::display::DISPLAY;
use crate::serial::SERIAL;
use crate::text::Line;
use crate::{VERSION, line, log};

static PANICKING: AtomicBool = AtomicBool::new(false);

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    // A second panic means the report itself failed. Stop at once.
    if PANICKING.swap(true, Ordering::SeqCst) {
        cpu::halt_forever();
    }
    // SAFETY: only one processor runs in this phase, and the code that held the
    // locks led here and never continues.
    unsafe {
        SERIAL.force_unlock();
        DISPLAY.force_unlock();
    }

    let message = line!("{}", info.message());
    let place = match info.location() {
        Some(at) => line!("{}, line {}", at.file(), at.line()),
        None => line!("unknown location"),
    };
    // Serial first: it is the most likely to work.
    log::write("panic", format_args!("Luxe Kernel {VERSION} stopped"));
    log::write("panic", format_args!("reason: {}", &*message));
    log::write("panic", format_args!("location: {}", &*place));

    draw(&message, &place);
    log::write("panic", format_args!("PANIC REPORT COMPLETE"));
    cpu::halt_forever()
}

fn draw(message: &str, place: &str) {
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
        [("Reason", message), ("Location", place), ("Version", VERSION)].into_iter().enumerate()
    {
        let y = top + (96 + 32 * row as i32) * s;
        surface.text(&fonts.body, left, y, palette::SECONDARY_TEXT, label);
        let indent = 112 * s;
        let at = (left + indent, y);
        surface.text_within(&fonts.body, at, width - indent, palette::PLATINUM_WHITE, value);
    }
    display.present(bounds);
}
