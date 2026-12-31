//! The screen and keyboard as programs see them.
//!
//! Programs only change the text in memory. One thread takes the keys, draws
//! what has changed and keeps the figures in the top line up to date.

use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use core::sync::atomic::{AtomicBool, Ordering};

use luxe_abi::{Date, Error, InputEvent};
use luxe_graphics::{Rect, palette};
use luxe_keyboard::{Decoder, Key};
use luxe_mouse::Report;
use luxe_terminal::{Cell, Style, Terminal};
use luxe_usb::pointer::Movement;

use crate::arch::{percpu, ps2};
use crate::display::{DISPLAY, Display};
use crate::drivers::{usb, vmmdev};
use crate::mutex::Mutex;
use crate::process;
use crate::sched::{self, Priority, Thread};
use crate::streams::WaitList;
use crate::sync::SpinLock;
use crate::{Size, files, line, memory, power, screen, timer};

const SECOND: u64 = 1_000_000;
/// Shortest time between two pictures.
const FRAME: u64 = 16_000;
/// Lines that can be scrolled back to.
const HISTORY: usize = 2000;
const LONGEST_LINE: usize = 4096;
/// Keys that wait while no program reads them.
const LONGEST_INPUT: usize = 64 * 1024;

struct Console {
    terminal: Terminal,
    /// What programs can read.
    input: VecDeque<u8>,
    /// Ctrl+D was pressed: the next read finds the end.
    ended: bool,
    /// The line that is being typed, unless keys go to the program directly.
    line: String,
    raw: bool,
    changed: bool,
    #[cfg(feature = "input-test")]
    mirror: Mirror,
}

static CONSOLE: Mutex<Option<Console>> = Mutex::new(None);
static INPUT: WaitList = WaitList::new();
/// The thread that runs `run`.
static THREAD: SpinLock<Option<Arc<Thread>>> = SpinLock::new(None);

/// The screen has to be drawn from scratch.
static SHOW_AGAIN: AtomicBool = AtomicBool::new(false);

/// Memory at the start of the kernel, to calculate how much is in use.
#[derive(Clone, Copy)]
pub struct MemoryAtStart {
    pub reserved: u64,
    pub free: u64,
}

impl MemoryAtStart {
    pub fn in_use(self) -> u64 {
        self.reserved + self.free.saturating_sub(memory::usage().free)
    }
}

/// Tells the console that a key was pressed or the text has changed. Interrupt
/// handlers may call this.
pub fn notify() {
    if let Some(thread) = &*THREAD.lock() {
        sched::wake(thread);
    }
}

/// Draws everything again after another program had the screen.
pub fn show_again() {
    SHOW_AGAIN.store(true, Ordering::Release);
    notify();
}

/// Replaces the start screen. `has_wheel` is `None` without a mouse.
pub fn start(memory: MemoryAtStart, has_wheel: Option<bool>) {
    let layout = DISPLAY.lock().as_mut().map(|display| {
        let bounds = display.surface.bounds();
        display.surface.fill(bounds, palette::MIDNIGHT_BLACK);
        let layout = Layout::new(display);
        draw_frame(display, &layout);
        display.present(bounds);
        layout
    });
    let (columns, rows) = layout.as_ref().map_or((80, 25), |layout| (layout.columns, layout.rows));
    *CONSOLE.lock() = Some(Console {
        terminal: Terminal::new(columns, rows, HISTORY),
        input: VecDeque::new(),
        ended: false,
        line: String::new(),
        raw: false,
        changed: false,
        #[cfg(feature = "input-test")]
        mirror: Mirror::default(),
    });
    let thread = sched::spawn(Priority::High, move || run(layout, memory, has_wheel));
    *THREAD.lock() = Some(thread);
}

pub fn write(bytes: &[u8]) {
    let wake = {
        let mut guard = CONSOLE.lock();
        let Some(console) = guard.as_mut() else { return };
        console.terminal.write(bytes);
        #[cfg(feature = "input-test")]
        console.mirror.write(bytes);
        !core::mem::replace(&mut console.changed, true)
    };
    if wake {
        notify();
    }
}

