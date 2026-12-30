//! The start screen: progress while the kernel starts, then live figures, the
//! list of programs and a line for commands.
//!
//! Each step appears when the work behind it has finished. Nothing is delayed
//! or shown ahead of time.

use luxe_graphics::{Rect, palette};

use crate::display::{DISPLAY, Display};
use crate::{VERSION, kinfo, kwarn, line};

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Log,
    Exceptions,
    Protection,
    Memory,
    Heap,
    Processor,
    Interrupts,
    Timer,
    Keyboard,
    Devices,
    Disk,
    Files,
    Cores,
    Programs,
    Isolation,
}

impl Step {
    pub const ALL: [(Step, &'static str); 15] = [
        (Step::Log, "Kernel log"),
        (Step::Exceptions, "Fault reports"),
        (Step::Protection, "Protection"),
        (Step::Memory, "Memory"),
        (Step::Heap, "Heap"),
        (Step::Processor, "Processor"),
        (Step::Interrupts, "Interrupts"),
        (Step::Timer, "Timer"),
        (Step::Keyboard, "Keyboard"),
        (Step::Devices, "Devices"),
        (Step::Disk, "Disk"),
        (Step::Files, "Files"),
        (Step::Cores, "Cores"),
        (Step::Programs, "Programs"),
        (Step::Isolation, "Isolation"),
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
    Graphics,
    Storage,
    Files,
    Firmware,
    Platform,
    MemoryUse,
    ProcessorUse,
    Running,
    Uptime,
    Starts,
}

impl Detail {
    fn name(self) -> &'static str {
        match self {
            Self::Processor => "Processor",
            Self::Cores => "Cores",
            Self::Memory => "Memory",
            Self::Graphics => "Graphics",
            Self::Storage => "Storage",
            Self::Files => "Files",
            Self::Firmware => "Firmware",
            Self::Platform => "Platform",
            Self::MemoryUse => "Memory use",
            Self::ProcessorUse => "Processor use",
            Self::Running => "Running",
            Self::Uptime => "Running for",
            Self::Starts => "Starts",
        }
    }
}

/// The square in front of a line.
#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    /// Filled: works.
    Active,
    /// Grey: over, without a problem.
    Quiet,
    /// Outline: something went wrong.
    Failed,
}

/// As many programs as fit on the screen.
pub const PROGRAM_ROWS: usize = 12;

/// Positions in pixels, already multiplied by the display scale.
struct Layout {
    scale: i32,
    left: i32,
    width: i32,
    top: i32,
    rule: i32,
    rows: i32,
    second_column: i32,
    input: i32,
    footer: i32,
}

const HINT: &str =
    "Type: write note.txt Hello, then: show note.txt. Also: list, folder, rename, delete, primes";
const ROW: i32 = 26;
const LABEL: i32 = 120;
const GAP: i32 = 48;
const INDENT: i32 = 22;

impl Layout {
    fn new(display: &Display) -> Self {
        let scale = display.scale;
        let (screen_width, screen_height) = (display.surface.width(), display.surface.height());
        let width = (1088 * scale).min(screen_width - 96 * scale);
        let height = 648 * scale;
        let left = (screen_width - width) / 2;
        let top = ((screen_height - height) / 2).max(24 * scale);
        Self {
            scale,
            left,
            width,
            top,
            rule: top + 156 * scale,
            rows: top + 244 * scale,
            second_column: left + (width + GAP * scale) / 2,
            input: top + 592 * scale,
            footer: top + height,
        }
    }

    fn column_width(&self) -> i32 {
        (self.width - GAP * self.scale) / 2
    }
}

pub struct StartScreen {
    finished: usize,
    passed: usize,
}

impl StartScreen {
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
        let mark = if ok { Mark::Active } else { Mark::Failed };
        draw_marked_row(display, step as i32, mark, step.name(), note);

