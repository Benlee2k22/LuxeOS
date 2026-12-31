//! Things that programs with their own drawing share: icons, buttons, menus and
//! dialogs. The desktop service decides about windows, this is only their inside.

use alloc::string::String;
use alloc::vec::Vec;

use luxe_graphics::{Bitmap, Rect, Shadow, Surface, palette};
use luxe_sdk::abi::{Key, Modifiers};
use luxe_sdk::{Error, files};
use luxe_ui::design::{self, HOVER, SELECTED, radius};
use luxe_ui::editing::{Cursor, Edited};
use luxe_ui::{Fonts, Weight};
use luxe_window::{Action, load_fonts};

use crate::settings::icon_path;

/// Fonts and icons, together with the scale of the window.
pub struct Kit {
    pub fonts: Fonts,
    icons: Vec<(String, i32, Bitmap)>,
    /// Icons that are in no file.
    pictures: Vec<(String, Bitmap)>,
    pub scale: i32,
    shadow: Option<(i32, Shadow)>,
}

impl Kit {
    pub fn new() -> Result<Self, Error> {
        Ok(Self {
            fonts: load_fonts()?,
            icons: Vec::new(),
            pictures: Vec::new(),
            scale: 1,
            shadow: None,
        })
    }

    /// Adds an icon under a name, or replaces it.
    pub fn add_picture(&mut self, name: &str, picture: Bitmap) {
        self.pictures.retain(|(other, _)| other != name);
        self.icons.retain(|(other, ..)| other != name);
        self.pictures.push((name.into(), picture));
    }

    pub fn has_picture(&self, name: &str) -> bool {
        self.pictures.iter().any(|(other, _)| other == name)
    }

    /// Draws an icon in the middle of an area.
    pub fn icon(&mut self, surface: &mut Surface, name: &str, area: Rect, size: i32, opacity: u8) {
        let size = size * self.scale;
        let known = self.icons.iter().position(|(n, there, _)| n == name && *there == size);
        let index = known.unwrap_or_else(|| {
            let file;
            let picture = match self.pictures.iter().find(|(other, _)| other == name) {
                Some((_, picture)) => picture,
                None => {
                    let data = files::read(&icon_path(name)).unwrap_or_default();
                    file = Bitmap::decode(&data).unwrap_or_default();
                    &file
                }
            };
            let picture =
                if picture.width > 0 { picture.scaled(size, size) } else { Bitmap::default() };
            self.icons.push((name.into(), size, picture));
            self.icons.len() - 1
        });
        let (x, y) = (area.x + (area.width - size) / 2, area.y + (area.height - size) / 2);
        surface.bitmap(&self.icons[index].2, x, y, opacity);
    }

    pub fn label(
        &mut self,
        surface: &mut Surface,
        area: Rect,
        (weight, size): (Weight, u16),
        color: luxe_graphics::Color,
        text: &str,
    ) {
        let font = (weight, size * self.scale as u16);
        design::label(surface, &mut self.fonts, area, font, color, text);
    }

    pub fn centered(
        &mut self,
        surface: &mut Surface,
        area: Rect,
        (weight, size): (Weight, u16),
        color: luxe_graphics::Color,
        text: &str,
    ) {
        let font = (weight, size * self.scale as u16);
        design::centered(surface, &mut self.fonts, area, font, color, text);
    }

    /// Width of a text, before scaling.
    pub fn width(&mut self, text: &str, (weight, size): (Weight, u16)) -> i32 {
        self.fonts.face(weight).measure(text, size * self.scale as u16) / self.scale + 1
    }

    /// A surface above everything else in the window.
    fn floating(&mut self, surface: &mut Surface, area: Rect) {
        let (s, theme) = (self.scale, design::THEME);
        if self.shadow.as_ref().is_none_or(|(scale, _)| *scale != s) {
            self.shadow = Some((s, Shadow::new(26 * s, 130)));
        }
        let corner = radius::MENU * s;
        if let Some((_, shadow)) = &self.shadow {
            shadow.draw(surface, area.moved(0, 6 * s), area.inset(corner));
        }
        surface.rounded(area, corner, theme.card);
        surface.ring(area, corner, s, palette::LIGHT_LAVENDER, 70);
    }

