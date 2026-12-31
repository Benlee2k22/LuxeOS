//! Mines: open every field without a mine.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use luxe_graphics::{Color, Damage, PIXEL, Path, Point, Rect, Surface, palette};
use luxe_package_logic::Chance;
use luxe_package_logic::mines::{Board, Field, State as Game};
use luxe_programs::settings::write_file;
use luxe_programs::toolkit::{Button, Kit, State};
use luxe_sdk::abi::Key;
use luxe_sdk::{Error, files, system, time};
use luxe_ui::Weight;
use luxe_ui::design::{self, radius};
use luxe_window::{Action, Event, Window};

luxe_sdk::program!(main);

const BAR: i32 = 56;
const EDGE: i32 = 16;
const SECOND: u64 = 1_000_000;
/// Name, columns, rows and mines.
const SIZES: [(&str, usize, usize, usize); 3] =
    [("Small", 9, 9, 10), ("Medium", 16, 16, 40), ("Large", 30, 16, 99)];
const BEST: &str = "/settings/programs/mines/best.txt";

struct Mines {
    kit: Kit,
    size: (i32, i32),
    level: usize,
    board: Board,
    chance: Chance,
    started: u64,
    /// Seconds, once the game is over.
    ended: Option<u64>,
    /// Best seconds for each size. 0 means none.
    best: [u64; 3],
    is_record: bool,
    /// A button of the bar, or a field.
    hovered: Option<Place>,
    /// The field that the arrow keys have chosen.
    chosen: Option<(usize, usize)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Level(usize),
    Again,
    Field(usize, usize),
}

fn main() {
    if let Err(e) = run() {
        luxe_programs::explain_window_error(e);
    }
}

fn load_best() -> [u64; 3] {
    let text = String::from_utf8(files::read(BEST).unwrap_or_default()).unwrap_or_default();
    let mut best = [0; 3];
    let numbers = text.split_whitespace().filter_map(|word| word.parse().ok());
    best.iter_mut().zip(numbers).for_each(|(place, number)| *place = number);
    best
}

fn run() -> Result<(), Error> {
    let mut start = [0; 8];
    if system::random(&mut start).is_err() {
        start = time().to_le_bytes();
    }
    let (_, columns, rows, mines) = SIZES[0];
    let mut game = Mines {
        kit: Kit::new()?,
        size: (0, 0),
        level: 0,
        board: Board::new(columns, rows, mines),
        chance: Chance::new(u64::from_le_bytes(start)),
        started: 0,
        ended: None,
        best: load_best(),
        is_record: false,
        hovered: None,
        chosen: None,
    };
    let mut window = Window::open("mines", "Mines", (720, 560), (480, 400))?;
    loop {
        (game.size, game.kit.scale) = (window.size(), window.scale);
        game.draw(&mut window.surface());
        let mut damage = Damage::new();
        damage.add(Rect::new(0, 0, game.size.0, game.size.1));
        window.present(&damage)?;
        let mut changed = false;
        while !changed {
            // The clock goes on while somebody plays.
            let is_playing = game.board.state == Game::Playing;
            let passed = time().saturating_sub(game.started);
            let next = game.started + (passed / SECOND + 1) * SECOND;
            let Some(event) = window.next_event(is_playing.then_some(next))? else { break };
            (game.size, game.kit.scale) = (window.size(), window.scale);
            changed = match event {
                Event::Close => return Ok(()),
                Event::Configure { .. } => true,
                Event::Pointer { x, y, action } => game.pointer(x, y, action),
                Event::Key { key, .. } => game.key(key),
                Event::Clipboard(..) | Event::Frame => false,
            };
        }
    }
}

impl Mines {
    fn restart(&mut self, level: usize) {
        let (_, columns, rows, mines) = SIZES[level];
        self.level = level;
        self.board = Board::new(columns, rows, mines);
        (self.ended, self.is_record, self.chosen) = (None, false, None);
    }

    fn seconds(&self) -> u64 {
        match (self.board.state, self.ended) {
            (Game::New, _) => 0,
            (_, Some(seconds)) => seconds,
            _ => (time() - self.started) / SECOND,
        }
    }