/// Writes for a program in the background. If somebody is typing, their line
/// moves below the text: the shell gets a key that makes it draw the line again.
pub fn write_behind(bytes: &[u8]) {
    let typing = CONSOLE.lock().as_ref().is_some_and(|console| console.raw);
    if !typing || !bytes.ends_with(b"\n") {
        return write(bytes);
    }
    write(b"\r\x1b[J");
    write(bytes);
    if let Some(console) = CONSOLE.lock().as_mut() {
        console.push("\x1b[9~");
    }
    INPUT.wake_all();
}

/// Waits for input. Returns 0 at its end.
pub fn read(into: &mut [u8]) -> Result<usize, Error> {
    if into.is_empty() {
        return Ok(0);
    }
    INPUT.wait_for(|| {
        let mut guard = CONSOLE.lock();
        let console = guard.as_mut()?;
        let count = console.input.len().min(into.len());
        into.iter_mut().zip(console.input.drain(..count)).for_each(|(to, from)| *to = from);
        (count > 0 || core::mem::take(&mut console.ended)).then_some(count)
    })
}

/// Columns and rows.
pub fn size() -> (usize, usize) {
    CONSOLE.lock().as_ref().map_or((80, 25), |c| (c.terminal.width(), c.terminal.height()))
}

/// Chooses whether programs get every key at once or whole lines.
pub fn set_raw(raw: bool) {
    if let Some(console) = CONSOLE.lock().as_mut() {
        console.raw = raw;
        if raw {
            // Keep what was typed ahead.
            let typed = core::mem::take(&mut console.line);
            console.input.extend(typed.bytes());
        }
    }
    INPUT.wake_all();
}

impl Console {
    fn echo(&mut self, text: &str) {
        self.terminal.write(text.as_bytes());
        self.changed = true;
    }

    fn push(&mut self, text: &str) {
        if self.input.len() + text.len() <= LONGEST_INPUT {
            self.input.extend(text.bytes());
        }
    }

    /// Returns whether the programs in the foreground have to stop.
    fn key(&mut self, key: Key) -> bool {
        let page = self.terminal.height() as isize / 2;
        match key {
            Key::PageUp => self.changed |= self.terminal.scroll(page),
            Key::PageDown => self.changed |= self.terminal.scroll(-page),
            key => {
                self.changed |= self.terminal.scroll_to_end();
                if !self.raw {
                    return self.edit(key);
                }
                match key {
                    Key::Character(c) => self.push(c.encode_utf8(&mut [0; 4])),
                    Key::Control(c) => self.push(char::from(c as u8 & 0x1f).encode_utf8(&mut [0])),
                    Key::Enter => self.push("\r"),
                    Key::Backspace => self.push("\x7f"),
                    Key::Tab => self.push("\t"),
                    Key::Escape => self.push("\x1b"),
                    Key::Up => self.push("\x1b[A"),
                    Key::Down => self.push("\x1b[B"),
                    Key::Right => self.push("\x1b[C"),
                    Key::Left => self.push("\x1b[D"),
                    Key::Home => self.push("\x1b[H"),
                    Key::End => self.push("\x1b[F"),
                    Key::Insert => self.push("\x1b[2~"),
                    Key::Delete => self.push("\x1b[3~"),
                    Key::PageUp
                    | Key::PageDown
                    | Key::PrintScreen
                    | Key::VolumeUp
                    | Key::VolumeDown
                    | Key::Mute
                    | Key::Function(_) => {}
                }
            }
        }
        false
    }

    /// Simple editing for programs that read whole lines.
    fn edit(&mut self, key: Key) -> bool {
        match key {
            Key::Character(c) if self.line.len() < LONGEST_LINE => {
                self.line.push(c);
                self.echo(c.encode_utf8(&mut [0; 4]));
            }
            Key::Backspace if self.line.pop().is_some() => self.echo("\x08 \x08"),
            Key::Enter => {
                let line = core::mem::take(&mut self.line);
                self.push(&line);
                self.push("\n");
                self.echo("\n");
            }
            Key::Control('d') => {
                let line = core::mem::take(&mut self.line);
                self.push(&line);
                self.ended = line.is_empty();
            }
            Key::Control('c') => {
                self.line.clear();
                self.input.clear();
                self.echo("^C\n");
                return true;
            }
            _ => {}
        }
        false
    }
}