    /// A button with a text or an icon whose name starts with `line-`.
    pub fn button(&mut self, surface: &mut Surface, button: &Button, state: State) {
        let (s, theme) = (self.scale, design::THEME);
        let area = button.area;
        let is_icon = button.label.starts_with("line-");
        if is_icon {
            if state.hovered && button.enabled {
                design::highlight(surface, area, radius::CONTROL * s, HOVER);
            }
            let opacity = if button.enabled { 235 } else { 70 };
            return self.icon(surface, &button.label, area, 20, opacity);
        }
        let color = match (button.primary && button.enabled, state.hovered && button.enabled) {
            (true, false) => theme.accent,
            (true, true) => theme.accent_soft,
            (false, true) => theme.raised,
            (false, false) => theme.surface,
        };
        surface.rounded(area, radius::CONTROL * s, color);
        if state.focused {
            surface.outline(
                area.inset(-3 * s),
                (radius::CONTROL + 3) * s,
                2 * s,
                theme.accent_soft,
            );
        }
        let color = if button.enabled { theme.text } else { theme.quiet };
        self.centered(surface, area, (Weight::Medium, 14), color, &button.label);
    }
}

pub struct Button {
    pub area: Rect,
    pub label: String,
    pub primary: bool,
    pub enabled: bool,
}

#[derive(Clone, Copy, Default)]
pub struct State {
    pub hovered: bool,
    pub focused: bool,
}

/// What an input has led to in a menu or dialog.
pub enum Reply<T> {
    Nothing,
    /// It looks different now.
    Changed,
    Chosen(T),
    /// Somebody wants to go on without it.
    Dismissed,
}

/// A menu inside of a window, for the right mouse button.
pub struct Popup<T> {
    area: Rect,
    scale: i32,
    /// `None` is a line between groups.
    items: Vec<Option<(String, T)>>,
    chosen: Option<usize>,
    /// The mouse button that opened it may still be down.
    is_fresh: bool,
}

const ITEM: i32 = 34;
const GAP: i32 = 9;
const PADDING: i32 = 7;

impl<T: Clone> Popup<T> {
    pub fn new(
        kit: &mut Kit,
        items: Vec<Option<(String, T)>>,
        (x, y): (i32, i32),
        window: (i32, i32),
    ) -> Self {
        let s = kit.scale;
        let font = (Weight::Regular, 14);
        let widest = items.iter().flatten().map(|(name, _)| kit.width(name, font)).max();
        let width = (widest.unwrap_or(0) + 60).max(170) * s;
        let height = items.iter().map(|item| if item.is_some() { ITEM } else { GAP }).sum::<i32>();
        let height = (height + 2 * PADDING) * s;
        let edge = 6 * s;
        let area = Rect::new(
            x.min(window.0 - width - edge).max(edge),
            y.min(window.1 - height - edge).max(edge),
            width,
            height,
        );
        Self { area, scale: s, items, chosen: None, is_fresh: true }
    }

    fn places(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        let (s, padding) = (self.scale, PADDING * self.scale);
        let mut y = self.area.y + padding;
        self.items.iter().enumerate().map(move |(index, item)| {
            let height = if item.is_some() { ITEM } else { GAP } * s;
            y += height;
            let width = self.area.width - 2 * padding;
            (index, Rect::new(self.area.x + padding, y - height, width, height))
        })
    }

    fn choice(&self) -> Reply<T> {
        let item = self.chosen.and_then(|index| self.items[index].as_ref());
        item.map_or(Reply::Nothing, |(_, choice)| Reply::Chosen(choice.clone()))
    }

    pub fn pointer(&mut self, x: i32, y: i32, action: Action) -> Reply<T> {
        let new = self
            .places()
            .find(|(index, place)| self.items[*index].is_some() && place.contains(x, y))
            .map(|(index, _)| index);
        let has_changed = core::mem::replace(&mut self.chosen, new) != new;
        match action {
            Action::Press(_) if !self.area.contains(x, y) => Reply::Dismissed,
            Action::Press(_) => {
                self.is_fresh = false;
                Reply::Nothing
            }
            // Holding the button and letting go over an item works as well.
            Action::Release(_) if !self.is_fresh || self.chosen.is_some() => self.choice(),
            Action::Release(_) => {
                self.is_fresh = false;
                Reply::Nothing
            }
            _ if has_changed => Reply::Changed,
            _ => Reply::Nothing,
        }
    }

