//! The start-up screen.
//!
//! Each line appears when the step behind it has finished. Nothing is delayed
//! or shown ahead of time.

use luxe_graphics::{Rect, logo, palette};

use crate::display::{DISPLAY, Display};
use crate::text::Line;
use crate::{VERSION, kinfo, kwarn, line};

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Log,
    Display,
    Protection,
    Memory,
    Processor,
    Acpi,
    Clock,
}

impl Step {
    pub const ALL: [(Step, &'static str); 7] = [
        (Step::Log, "Kernel log"),
        (Step::Display, "Display"),
        (Step::Protection, "Protection"),
        (Step::Memory, "Memory map"),
        (Step::Processor, "Processor"),
        (Step::Acpi, "ACPI"),
        (Step::Clock, "Clock"),
    ];

    fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Detail {
    Processor,
    Cores,
    Memory,
    Display,
    Firmware,
    Platform,
}

impl Detail {
    fn name(self) -> &'static str {
        match self {
            Self::Processor => "Processor",
            Self::Cores => "Cores",
            Self::Memory => "Memory",
            Self::Display => "Display",
            Self::Firmware => "Firmware",
            Self::Platform => "Platform",
        }
    }
}

/// Positions in pixels, already multiplied by the display scale.
struct Layout {
    scale: i32,
    left: i32,
    width: i32,
    top: i32,
    rule: i32,
    rows: i32,
    second_column: i32,
    footer: i32,
}

const ROW: i32 = 32;
const LABEL: i32 = 112;
const GAP: i32 = 48;

impl Layout {
    fn new(display: &Display) -> Self {
        let scale = display.scale;
        let (screen_width, screen_height) = (display.surface.width(), display.surface.height());
        let width = (1088 * scale).min(screen_width - 96 * scale);
        let height = 600 * scale;
        let left = (screen_width - width) / 2;
        let top = ((screen_height - height) / 2).max(24 * scale);
        Self {
            scale,
            left,
            width,
            top,
            rule: top + 196 * scale,
            rows: top + 292 * scale,
            second_column: left + (width + GAP * scale) / 2,
            footer: top + height,
        }
    }

    fn column_width(&self) -> i32 {
        (self.width - GAP * self.scale) / 2
    }
}

pub struct BootScreen {
    finished: usize,
    passed: usize,
}

impl BootScreen {
    pub fn new() -> Self {
        if let Some(display) = DISPLAY.lock().as_mut() {
            draw_frame(display);
        }
        Self { finished: 0, passed: 0 }
    }

    pub fn passed(&self) -> usize {
        self.passed
    }

    pub fn done(&mut self, step: Step, note: &str) {
        kinfo!("ok: {}: {note}", step.name());
        self.passed += 1;
        self.finish(step, note, true);
    }

    pub fn failed(&mut self, step: Step, note: &str) {
        kwarn!("failed: {}: {note}", step.name());
        self.finish(step, note, false);
    }

    fn finish(&mut self, step: Step, note: &str, ok: bool) {
        self.finished += 1;
        let mut guard = DISPLAY.lock();
        let Some(display) = guard.as_mut() else { return };
        let layout = Layout::new(display);
        let s = layout.scale;
        let y = layout.rows + step as i32 * ROW * s;

        // Filled square: done. Outline: failed.
        let mark = Rect::new(layout.left, y - 9 * s, 8 * s, 8 * s);
        let color = if ok { palette::ELECTRIC_PURPLE } else { palette::PLATINUM_WHITE };
        display.surface.fill(mark, color);
        if !ok {
            let hole = Rect::new(mark.x + s, mark.y + s, mark.width - 2 * s, mark.height - 2 * s);
            display.surface.fill(hole, palette::MIDNIGHT_BLACK);
        }
        let indent = 22 * s;
        let x = layout.left + indent;
        draw_row(display, &layout, x, y, layout.column_width() - indent, step.name(), note);

        // The rule fills up as steps finish.
        let filled = layout.width * self.finished as i32 / Step::ALL.len() as i32;
        let rule = Rect::new(layout.left, layout.rule, filled, 2 * s);
        display.surface.fill(rule, palette::ELECTRIC_PURPLE);
        display.present(rule);
    }

    pub fn detail(&mut self, detail: Detail, value: &str) {
        kinfo!("detail: {}: {value}", detail.name());
        let mut guard = DISPLAY.lock();
        let Some(display) = guard.as_mut() else { return };
        let layout = Layout::new(display);
        let y = layout.rows + detail as i32 * ROW * layout.scale;
        let width = layout.column_width();
        draw_row(display, &layout, layout.second_column, y, width, detail.name(), value);
    }

    pub fn ready(&mut self, text: &str) {
        let mut guard = DISPLAY.lock();
        let Some(display) = guard.as_mut() else { return };
        let layout = Layout::new(display);
        let x = layout.left + layout.width - display.fonts.body.measure(text);
        display.surface.text(&display.fonts.body, x, layout.footer, palette::SOFT_PURPLE, text);
        let height = 32 * layout.scale;
        display.present(Rect::new(x, layout.footer - height / 2, layout.width, height));
    }
}

fn draw_frame(display: &mut Display) {
    let layout = Layout::new(display);
    let s = layout.scale;
    let bounds = display.surface.bounds();
    display.surface.fill(bounds, palette::MIDNIGHT_BLACK);

    let mark = 72 * s;
    logo::draw(&mut display.surface, layout.left, layout.top, mark);
    let text = layout.left + mark + 18 * s;
    display.surface.text(
        &display.fonts.display,
        text,
        layout.top + 53 * s,
        palette::PLATINUM_WHITE,
        "Luxe OS",
    );
    display.surface.text(
        &display.fonts.title,
        layout.left,
        layout.top + 134 * s,
        palette::SECONDARY_TEXT,
        "More performance. Less noise.",
    );

    display
        .surface
        .fill(Rect::new(layout.left, layout.rule, layout.width, 2 * s), palette::SURFACE_GREY);
    let heading = layout.rule + 48 * s;
    for (x, title) in [(layout.left, "Kernel start-up"), (layout.second_column, "This computer")] {
        display.surface.text(&display.fonts.strong, x, heading, palette::PLATINUM_WHITE, title);
    }

    let version = line!("Version {VERSION}");
    display.surface.text(
        &display.fonts.body,
        layout.left,
        layout.footer,
        palette::SECONDARY_TEXT,
        &version,
    );
    display.present(bounds);
}

fn draw_row(
    display: &mut Display,
    layout: &Layout,
    x: i32,
    y: i32,
    width: i32,
    label: &str,
    value: &str,
) {
    let label_width = LABEL * layout.scale;
    display.surface.text(&display.fonts.body, x, y, palette::SECONDARY_TEXT, label);
    display.surface.text_within(
        &display.fonts.body,
        (x + label_width, y),
        width - label_width,
        palette::PLATINUM_WHITE,
        value,
    );
    let height = ROW * layout.scale;
    display.present(Rect::new(
        x - 22 * layout.scale,
        y - height * 2 / 3,
        width + 22 * layout.scale,
        height,
    ));
}
