//! Draws with the mouse.
#![no_std]
#![no_main]

use luxe_graphics::{Color, Damage, PIXEL, Path, Point, Rect, palette};
use luxe_sdk::Error;
use luxe_window::{Action, Event, PointerShape, Window, load_fonts};

luxe_sdk::program!(main);

const BAR: i32 = 48;
const COLORS: [Color; 5] = [
    palette::PLATINUM_WHITE,
    palette::SECONDARY_TEXT,
    palette::SOFT_PURPLE,
    palette::ELECTRIC_PURPLE,
    // The colour of the paper works as an eraser.
    palette::MIDNIGHT_BLACK,
];
const WIDTHS: [i32; 3] = [2, 5, 14];

fn main() {
    if let Err(e) = sketch() {
        luxe_programs::explain_window_error(e);
    }
}

struct Tools {
    color: usize,
    width: usize,
}

/// The places of colours, widths and the button that clears everything.
fn color_place(index: usize, s: i32) -> Rect {
    Rect::new((16 + index as i32 * 32) * s, 12 * s, 24 * s, 24 * s)
}
fn width_place(index: usize, s: i32) -> Rect {
    Rect::new((200 + index as i32 * 32) * s, 12 * s, 24 * s, 24 * s)
}
fn clear_place(s: i32) -> Rect {
    Rect::new(312 * s, 8 * s, 64 * s, 32 * s)
}

fn sketch() -> Result<(), Error> {
    let mut fonts = load_fonts()?;
    let mut window = Window::open("sketch", "Sketch", (640, 420), (400, 200))?;
    let mut tools = Tools { color: 2, width: 1 };
    // Where the last stroke ended while the button is down.
    let mut last: Option<(i32, i32)> = None;
    let mut size = (0, 0);
    loop {
        let s = window.scale;
        if window.size() != size {
            // New paper around the old drawing.
            let (width, height) = window.size();
            let mut surface = window.surface();
            surface.fill(Rect::new(size.0, 0, width, height), palette::MIDNIGHT_BLACK);
            surface.fill(Rect::new(0, size.1, width, height), palette::MIDNIGHT_BLACK);
            size = (width, height);
            draw_tools(&mut window, &tools, &mut fonts);
            let mut all = Damage::new();
            all.add(Rect::new(0, 0, width, height));
            window.present(&all)?;
        }
        let Some(event) = window.next_event(None)? else { continue };
        let Event::Pointer { x, y, action } = event else {
            if event == Event::Close {
                return Ok(());
            }
            continue;
        };
        let on_paper = y >= BAR * s;
        let shape = if on_paper { PointerShape::Cross } else { PointerShape::Arrow };
        match action {
            Action::Press(0) if on_paper => {
                last = Some((x, y));
                stroke(&mut window, &tools, (x, y), (x, y))?;
            }
            Action::Press(0) => {
                let colors = (0..COLORS.len()).find(|&i| color_place(i, s).contains(x, y));
                let widths = (0..WIDTHS.len()).find(|&i| width_place(i, s).contains(x, y));
                tools.color = colors.unwrap_or(tools.color);
                tools.width = widths.unwrap_or(tools.width);
                if clear_place(s).contains(x, y) {
                    let paper = Rect::new(0, BAR * s, size.0, size.1);
                    window.surface().fill(paper, palette::MIDNIGHT_BLACK);
                    let mut damage = Damage::new();
                    damage.add(paper);
                    window.present(&damage)?;
                }
                draw_tools(&mut window, &tools, &mut fonts);
                let mut damage = Damage::new();
                damage.add(Rect::new(0, 0, size.0, BAR * s));
                window.present(&damage)?;
            }
            Action::Move => {
                window.set_cursor(shape)?;
                if let Some(from) = last {
                    stroke(&mut window, &tools, from, (x, y))?;
                    last = Some((x, y));
                }
            }
            Action::Release(0) => last = None,
            _ => {}
        }
    }
}

/// Draws a stroke with round ends.
fn stroke(
    window: &mut Window,
    tools: &Tools,
    from: (i32, i32),
    to: (i32, i32),
) -> Result<(), Error> {
    let width = WIDTHS[tools.width] * window.scale * PIXEL;
    // The middle of the pixels.
    let point = |(x, y): (i32, i32)| Point::new(x * PIXEL + PIXEL / 2, y * PIXEL + PIXEL / 2);
    let mut path = Path::new();
    path.stroke(point(from), point(to), width);
    let line = path.fill();
    let mut path = Path::new();
    path.circle(point(to), width / 2);
    let end = path.fill();
    let (width, height) = window.size();
    let paper = Rect::new(0, BAR * window.scale, width, height - BAR * window.scale);
    let mut surface = window.surface();
    surface.set_clip(paper);
    let mut damage = Damage::new();
    for mask in [line, end] {
        surface.mask(&mask, 0, 0, COLORS[tools.color]);
        damage.add(mask.area.intersect(paper));
    }
    window.present(&damage)
}

fn draw_tools(window: &mut Window, tools: &Tools, fonts: &mut luxe_ui::Fonts) {
    let s = window.scale;
    let (width, _) = window.size();
    let mut surface = window.surface();
    surface.fill(Rect::new(0, 0, width, BAR * s), palette::GRAPHITE);
    surface.fill(Rect::new(0, BAR * s - s, width, s), palette::SURFACE_GREY);
    for (index, &color) in COLORS.iter().enumerate() {
        let place = color_place(index, s);
        surface.rounded(place, 5 * s, color);
        surface.outline(place, 5 * s, s, palette::SURFACE_GREY);
        if index == tools.color {
            surface.outline(place.inset(-3 * s), 8 * s, 2 * s, palette::SOFT_PURPLE);
        }
    }
    for (index, &width) in WIDTHS.iter().enumerate() {
        let place = width_place(index, s);
        if index == tools.width {
            surface.rounded(place, 5 * s, palette::SURFACE_GREY);
        }
        let center = Point::pixels(place.x + 12 * s, place.y + 12 * s);
        let mut path = Path::new();
        path.circle(center, (width + 1) * s * PIXEL / 2);
        surface.mask(&path.fill(), 0, 0, palette::PLATINUM_WHITE);
    }
    let place = clear_place(s);
    surface.rounded(place, 6 * s, palette::SURFACE_GREY);
    let text = 14 * s as u16;
    let x = place.x + (place.width - fonts.medium.measure("Clear", text)) / 2;
    let color = palette::PLATINUM_WHITE;
    surface.write((&mut fonts.medium, text), (x, place.y + 21 * s), color, "Clear");
}