    pub fn key(&mut self, key: Key) -> Reply<T> {
        let count = self.items.len();
        match key {
            Key::Escape => Reply::Dismissed,
            Key::Enter => self.choice(),
            Key::Down | Key::Up if self.items.iter().any(Option::is_some) => {
                let step = if key == Key::Down { 1 } else { count - 1 };
                let mut index = self.chosen.unwrap_or(if key == Key::Down { count - 1 } else { 0 });
                loop {
                    index = (index + step) % count;
                    if self.items[index].is_some() {
                        break;
                    }
                }
                self.chosen = Some(index);
                Reply::Changed
            }
            _ => Reply::Nothing,
        }
    }

    pub fn draw(&self, surface: &mut Surface, kit: &mut Kit) {
        let s = self.scale;
        kit.floating(surface, self.area);
        for (index, place) in self.places() {
            let Some((name, _)) = &self.items[index] else {
                let line = Rect { y: place.y + place.height / 2, height: s, ..place };
                surface.fill(line, design::THEME.line);
                continue;
            };
            if self.chosen == Some(index) {
                design::highlight(surface, place, radius::CONTROL * s, SELECTED);
            }
            let text = Rect { x: place.x + 12 * s, width: place.width - 24 * s, ..place };
            kit.label(surface, text, (Weight::Regular, 14), design::THEME.text, name);
        }
    }
}

/// A question in the middle of the window. Nothing else reacts meanwhile.
pub struct Dialog<T> {
    title: String,
    text: String,
    /// A line to type, with the cursor in it.
    pub field: Option<(String, Cursor)>,
    /// The first one is what Enter does.
    buttons: Vec<(String, T)>,
    hovered: Option<usize>,
    focus: usize,
    /// Shown instead of the text, such as "This name is taken".
    pub problem: String,
}

const DIALOG: (i32, i32) = (400, 164);