        // The rule fills up as steps finish.
        let filled = layout.width * self.finished as i32 / Step::ALL.len() as i32;
        let rule = Rect::new(layout.left, layout.rule, filled, 2 * s);
        display.surface.fill(rule, palette::ELECTRIC_PURPLE);
        display.present(rule);
    }

    pub fn detail(&mut self, detail: Detail, value: &str) {
        kinfo!("detail: {}: {value}", detail.name());
        self.update(detail, value);
    }

    /// Shows a new value without writing it to the log.
    pub fn update(&mut self, detail: Detail, value: &str) {
        let mut guard = DISPLAY.lock();
        let Some(display) = guard.as_mut() else { return };
        let layout = Layout::new(display);
        let y = layout.rows + detail as i32 * ROW * layout.scale;
        let at = (layout.second_column, y);
        draw_row(display, at, layout.column_width(), detail.name(), value);
    }

    /// Replaces the start-up steps with an empty list of programs.
    pub fn show_programs(&mut self) {
        let mut guard = DISPLAY.lock();
        let Some(display) = guard.as_mut() else { return };
        let layout = Layout::new(display);
        let s = layout.scale;
        let top = layout.rule + 24 * s;
        let area = Rect::new(layout.left, top, layout.column_width(), layout.footer - 20 * s - top);
        display.surface.fill(area, palette::MIDNIGHT_BLACK);
        draw_heading(display, layout.left, "Programs");
        display.present(area);
    }

    pub fn program(&mut self, row: usize, mark: Mark, name: &str, text: &str) {
        let mut guard = DISPLAY.lock();
        let Some(display) = guard.as_mut() else { return };
        draw_marked_row(display, row as i32, mark, name, text);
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

    /// Shows the text typed so far. If there is none, shows `answer` or a hint.
    pub fn input(&mut self, text: &str, answer: &str) {
        let mut guard = DISPLAY.lock();
        let Some(display) = guard.as_mut() else { return };
        let layout = Layout::new(display);
        let s = layout.scale;
        let area = Rect::new(layout.left, layout.input - 24 * s, layout.width, 36 * s);
        display.surface.fill(area, palette::MIDNIGHT_BLACK);
        let line = Rect::new(layout.left, layout.input + 11 * s, layout.width, s);
        display.surface.fill(line, palette::SURFACE_GREY);

        // Keep the end in view when the text gets too long.
        let font = &display.fonts.body;
        let room = layout.width - 8 * s;
        let mut start = 0;
        while font.measure(&text[start..]) > room {
            start += text[start..].chars().next().map_or(1, char::len_utf8);
        }
        let end = display.surface.text(
            font,
            layout.left,
            layout.input,
            palette::PLATINUM_WHITE,
            &text[start..],
        );
        let caret = Rect::new(end + s, layout.input - 13 * s, 2 * s, 17 * s);
        display.surface.fill(caret, palette::ELECTRIC_PURPLE);
        if text.is_empty() {
            display.surface.text(
                font,
                end + 10 * s,
                layout.input,
                palette::SECONDARY_TEXT,
                if answer.is_empty() { HINT } else { answer },
            );
        }
        display.present(area);
    }
}

fn draw_frame(display: &mut Display) {
    let layout = Layout::new(display);
    let s = layout.scale;
    let bounds = display.surface.bounds();
    display.surface.fill(bounds, palette::MIDNIGHT_BLACK);

    let mark = display.logo.mark;
    display.surface.image(&mark, layout.left, layout.top);
    let beside = layout.left + mark.width + 28 * s;
    display.surface.image(&display.logo.wordmark, beside, layout.top + 11 * s);
    display.surface.text(
        &display.fonts.title,
        beside,
        layout.top + 100 * s,
        palette::SECONDARY_TEXT,
        "More performance. Less noise.",
    );

    let rule = Rect::new(layout.left, layout.rule, layout.width, 2 * s);
    display.surface.fill(rule, palette::SURFACE_GREY);
    draw_heading(display, layout.left, "Kernel start-up");
    draw_heading(display, layout.second_column, "This computer");

    display.surface.text(
        &display.fonts.body,
        layout.left,
        layout.footer,
        palette::SECONDARY_TEXT,
        &line!("Version {VERSION}"),
    );
    display.present(bounds);
}

fn draw_heading(display: &mut Display, x: i32, text: &str) {
    let y = Layout::new(display).rule + 44 * display.scale;
    display.surface.text(&display.fonts.strong, x, y, palette::PLATINUM_WHITE, text);
}

/// Draws a line in the left column with a square in front.
fn draw_marked_row(display: &mut Display, row: i32, mark: Mark, label: &str, value: &str) {
    let layout = Layout::new(display);
    let s = layout.scale;
    let y = layout.rows + row * ROW * s;
    let square = Rect::new(layout.left, y - 9 * s, 8 * s, 8 * s);
    let color = match mark {
        Mark::Active => palette::ELECTRIC_PURPLE,
        Mark::Quiet => palette::SURFACE_GREY,
        Mark::Failed => palette::PLATINUM_WHITE,
    };
    display.surface.fill(square, color);
    if mark == Mark::Failed {
        let hole = Rect::new(square.x + s, square.y + s, 6 * s, 6 * s);
        display.surface.fill(hole, palette::MIDNIGHT_BLACK);
    }
    display.present(square);
    let width = layout.column_width() - INDENT * s;
    draw_row(display, (layout.left + INDENT * s, y), width, label, value);
}

fn draw_row(display: &mut Display, (x, y): (i32, i32), width: i32, label: &str, value: &str) {
    let s = display.scale;
    let area = Rect::new(x, y - 19 * s, width, ROW * s);
    display.surface.fill(area, palette::MIDNIGHT_BLACK);
    display.surface.text(&display.fonts.body, x, y, palette::SECONDARY_TEXT, label);
    display.surface.text_within(
        &display.fonts.body,
        (x + LABEL * s, y),
        width - LABEL * s,
        palette::PLATINUM_WHITE,
        value,
    );
    display.present(area);
}
