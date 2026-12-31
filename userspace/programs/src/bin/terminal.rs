//! The command line in a window.
//!
//! Starts a shell and connects it with pipes: keys go in, text comes out.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;

use luxe_graphics::{Damage, Rect, Typeface, palette};
use luxe_sdk::abi::{Key, Modifiers};
use luxe_sdk::programs::Program;
use luxe_sdk::streams::pipe;
use luxe_sdk::{Error, files};
use luxe_terminal::{Style, Terminal};
use luxe_ui::design;
use luxe_window::{Action, Event, Window};

luxe_sdk::program!(main);

const COLUMNS: usize = 88;
const HISTORY: usize = 2000;
const SIZE: u16 = 15;
const ROW: i32 = 22;
const PADDING: i32 = 16;

fn main() {
    if let Err(e) = terminal() {
        luxe_programs::explain_window_error(e);
    }
}

fn terminal() -> Result<(), Error> {
    let font = files::read("/system/fonts/GeistMono-Regular.ttf")?;
    let mut face = Typeface::parse(font).ok_or(Error::DiskProblem)?;
    let cell = face.measure("0000000000", SIZE) / 10;
    let width = cell * COLUMNS as i32 + 2 * PADDING + 8;
    let mut window =
        Window::open("terminal", "Terminal", (width, 24 * ROW + 2 * PADDING), (width, 160))?;
    let (input, keys) = pipe()?;
    let (text, output) = pipe()?;
    let streams = [input.stream(), output.stream(), output.stream()];
    let shell = Program::start("/system/programs/shell", &format!("{COLUMNS}"), streams, true)?;
    // Only the shell keeps its ends, so the pipes end with it.
    drop((input, output));

    let mut screen = Terminal::new(COLUMNS, 24, HISTORY);
    let mut bytes = alloc::vec![0; 16 * 1024];
    let mut size = (0, 0);
    let mut is_active = true;
    loop {
        let mut changed = false;
        while let Some(event) = window.next_event(Some(0))? {
            match event {
                Event::Close => return Ok(()),
                Event::Configure { active, .. } => {
                    is_active = active;
                    changed = true;
                }
                Event::Key { key, modifiers } => {
                    let page = screen.height() as isize - 2;
                    match key {
                        Key::PageUp => changed |= screen.scroll(page),
                        Key::PageDown => changed |= screen.scroll(-page),
                        _ => {
                            changed |= screen.scroll_to_end();
                            keys.stream().write(encode(key, modifiers).as_bytes())?;
                        }
                    }
                }
                Event::Pointer { action: Action::Wheel(steps), .. } => {
                    changed |= screen.scroll(-3 * steps as isize);
                }
                _ => {}
            }
        }
        // Several pieces at once, but windows must stay quick.
        for _ in 0..8 {
            if !text.stream().is_ready() {
                break;
            }
            match text.stream().read(&mut bytes)? {
                // The shell has ended.
                0 => return shell.wait().map(|_| ()),
                read => screen.write(&bytes[..read]),
            }
            changed = true;
        }
        if window.size() != size {
            size = window.size();
            let rows = (size.1 / window.scale - 2 * PADDING) / ROW;
            screen.set_height(rows.max(2) as usize);
            changed = true;
        }
        if changed {
            draw(&mut window, &screen, &mut face, is_active)?;
        }
        if !text.stream().is_ready() {
            window.wait_with(&text)?;
        }
    }
}

/// What a key means for the shell. The console of the kernel does the same.
fn encode(key: Key, _: Modifiers) -> String {
    match key {
        Key::Character(c) => c.into(),
        Key::Control(c) => char::from(c as u8 & 0x1f).into(),
        Key::Enter => "\r".into(),
        Key::Backspace => "\x7f".into(),
        Key::Tab => "\t".into(),
        Key::Escape => "\x1b".into(),
        Key::Up => "\x1b[A".into(),
        Key::Down => "\x1b[B".into(),
        Key::Right => "\x1b[C".into(),
        Key::Left => "\x1b[D".into(),
        Key::Home => "\x1b[H".into(),
        Key::End => "\x1b[F".into(),
        Key::Insert => "\x1b[2~".into(),
        Key::Delete => "\x1b[3~".into(),
        Key::PageUp
        | Key::PageDown
        | Key::PrintScreen
        | Key::VolumeUp
        | Key::VolumeDown
        | Key::Mute
        | Key::Function(_) => String::new(),
    }
}

fn draw(
    window: &mut Window,
    screen: &Terminal,
    face: &mut Typeface,
    is_active: bool,
) -> Result<(), Error> {
    let s = window.scale;
    let (width, height) = window.size();
    let whole = Rect::new(0, 0, width, height);
    let size = SIZE * s as u16;
    let cell = face.measure("0000000000", size) / 10;
    let mut surface = window.surface();
    surface.fill(whole, palette::MIDNIGHT_BLACK);
    for row in 0..screen.height() {
        let top = PADDING * s + row as i32 * ROW * s;
        if let Some((column, _)) = screen.cursor().filter(|&(_, cursor)| cursor == row) {
            let x = PADDING * s + column as i32 * cell;
            let color = if is_active { palette::ELECTRIC_PURPLE } else { palette::SURFACE_GREY };
            surface.fill(Rect::new(x, top + 3 * s, 2 * s, (ROW - 6) * s), color);
        }
        for (column, there) in screen.visible(row).iter().enumerate() {
            let color = match there.style {
                Style::Normal => palette::PLATINUM_WHITE,
                Style::Quiet => palette::SECONDARY_TEXT,
                Style::Accent => palette::ELECTRIC_PURPLE,
                Style::Soft => palette::SOFT_PURPLE,
            };
            if there.character != ' ' {
                let place = (PADDING * s + column as i32 * cell, top + 16 * s);
                let mut text = [0; 4];
                let text = there.character.encode_utf8(&mut text);
                surface.write((face, size), place, color, text);
            }
        }
    }
    // While older lines are in view, a mark says so.
    if screen.cursor().is_none() {
        let mark = Rect::new(width - 7 * s, height - 40 * s, 3 * s, 32 * s);
        surface.rounded(mark, 2 * s, design::THEME.accent);
    }
    let mut damage = Damage::new();
    damage.add(whole);
    window.present(&damage)
}