impl<T: Clone> Dialog<T> {
    pub fn new(title: &str, text: &str, buttons: Vec<(&str, T)>) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            field: None,
            buttons: buttons.into_iter().map(|(name, choice)| (name.into(), choice)).collect(),
            hovered: None,
            focus: 0,
            problem: String::new(),
        }
    }

    /// Asks for a line of text. The part before the ending is selected.
    pub fn with_field(mut self, text: &str) -> Self {
        let end = text.rfind('.').filter(|&at| at > 0).unwrap_or(text.len());
        self.field = Some((text.into(), Cursor { at: end, anchor: 0 }));
        self
    }

    pub fn typed(&self) -> &str {
        self.field.as_ref().map_or("", |(text, _)| text.trim())
    }

    fn area(&self, kit: &Kit, window: (i32, i32)) -> Rect {
        let s = kit.scale;
        let height = DIALOG.1 + if self.field.is_some() { 48 } else { 0 };
        let (width, height) = ((DIALOG.0 * s).min(window.0 - 16 * s), height * s);
        Rect::new((window.0 - width) / 2, ((window.1 - height) / 2).max(0), width, height)
    }

    fn places(&self, kit: &mut Kit, window: (i32, i32)) -> Vec<Rect> {
        let (area, s) = (self.area(kit, window), kit.scale);
        let mut right = area.right() - 20 * s;
        let mut places = Vec::new();
        for (name, _) in &self.buttons {
            let width = (kit.width(name, (Weight::Medium, 14)) + 32) * s;
            places.push(Rect::new(right - width, area.bottom() - 54 * s, width, 34 * s));
            right -= width + 10 * s;
        }
        places
    }

    pub fn pointer(
        &mut self,
        kit: &mut Kit,
        window: (i32, i32),
        (x, y, action): (i32, i32, Action),
    ) -> Reply<T> {
        let new = self.places(kit, window).iter().position(|place| place.contains(x, y));
        let has_changed = core::mem::replace(&mut self.hovered, new) != new;
        match (action, new) {
            (Action::Release(0), Some(index)) => Reply::Chosen(self.buttons[index].1.clone()),
            _ if has_changed => Reply::Changed,
            _ => Reply::Nothing,
        }
    }

    pub fn key(&mut self, key: Key, modifiers: Modifiers) -> Reply<T> {
        match key {
            Key::Escape => return Reply::Dismissed,
            Key::Enter => return Reply::Chosen(self.buttons[self.focus].1.clone()),
            Key::Tab => {
                let count = self.buttons.len();
                let step = if modifiers.shift { count - 1 } else { 1 };
                self.focus = (self.focus + step) % count;
                return Reply::Changed;
            }
            _ => {}
        }
        let Some((text, cursor)) = &mut self.field else { return Reply::Nothing };
        let ends = match key {
            Key::Home => Some(0),
            Key::End => Some(text.len()),
            _ => None,
        };
        if let Some(at) = ends {
            cursor.move_to(at, modifiers.shift);
            return Reply::Changed;
        }
        match cursor.key(text, key, modifiers) {
            Edited::Nothing | Edited::Paste => Reply::Nothing,
            _ => {
                self.problem.clear();
                Reply::Changed
            }
        }
    }

    pub fn draw(&self, surface: &mut Surface, kit: &mut Kit, window: (i32, i32)) {
        let (s, theme) = (kit.scale, design::THEME);
        surface.tint(surface.bounds(), palette::BACKGROUND_BLACK, 130);
        let area = self.area(kit, window);
        kit.floating(surface, area);
        let line = |y: i32, height: i32| {
            Rect::new(area.x + 24 * s, area.y + y * s, area.width - 48 * s, height * s)
        };
        kit.label(surface, line(20, 28), (Weight::Semibold, 17), theme.text, &self.title);
        let (text, color) = match self.problem.as_str() {
            "" => (&self.text, theme.quiet),
            _ => (&self.problem, palette::ACCENT_PINK),
        };
        kit.label(surface, line(52, 28), (Weight::Regular, 14), color, text);
        if let Some((text, cursor)) = &self.field {
            draw_field(surface, kit, line(90, 34), (text, Some(*cursor)), "");
        }
        for (index, area) in self.places(kit, window).into_iter().enumerate() {
            let label = self.buttons[index].0.clone();
            let button = Button { area, label, primary: index == 0, enabled: true };
            let focused = self.focus == index && index > 0;
            kit.button(surface, &button, State { hovered: self.hovered == Some(index), focused });
        }
    }
}

/// A line of text to type, with its cursor if it gets the keys.
pub fn draw_field(
    surface: &mut Surface,
    kit: &mut Kit,
    area: Rect,
    (text, cursor): (&str, Option<Cursor>),
    hint: &str,
) {
    let (s, theme) = (kit.scale, design::THEME);
    surface.rounded(area, radius::CONTROL * s, theme.surface);
    let inside = Rect { x: area.x + 10 * s, width: area.width - 20 * s, ..area };
    if let Some(cursor) = cursor {
        surface.outline(area, radius::CONTROL * s, s, theme.accent);
        let size = 14 * s as u16;
        let clip = surface.clip();
        surface.set_clip(clip.intersect(inside.inset(-2 * s)));
        let face = &mut kit.fonts.regular;
        let mut place = |at: usize| face.measure(&text[..at.min(text.len())], size);
        // The cursor stays in view.
        let moved = (place(cursor.at) + 2 * s - inside.width).max(0);
        let x = inside.x - moved;
        let range = cursor.range();
        let (start, end) = (place(range.start), place(range.end));
        let mark = Rect::new(x + start, area.y + 6 * s, end - start, area.height - 12 * s);
        let caret = Rect::new(x + place(cursor.at), area.y + 7 * s, 2 * s, area.height - 14 * s);
        surface.rounded(mark, 3 * s, design::SELECTION);
        let baseline = area.y + (area.height + 10 * s) / 2;
        surface.write((face, size), (x, baseline), theme.text, text);
        surface.fill(caret, theme.accent_soft);
        surface.set_clip(clip);
    } else {
        let (text, color) = if text.is_empty() { (hint, theme.quiet) } else { (text, theme.text) };
        kit.label(surface, inside, (Weight::Regular, 14), color, text);
    }
}