    fn open(&mut self, x: usize, y: usize) {
        let before = self.board.state;
        self.board.open(x, y, &mut self.chance);
        if before == Game::New && self.board.state != Game::New {
            self.started = time();
        }
        if matches!(self.board.state, Game::Won | Game::Lost) && self.ended.is_none() {
            let seconds = (time() - self.started) / SECOND;
            self.ended = Some(seconds);
            let best = &mut self.best[self.level];
            if self.board.state == Game::Won && (*best == 0 || seconds < *best) {
                *best = seconds.max(1);
                self.is_record = true;
                let text: Vec<String> = self.best.iter().map(|best| format!("{best}")).collect();
                // The game goes on without a list of the best.
                let _ = write_file(BEST, text.join(" "));
            }
        }
    }

    // Places.

    /// The first field and the size of all of them.
    fn fields(&self) -> (i32, i32, i32) {
        let s = self.kit.scale;
        let (width, height) = (self.size.0 - 2 * EDGE * s, self.size.1 - (BAR + 2 * EDGE) * s);
        let (columns, rows) = (self.board.width as i32, self.board.height as i32);
        let size = (width / columns).min(height / rows).clamp(8, 52 * s);
        let x = (self.size.0 - size * columns) / 2;
        (x, BAR * s + EDGE * s + (height - size * rows) / 2, size)
    }

    fn buttons(&mut self) -> Vec<(Place, Rect, &'static str)> {
        let s = self.kit.scale;
        let mut x = 16 * s;
        let mut all = Vec::new();
        let places = [Place::Level(0), Place::Level(1), Place::Level(2), Place::Again];
        for (place, name) in places.into_iter().zip(SIZES.map(|size| size.0).iter().chain(&["New"]))
        {
            if place == Place::Again {
                x += 10 * s;
            }
            let width = (self.kit.width(name, (Weight::Medium, 14)) + 26) * s;
            all.push((place, Rect::new(x, 11 * s, width, 34 * s), *name));
            x += width + 6 * s;
        }
        all
    }

    fn at(&mut self, x: i32, y: i32) -> Option<Place> {
        let button = self.buttons().into_iter().find(|(_, area, _)| area.contains(x, y));
        if let Some((place, ..)) = button {
            return Some(place);
        }
        let (left, top, size) = self.fields();
        let (column, row) = ((x - left).div_euclid(size), (y - top).div_euclid(size));
        let is_inside = (0..self.board.width as i32).contains(&column)
            && (0..self.board.height as i32).contains(&row);
        is_inside.then_some(Place::Field(column as usize, row as usize))
    }

    // Mouse and keyboard.

    fn pointer(&mut self, x: i32, y: i32, action: Action) -> bool {
        let place = if action == Action::Leave { None } else { self.at(x, y) };
        match (action, place) {
            (Action::Press(0), Some(Place::Level(level))) => self.restart(level),
            (Action::Press(0), Some(Place::Again)) => self.restart(self.level),
            (Action::Press(0), Some(Place::Field(x, y))) => self.open(x, y),
            (Action::Press(1), Some(Place::Field(x, y))) => self.board.mark(x, y),
            _ => return core::mem::replace(&mut self.hovered, place) != place,
        }
        self.chosen = None;
        true
    }

    fn key(&mut self, key: Key) -> bool {
        let (width, height) = (self.board.width, self.board.height);
        let (x, y) = self.chosen.unwrap_or((width / 2, height / 2));
        match key {
            Key::Left => self.chosen = Some((x.saturating_sub(1), y)),
            Key::Right => self.chosen = Some(((x + 1).min(width - 1), y)),
            Key::Up => self.chosen = Some((x, y.saturating_sub(1))),
            Key::Down => self.chosen = Some((x, (y + 1).min(height - 1))),
            Key::Enter | Key::Character(' ') if self.chosen.is_some() => self.open(x, y),
            Key::Character('m') if self.chosen.is_some() => self.board.mark(x, y),
            Key::Character('n') | Key::Function(2) => self.restart(self.level),
            Key::Character(c @ '1'..='3') => self.restart(c as usize - '1' as usize),
            _ => return false,
        }
        true
    }

    // Drawing.