/// Turns reports of the mouse into events.
struct Mouse {
    decoder: luxe_mouse::Decoder,
    /// What is pressed on the PS/2 mouse and on those with USB.
    buttons: u8,
    usb_buttons: u8,
    position: Option<(u16, u16)>,
}

impl Mouse {
    /// Takes all reports that have arrived.
    fn update(&mut self) {
        let mut any = false;
        while let Some(byte) = ps2::next_mouse_byte() {
            let Some(report) = self.decoder.push(byte) else { continue };
            any = true;
            // With a position, movements only say that there is a new one.
            if self.position.is_none() && (report.x, report.y) != (0, 0) {
                screen::send(InputEvent::Motion { x: report.x, y: report.y });
            }
            self.follow_position();
            Self::press(&mut self.buttons, report);
        }
        if any {
            self.follow_position();
        }
        while let Some(movement) = usb::next_movement() {
            let report = match movement {
                Movement::Relative(report) => report,
                Movement::Absolute(position, report) => {
                    if let Some((x, y)) = position {
                        screen::send(InputEvent::Position { x, y });
                    }
                    report
                }
            };
            if (report.x, report.y) != (0, 0) {
                screen::send(InputEvent::Motion { x: report.x, y: report.y });
            }
            Self::press(&mut self.usb_buttons, report);
        }
    }

    fn follow_position(&mut self) {
        let new = vmmdev::position();
        if let Some((x, y)) = new.filter(|_| new != self.position) {
            screen::send(InputEvent::Position { x, y });
        }
        self.position = new;
    }

    fn press(buttons: &mut u8, report: Report) {
        for button in 0..3 {
            let pressed = report.buttons >> button & 1 != 0;
            if pressed != (*buttons >> button & 1 != 0) && !power::on_input(pressed) {
                screen::send(InputEvent::Button { button, pressed });
            }
        }
        *buttons = report.buttons;
        if report.wheel != 0
            && !power::is_asleep()
            && !screen::send(InputEvent::Wheel { steps: report.wheel })
            && let Some(console) = CONSOLE.lock().as_mut()
        {
            console.changed |= console.terminal.scroll(-3 * report.wheel as isize);
        }
    }
}

fn run(layout: Option<Layout>, memory: MemoryAtStart, has_wheel: Option<bool>) {
    let mut keyboard = Decoder::new();
    let mut mouse = Mouse {
        decoder: luxe_mouse::Decoder::new(has_wheel == Some(true)),
        buttons: 0,
        usb_buttons: 0,
        position: None,
    };
    let mut picture = layout.map(Picture::new);
    let mut figures = Figures { memory, last: (timer::now(), sched::usage()), busy: 0 };
    let mut next_figures = 0;
    loop {
        let mut stop = false;
        let mut keys = false;
        while let Some(byte) = ps2::next_byte().or_else(usb::next_key_byte) {
            let Some(event) = keyboard.push(byte) else { continue };
            if power::on_input(event.pressed) {
                continue;
            }
            if screen::is_taken() {
                let modifiers = keyboard.modifiers();
                if modifiers.control && modifiers.alt && event.key == Some(Key::Backspace) {
                    screen::take_back();
                    continue;
                }
                let (code, pressed, key) = (event.code, event.pressed, event.key);
                screen::send(InputEvent::Key { code, pressed, key, modifiers });
                continue;
            }
            let Some(key) = event.key else { continue };
            if let Some(console) = CONSOLE.lock().as_mut() {
                stop |= console.key(key);
                keys = true;
            }
        }
        mouse.update();
        if stop {
            process::stop_foreground();
        }
        if keys {
            INPUT.wake_all();
        }

        let start = timer::now();
        if let Some(picture) = picture.as_mut().filter(|_| !power::is_asleep()) {
            if !screen::is_taken() && SHOW_AGAIN.swap(false, Ordering::Acquire) {
                picture.start_over();
            }
            picture.update();
        }
        if start >= next_figures {
            let text = figures.update();
            if let Some(picture) = picture.as_mut().filter(|_| !power::is_asleep()) {
                picture.show_figures(text);
            }
            next_figures = (start / SECOND + 1) * SECOND;
        }

        sched::wait(Some(next_figures));
        // Several changes in a short time become one picture.
        while timer::now() < start + FRAME && !ps2::has_bytes() && !usb::has_input() {
            sched::wait(Some(start + FRAME));
        }
    }
}