    fn draw(&mut self, surface: &mut Surface) {
        let (s, theme) = (self.kit.scale, design::THEME);
        surface.fill(surface.bounds(), theme.background);
        surface.fill(Rect::new(0, 0, self.size.0, BAR * s), theme.card);
        surface.fill(Rect::new(0, BAR * s - s, self.size.0, s), theme.line);
        let mut end = 0;
        for (place, area, name) in self.buttons() {
            let primary = place == Place::Level(self.level);
            let button = Button { area, label: name.into(), primary, enabled: true };
            let hovered = self.hovered == Some(place);
            self.kit.button(surface, &button, State { hovered, focused: false });
            end = area.right();
        }
        let seconds = self.seconds();
        let best = match self.best[self.level] {
            0 => String::new(),
            best => format!(", best {best} s"),
        };
        let words = match self.board.state {
            Game::Won if self.is_record => format!("Won in {seconds} s, the best so far"),
            Game::Won => format!("Won in {seconds} s{best}"),
            Game::Lost => String::from("That was a mine"),
            _ => format!("{} mines, {seconds} s{best}", self.board.left()),
        };
        let font = (Weight::Medium, 14);
        let width = self.kit.width(&words, font) * s;
        let x = (self.size.0 - 18 * s - width).max(end + 12 * s);
        let label = Rect::new(x, 0, self.size.0 - 12 * s - x, BAR * s);
        self.kit.label(surface, label, font, theme.text, &words);

        let (left, top, size) = self.fields();
        for y in 0..self.board.height {
            for x in 0..self.board.width {
                let place = Rect::new(left + x as i32 * size, top + y as i32 * size, size, size);
                let is_hovered = self.hovered == Some(Place::Field(x, y));
                let field = self.board.field(x, y);
                self.draw_field(surface, place.inset(s.max(size / 24)), field, is_hovered);
                if self.chosen == Some((x, y)) {
                    surface.outline(place, radius::CONTROL * s / 2, 2 * s, theme.accent_soft);
                }
            }
        }
    }

    fn draw_field(&mut self, surface: &mut Surface, place: Rect, field: Field, hovered: bool) {
        const NUMBERS: [Color; 8] = [
            palette::SOFT_PURPLE,
            palette::LIGHT_LAVENDER,
            palette::PLATINUM_WHITE,
            palette::PLATINUM_WHITE,
            palette::ACCENT_PINK,
            palette::ACCENT_PINK,
            palette::ACCENT_PINK,
            palette::ACCENT_PINK,
        ];
        let theme = design::THEME;
        let is_over = matches!(self.board.state, Game::Won | Game::Lost);
        let shows_mine = field.is_mine && (field.is_open || is_over && !field.is_marked);
        let corner = place.width / 6;
        let color = match (field.is_open, hovered && !is_over) {
            (true, _) if field.is_mine => palette::ACCENT_PINK,
            (true, _) => theme.card,
            (false, true) => theme.accent,
            (false, false) => theme.raised,
        };
        surface.rounded(place, corner, color);
        if !field.is_open {
            surface.ring(place, corner, self.kit.scale, palette::PLATINUM_WHITE, 26);
        }
        let middle = |part: i32| {
            let size = place.width * part / 100;
            Rect::new(
                place.x + (place.width - size) / 2,
                place.y + (place.height - size) / 2,
                size,
                size,
            )
        };
        if shows_mine {
            let ball = middle(46);
            surface.rounded(ball, ball.width / 2, theme.text);
        } else if field.is_marked {
            // A small flag.
            let area = middle(52);
            let at = |x: i32, y: i32| {
                Point::new(
                    (area.x * 100 + area.width * x) * PIXEL / 100,
                    (area.y * 100 + area.height * y) * PIXEL / 100,
                )
            };
            let mut path = Path::new();
            path.stroke(at(22, 4), at(22, 100), area.width * PIXEL / 9);
            surface.mask(&path.fill(), 0, 0, theme.text);
            let mut path = Path::new();
            path.move_to(at(22, 0));
            path.line_to(at(96, 28));
            path.line_to(at(22, 58));
            path.close();
            // A wrong mark shows at the end.
            let is_wrong = is_over && !field.is_mine;
            let color = if is_wrong { theme.quiet } else { palette::ACCENT_PINK };
            surface.mask(&path.fill(), 0, 0, color);
        } else if field.is_open && field.count > 0 {
            let size = (place.width * 58 / 100 / self.kit.scale).clamp(8, 28) as u16;
            let color = NUMBERS[usize::from(field.count) - 1];
            let text = format!("{}", field.count);
            self.kit.centered(surface, place, (Weight::Semibold, size), color, &text);
        }
    }
}