/// The figures in the top line.
struct Figures {
    memory: MemoryAtStart,
    last: (u64, sched::Usage),
    /// Tenths of a percent.
    busy: u64,
}

impl Figures {
    fn update(&mut self) -> String {
        let now = timer::now();
        let usage = sched::usage();
        let passed = (now - self.last.0) * percpu::count() as u64;
        if passed > SECOND / 2 {
            let idle = usage.idle.saturating_sub(self.last.1.idle).min(passed);
            self.busy = (passed - idle) * 1000 / passed;
            #[cfg(feature = "input-test")]
            crate::kinfo!(
                "idle: {passed} us passed, {idle} us asleep, {} wake-ups",
                usage.wake_ups - self.last.1.wake_ups
            );
            #[cfg(feature = "input-test")]
            crate::kinfo!("in use: {} KB of memory", self.memory.in_use() >> 10);
            self.last = (now, usage);
        }
        let date = Date::from_seconds(files::seconds_now());
        format!(
            "Processor {}.{}%    Memory {}    {:02}:{:02}",
            self.busy / 10,
            self.busy % 10,
            &*Size::exact(self.memory.in_use()),
            date.hour,
            date.minute
        )
    }
}

/// Positions in pixels, already multiplied by the display scale.
struct Layout {
    scale: i32,
    left: i32,
    top: i32,
    /// Size of a character.
    cell: (i32, i32),
    columns: usize,
    rows: usize,
}

const HEADER: i32 = 44;

impl Layout {
    fn new(display: &Display) -> Self {
        let s = display.scale;
        let bounds = display.surface.bounds();
        let cell = (display.fonts.mono.measure("0"), 22 * s);
        let left = 24 * s;
        let top = (HEADER + 14) * s;
        Self {
            scale: s,
            left,
            top,
            cell,
            columns: ((bounds.width - 2 * left) / cell.0).max(1) as usize,
            rows: ((bounds.height - top - 12 * s) / cell.1).max(1) as usize,
        }
    }
}

fn draw_frame(display: &mut Display, layout: &Layout) {
    let s = layout.scale;
    let baseline = 28 * s;
    let end = display.surface.text(
        &display.fonts.strong,
        layout.left,
        baseline,
        palette::PLATINUM_WHITE,
        "Luxe OS",
    );
    let quiet = palette::SECONDARY_TEXT;
    display.surface.text(&display.fonts.body, end + 10 * s, baseline, quiet, "Terminal");
    let width = display.surface.bounds().width;
    display.surface.fill(Rect::new(0, HEADER * s, width, s), palette::SURFACE_GREY);
}

/// What a row looks like: its characters and where the cursor is.
type Row = (Vec<Cell>, Option<usize>);

/// Remembers what is on the screen, to draw only what is different.
struct Picture {
    layout: Layout,
    rows: Vec<Row>,
    figures: String,
}

impl Picture {
    fn new(layout: Layout) -> Self {
        let rows = (0..layout.rows).map(|_| (Vec::new(), None)).collect();
        Self { layout, rows, figures: String::new() }
    }

    /// Forgets what is on the screen and draws the frame.
    fn start_over(&mut self) {
        self.rows.iter_mut().for_each(|row| *row = (Vec::new(), None));
        self.figures.clear();
        if let Some(display) = DISPLAY.lock().as_mut() {
            let bounds = display.surface.bounds();
            display.surface.fill(bounds, palette::MIDNIGHT_BLACK);
            draw_frame(display, &self.layout);
            display.present(bounds);
        }
        if let Some(console) = CONSOLE.lock().as_mut() {
            console.changed = true;
        }
    }

    fn update(&mut self) {
        if screen::is_taken() {
            return;
        }
        // Copy first and draw later, so that programs do not wait for us.
        let mut changed = Vec::new();
        {
            let mut guard = CONSOLE.lock();
            let Some(console) = guard.as_mut() else { return };
            if !core::mem::take(&mut console.changed) {
                return;
            }
            let cursor = console.terminal.cursor();
            for (number, row) in self.rows.iter_mut().enumerate() {
                let cells = console.terminal.visible(number);
                let cursor = cursor.filter(|&(_, row)| row == number).map(|(column, _)| column);
                if row.0 != cells || row.1 != cursor {
                    row.0.clear();
                    row.0.extend_from_slice(cells);
                    row.1 = cursor;
                    changed.push(number);
                }
            }
        }
        for number in changed {
            // Interrupts are off while the display is locked, so one row at a
            // time is enough.
            if let Some(display) = DISPLAY.lock().as_mut().filter(|_| !screen::is_taken()) {
                self.draw_row(display, number);
            }
        }
    }

    fn draw_row(&self, display: &mut Display, number: usize) {
        let layout = &self.layout;
        let s = layout.scale;
        let y = layout.top + number as i32 * layout.cell.1;
        let width = layout.columns as i32 * layout.cell.0 + 2 * s;
        let area = Rect::new(layout.left - s, y, width, layout.cell.1);
        display.surface.fill(area, palette::MIDNIGHT_BLACK);
        let (cells, cursor) = &self.rows[number];
        for (column, cell) in cells.iter().enumerate().filter(|(_, cell)| cell.character != ' ') {
            let color = match cell.style {
                Style::Normal => palette::PLATINUM_WHITE,
                Style::Quiet => palette::SECONDARY_TEXT,
                Style::Accent => palette::ELECTRIC_PURPLE,
                Style::Soft => palette::SOFT_PURPLE,
            };
            let x = layout.left + column as i32 * layout.cell.0;
            let mut bytes = [0; 4];
            let text = cell.character.encode_utf8(&mut bytes);
            display.surface.text(&display.fonts.mono, x, y + 16 * s, color, text);
        }
        if let Some(column) = cursor {
            let x = layout.left + *column as i32 * layout.cell.0 - s;
            let caret = Rect::new(x, y + 2 * s, 2 * s, 18 * s);
            display.surface.fill(caret, palette::ELECTRIC_PURPLE);
        }
        display.present(area);
    }

    fn show_figures(&mut self, text: String) {
        if self.figures == text || screen::is_taken() {
            return;
        }
        if let Some(display) = DISPLAY.lock().as_mut() {
            let s = self.layout.scale;
            let font = &display.fonts.body;
            let right = display.surface.bounds().width - self.layout.left;
            let width = font.measure(&text);
            let widest = width.max(font.measure(&self.figures)) + 4 * s;
            let area = Rect::new(right - widest, 10 * s, widest, 26 * s);
            display.surface.fill(area, palette::MIDNIGHT_BLACK);
            let x = right - width;
            display.surface.text(font, x, 28 * s, palette::SECONDARY_TEXT, &text);
            display.present(area);
        }
        self.figures = text;
    }
}

/// Copies the text on the screen to the log, for tests.
#[cfg(feature = "input-test")]
#[derive(Default)]
struct Mirror {
    line: Vec<u8>,
    in_sequence: bool,
    /// Whatever comes next, other than a new line, replaces the line.
    returned: bool,
}

#[cfg(feature = "input-test")]
impl Mirror {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            match byte {
                0x1b => self.in_sequence = true,
                b'@'..=b'~' if self.in_sequence && byte != b'[' => self.in_sequence = false,
                _ if self.in_sequence => {}
                b'\r' => self.returned = true,
                b'\n' => {
                    crate::kinfo!("screen: {}", String::from_utf8_lossy(&self.line));
                    self.line.clear();
                    self.returned = false;
                }
                byte => {
                    if core::mem::take(&mut self.returned) {
                        self.line.clear();
                    }
                    self.line.push(byte);
                }
            }
        }
    }
}

/// Shows a message of the kernel itself.
pub fn say(text: &str) {
    write(line!("\x1b[2m{text}\x1b[0m\n").as_bytes());
}
