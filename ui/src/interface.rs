use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use luxe_abi::{Key, Modifiers};
use luxe_graphics::{Color, Rect};

use crate::design::{self, radius};
use crate::editing::{Cursor, Edited};
use crate::element::{Element, KeyKind};
use crate::layout::{LABEL_SIZE, Layout, Placed, Scrolling, TOGGLE, font_of};
use crate::scene::{Fonts, Scene, Shape, Weight};
use crate::{TextStyle, Theme};

/// Something that happens in a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Move(i32, i32),
    Leave,
    Press(i32, i32),
    Release(i32, i32),
    Key(Key, Modifiers),
    /// Steps downwards.
    Wheel(i32),
    /// The window became active or stopped being it.
    Active(bool),
}

/// What a field wants from the clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clipboard {
    Copy(String),
    /// [`Interface::paste`] has to follow.
    Paste,
}

/// What Luxe UI remembers between two descriptions of a window: where the mouse
/// is and which control gets the keys. Controls are numbered in reading order.
pub struct Interface {
    pub theme: Theme,
    pub size: (i32, i32),
    pub scale: i32,
    active: bool,
    pointer: Option<(i32, i32)>,
    /// The control that the mouse was pressed on.
    held: Option<usize>,
    focus: Option<usize>,
    /// The focus came from the keyboard, so it has to be visible.
    shows_focus: bool,
    /// Cursor and selection in the focused field.
    cursor: Cursor,
    /// How far the text in the focused field is moved to the left.
    moved: i32,
    /// How far the scrolling part is moved.
    scrolled: i32,
    scrolling: Option<Scrolling>,
    /// The mouse holds the bar at this distance from its top.
    held_bar: Option<i32>,
    clipboard: Option<Clipboard>,
}

const RADIUS: i32 = radius::CONTROL;
const FIELD_PADDING: i32 = 10;

/// The value of a slider for a place of the mouse.
fn slider_value(area: Rect, scale: i32, max: i32, x: i32) -> i32 {
    let knob = 14 * scale;
    let room = (area.width - knob).max(1);
    let at = (x - area.x - knob / 2).clamp(0, room);
    ((i64::from(at) * i64::from(max) + i64::from(room / 2)) / i64::from(room)) as i32
}

impl Interface {
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            size: (0, 0),
            scale: 1,
            active: true,
            pointer: None,
            held: None,
            focus: None,
            shows_focus: false,
            cursor: Cursor::default(),
            moved: 0,
            scrolled: 0,
            scrolling: None,
            held_bar: None,
            clipboard: None,
        }
    }

    /// Finds a place for everything.
    fn place<'a, M>(&mut self, root: &'a Element<M>, fonts: &mut Fonts) -> Vec<Placed<'a, M>> {
        let (scale, scrolled) = (self.scale, self.scrolled);
        let mut layout =
            Layout { placed: Vec::new(), fonts, scale, scrolled, scrolling: None, clip: None };
        layout.place(root, Rect::new(0, 0, self.size.0, self.size.1));
        self.scrolled = layout.scrolled;
        self.scrolling = layout.scrolling;
        layout.placed
    }

    /// Goes back to the start of the scrolling part, for a new page.
    pub fn scroll_to_start(&mut self) {
        self.scrolled = 0;
    }

    /// What the last input wants from the clipboard.
    pub fn take_clipboard(&mut self) -> Option<Clipboard> {
        self.clipboard.take()
    }

    /// Puts text into the focused field. Line ends become spaces.
    pub fn paste<M: Clone>(
        &mut self,
        root: &Element<M>,
        new: &str,
        fonts: &mut Fonts,
    ) -> Option<M> {
        let placed = self.place(root, fonts);
        let focused = placed.iter().filter(|p| p.element.is_control()).nth(self.focus?)?;
        let Element::Field { text, message, .. } = focused.element else { return None };
        let new: String = new.trim_end().chars().map(|c| if c < ' ' { ' ' } else { c }).collect();
        let mut text = text.clone();
        self.cursor.fit(&text);
        self.cursor.insert(&mut text, &new);
        Some(message(text))
    }

    /// The bar of the scrolling part and its handle.
    fn scrollbar(&self) -> Option<Rect> {
        let Scrolling { area, length } = self.scrolling?;
        let s = self.scale;
        let place = Rect::new(area.right() - 5 * s, area.y, 4 * s, area.height);
        design::scrollbar(place, area.height, length, self.scrolled)
    }

    /// Moves the scrolling part so that its handle is at this height.
    fn drag_bar(&mut self, y: i32, held: i32) {
        if let (Some(Scrolling { area, length }), Some(bar)) = (self.scrolling, self.scrollbar()) {
            let room = i64::from((area.height - bar.height).max(1));
            let at = i64::from(y - held - area.y).clamp(0, room);
            self.scrolled = (at * i64::from(length - area.height) / room) as i32;
        }
    }

    /// Moves the scrolling part until a control is visible.
    fn reveal(&mut self, area: Rect) {
        if let Some(scrolling) = self.scrolling {
            let edge = 8 * self.scale;
            let below = (area.bottom() + edge - scrolling.area.bottom()).max(0);
            let above = (scrolling.area.y + edge - area.y).max(0);
            self.scrolled += below - above;
        }
    }

    /// Whether a field gets the keys.
    pub fn is_typing<M>(&mut self, root: &Element<M>, fonts: &mut Fonts) -> bool {
        let Some(focus) = self.focus else { return false };
        let placed = self.place(root, fonts);
        let focused = placed.iter().filter(|p| p.element.is_control()).nth(focus);
        focused.is_some_and(|p| matches!(p.element, Element::Field { .. }))
    }

    /// Whether the mouse is over a field, where the pointer has another shape.
    pub fn is_over_text<M>(&mut self, root: &Element<M>, fonts: &mut Fonts) -> bool {
        let Some((x, y)) = self.pointer else { return false };
        self.place(root, fonts)
            .iter()
            .any(|p| p.is_at(x, y) && matches!(p.element, Element::Field { .. }))
    }

    /// Finds out what an input means. Returns a message for the program, if any.
    pub fn handle<M: Clone>(
        &mut self,
        root: &Element<M>,
        input: Input,
        fonts: &mut Fonts,
    ) -> Option<M> {
        let placed = self.place(root, fonts);
        let controls: Vec<&Placed<M>> = placed.iter().filter(|p| p.element.is_control()).collect();
        // The program may have removed controls since the last input.
        self.held = self.held.filter(|&index| index < controls.len());
        self.focus = self.focus.filter(|&index| index < controls.len());
        let find = |x: i32, y: i32| controls.iter().position(|p| p.is_at(x, y));
        match input {
            Input::Move(x, y) => {
                self.pointer = Some((x, y));
                if let Some(held) = self.held_bar {
                    self.drag_bar(y, held);
                    return None;
                }
                let held = controls.get(self.held?)?;
                match held.element {
                    Element::Slider { max, message, value } => {
                        let new = slider_value(held.area, self.scale, *max, x);
                        (new != *value).then(|| message(new))
                    }
                    Element::Field { text, .. } => {
                        let at = self.cursor_at(held.area, text, x, fonts);
                        self.cursor.move_to(at, true);
                        None
                    }
                    _ => None,
                }
            }
            Input::Leave => {
                self.pointer = None;
                None
            }
            Input::Active(active) => {
                self.active = active;
                None
            }
            Input::Wheel(steps) => {
                if self.scrolling.is_some() {
                    // `place` keeps it inside of the limits.
                    self.scrolled += steps * 60 * self.scale;
                }
                None
            }
            Input::Press(x, y) => {
                self.pointer = Some((x, y));
                if let Some(bar) = self.scrollbar().filter(|bar| {
                    let area = bar.inset(-4 * self.scale);
                    (area.x..area.right()).contains(&x) && (area.y..area.bottom()).contains(&y)
                }) {
                    self.held_bar = Some(y - bar.y);
                    return None;
                }
                self.held = find(x, y);
                self.shows_focus = false;
                if self.focus != self.held {
                    self.moved = 0;
                }
                self.focus = self.held;
                let held = controls.get(self.held?)?;
                if matches!(held.element, Element::Key { .. }) {
                    // Enter must not press the last key of a calculator again.
                    self.focus = None;
                }
                match held.element {
                    Element::Slider { max, message, value } => {
                        let new = slider_value(held.area, self.scale, *max, x);
                        (new != *value).then(|| message(new))
                    }
                    Element::Field { text, .. } => {
                        let at = self.cursor_at(held.area, text, x, fonts);
                        self.cursor = Cursor::new(at);
                        None
                    }
                    _ => None,
                }
            }
            Input::Release(x, y) => {
                self.pointer = Some((x, y));
                if self.held_bar.take().is_some() {
                    return None;
                }
                let held = self.held.take()?;
                if find(x, y) != Some(held) {
                    return None;
                }
                let control = controls[held];
                match control.element {
                    Element::Button { message, .. } | Element::Item { message, .. } => {
                        message.clone()
                    }
                    Element::Toggle { message, .. } | Element::Key { message, .. } => {
                        Some(message.clone())
                    }
                    Element::Choice { options, chosen, message } => {
                        let one = (control.area.width / options.len().max(1) as i32).max(1);
                        let index = ((x - control.area.x) / one) as usize;
                        let index = index.min(options.len().saturating_sub(1));
                        (index != *chosen).then(|| message(index))
                    }
                    _ => None,
                }
            }
            Input::Key(key, modifiers) => {
                if key == Key::Tab {
                    self.move_focus(&controls, modifiers.shift);
                    if let Some(control) = self.focus.map(|index| controls[index])
                        && control.clip.is_some()
                    {
                        self.reveal(control.area);
                    }
                    return None;
                }
                if let (Some(scrolling), Key::PageUp | Key::PageDown) = (self.scrolling, key) {
                    let page = scrolling.area.height * 9 / 10;
                    self.scrolled += if key == Key::PageDown { page } else { -page };
                    return None;
                }
                let control = controls.get(self.focus?)?;
                self.use_key(control.element, key, modifiers)
            }
        }
    }

    fn move_focus<M>(&mut self, controls: &[&Placed<M>], back: bool) {
        let count = controls.len();
        if count == 0 {
            return;
        }
        self.focus = Some(match (self.focus, back) {
            (None, false) => 0,
            (None, true) => count - 1,
            (Some(index), false) => (index + 1) % count,
            (Some(index), true) => (index + count - 1) % count,
        });
        self.shows_focus = true;
        self.moved = 0;
        if let Some(Element::Field { text, .. }) = self.focus.map(|index| controls[index].element) {
            self.cursor = Cursor::all(text);
        }
    }

    fn use_key<M: Clone>(
        &mut self,
        element: &Element<M>,
        key: Key,
        modifiers: Modifiers,
    ) -> Option<M> {
        let is_press = matches!(key, Key::Enter | Key::Character(' '));
        let step = match key {
            Key::Left | Key::Down => -1,
            Key::Right | Key::Up => 1,
            _ => 0,
        };
        match element {
            Element::Button { message, .. } | Element::Item { message, .. } if is_press => {
                message.clone()
            }
            Element::Toggle { message, .. } | Element::Key { message, .. } if is_press => {
                Some(message.clone())
            }
            Element::Choice { options, chosen, message } if step != 0 => {
                let last = options.len().saturating_sub(1);
                let index = chosen.saturating_add_signed(step).min(last);
                (index != *chosen).then(|| message(index))
            }
            Element::Slider { value, max, message } => {
                let new = match key {
                    Key::Home => 0,
                    Key::End => *max,
                    _ => (value + step as i32 * (max / 20).max(1)).clamp(0, *max),
                };
                (new != *value).then(|| message(new))
            }
            Element::Field { text, message, .. } => {
                let mut new = text.clone();
                // A field has one line, so more keys lead to its ends.
                let ends = match key {
                    Key::Home | Key::Up => Some(0),
                    Key::End | Key::Down => Some(new.len()),
                    _ => None,
                };
                if let Some(at) = ends {
                    self.cursor.move_to(at, modifiers.shift);
                    return None;
                }
                match self.cursor.key(&mut new, key, modifiers) {
                    Edited::Changed => {}
                    Edited::Copy { text, .. } => self.clipboard = Some(Clipboard::Copy(text)),
                    Edited::Paste => self.clipboard = Some(Clipboard::Paste),
                    Edited::Moved | Edited::Nothing => {}
                }
                (new != *text).then(|| message(new))
            }
            _ => None,
        }
    }

    /// The place between two characters that is nearest to the mouse.
    fn cursor_at(&self, area: Rect, text: &str, x: i32, fonts: &mut Fonts) -> usize {
        let size = LABEL_SIZE * self.scale as u16;
        let target = x - area.x - FIELD_PADDING * self.scale + self.moved;
        let mut best = (target.abs(), 0);
        for (at, c) in text.char_indices() {
            let end = at + c.len_utf8();
            let width = fonts.regular.measure(&text[..end], size);
            best = best.min(((target - width).abs(), end));
        }
        best.1
    }

    /// Makes the picture of the window.
    pub fn picture<M>(&mut self, root: &Element<M>, fonts: &mut Fonts) -> Scene {
        let placed = self.place(root, fonts);
        let mut scene =
            Scene { size: self.size, background: Some(self.theme.background), shapes: Vec::new() };
        let mut index = 0;
        for item in &placed {
            let control = item.element.is_control().then(|| {
                index += 1;
                index - 1
            });
            if item.clip.is_some_and(|clip| clip.intersect(item.area).is_empty()) {
                continue;
            }
            let over = self.pointer.is_some_and(|(x, y)| item.is_at(x, y));
            let state = State {
                over: control.is_some() && over && (self.held.is_none() || self.held == control),
                held: control.is_some() && self.held == control,
                focused: control.is_some() && self.focus == control && self.active,
            };
            match item.clip {
                None => self.draw(item, state, fonts, &mut scene.shapes),
                Some(clip) => {
                    let mut shapes = Vec::new();
                    self.draw(item, state, fonts, &mut shapes);
                    // The mark for the focus is a little larger than its control.
                    let clip = Rect { x: clip.x - 6, width: clip.width + 12, ..clip };
                    let clipped = shapes
                        .into_iter()
                        .map(|shape| Shape::Clipped { clip, shape: Box::new(shape) });
                    scene.shapes.extend(clipped);
                }
            }
        }
        if let Some(area) = self.scrollbar() {
            let color = if self.held_bar.is_some() { self.theme.quiet } else { self.theme.raised };
            scene.shapes.push(Shape::Box { area, radius: 2 * self.scale, color });
        }
        scene
    }

    fn draw<M>(
        &mut self,
        item: &Placed<M>,
        state: State,
        fonts: &mut Fonts,
        shapes: &mut Vec<Shape>,
    ) {
        let (s, theme, area) = (self.scale, self.theme, item.area);
        let mut fill = |area: Rect, radius: i32, color: Color| {
            shapes.push(Shape::Box { area, radius: radius * s, color });
        };
        // Text in the middle of a height.
        let baseline =
            |area: Rect, size: u16| area.y + (area.height + i32::from(size) * s * 7 / 10) / 2;
        let label = |area: Rect, weight: Weight, color: Color, text: &str| Shape::Text {
            area,
            baseline: baseline(area, LABEL_SIZE),
            size: LABEL_SIZE * s as u16,
            weight,
            color,
            text: text.into(),
        };
        match item.element {
            Element::Text { text, style } => {
                let (size, weight) = font_of(*style);
                shapes.push(Shape::Text {
                    area,
                    baseline: baseline(area, size),
                    size: size * s as u16,
                    weight,
                    color: if *style == TextStyle::Quiet { theme.quiet } else { theme.text },
                    text: text.clone(),
                });
            }
            Element::Button { label: name, primary, message } => {
                let color = match (primary, state.over && !state.held) {
                    (true, false) => theme.accent,
                    (true, true) => theme.accent_soft,
                    (false, false) => theme.surface,
                    (false, true) => theme.raised,
                };
                let enabled = message.is_some();
                fill(area, RADIUS, if enabled { color } else { theme.surface });
                let color = match (enabled, primary) {
                    (false, _) => theme.quiet,
                    (true, true) => theme.on_accent,
                    (true, false) => theme.text,
                };
                let width = fonts.medium.measure(name, LABEL_SIZE * s as u16);
                let x = area.x + (area.width - width) / 2;
                shapes.push(label(Rect { x, width, ..area }, Weight::Medium, color, name));
            }
            Element::Toggle { label: name, on, .. } => {
                let track = Rect::new(
                    area.x,
                    area.y + (area.height - TOGGLE.1 * s) / 2,
                    TOGGLE.0 * s,
                    TOGGLE.1 * s,
                );
                let color = match (on, state.over) {
                    (true, false) => theme.accent,
                    (true, true) => theme.accent_soft,
                    (false, false) => theme.surface,
                    (false, true) => theme.raised,
                };
                fill(track, TOGGLE.1 / 2, color);
                let knob = TOGGLE.1 * s - 6 * s;
                let x = if *on { track.right() - knob - 3 * s } else { track.x + 3 * s };
                let color = if *on { theme.on_accent } else { theme.quiet };
                fill(Rect::new(x, track.y + 3 * s, knob, knob), 8, color);
                let start = track.right() + 10 * s;
                let rest = Rect { x: start, width: area.right() - start, ..area };
                shapes.push(label(rest, Weight::Regular, theme.text, name));
            }
            Element::Choice { options, chosen, .. } => {
                fill(area, RADIUS, theme.surface);
                let one = area.width / options.len().max(1) as i32;
                for (index, name) in options.iter().enumerate() {
                    let part = Rect { x: area.x + one * index as i32, width: one, ..area };
                    let is_chosen = index == *chosen;
                    if is_chosen {
                        let inside = part.inset(3 * s);
                        shapes.push(Shape::Box {
                            area: inside,
                            radius: 6 * s,
                            color: theme.accent,
                        });
                    }
                    let width = fonts.medium.measure(name, LABEL_SIZE * s as u16);
                    let x = part.x + (part.width - width) / 2;
                    let color = if is_chosen { theme.on_accent } else { theme.quiet };
                    shapes.push(label(Rect { x, width, ..part }, Weight::Medium, color, name));
                }
            }
            Element::Slider { value, max, .. } => {
                let knob = 14 * s;
                let track =
                    Rect::new(area.x, area.y + (area.height - 4 * s) / 2, area.width, 4 * s);
                let room = i64::from((area.width - knob).max(0));
                let max = i64::from((*max).max(1));
                let at = (room * i64::from(*value).clamp(0, max) / max) as i32;
                fill(track, 2, theme.surface);
                fill(Rect { width: at + knob / 2, ..track }, 2, theme.accent);
                let color = if state.over || state.held { theme.accent_soft } else { theme.text };
                let y = area.y + (area.height - knob) / 2;
                fill(Rect::new(area.x + at, y, knob, knob), 7, color);
            }
            Element::Progress { value, max } => {
                let max = i64::from((*max).max(1));
                let width = i64::from(area.width) * i64::from(*value).clamp(0, max) / max;
                fill(area, 3, theme.surface);
                if width > 0 {
                    fill(Rect { width: width as i32, ..area }, 3, theme.accent);
                }
            }
            Element::Field { text, hint, .. } => {
                fill(area, RADIUS, theme.surface);
                let size = LABEL_SIZE * s as u16;
                let inside = Rect {
                    x: area.x + FIELD_PADDING * s,
                    width: area.width - 2 * FIELD_PADDING * s,
                    ..area
                };
                let line = baseline(area, LABEL_SIZE);
                let mut x = inside.x;
                let mut caret = None;
                if state.focused {
                    self.cursor.fit(text);
                    let place = fonts.regular.measure(&text[..self.cursor.at], size);
                    // Keep the cursor in view.
                    let furthest = (fonts.regular.measure(text, size) + s - inside.width).max(0);
                    self.moved =
                        self.moved.clamp(place + 2 * s - inside.width, place).clamp(0, furthest);
                    x -= self.moved;
                    caret = Some(Rect::new(x + place, area.y + 7 * s, 2 * s, area.height - 14 * s));
                    let edge =
                        Shape::Outline { area, radius: RADIUS * s, width: s, color: theme.accent };
                    shapes.push(edge);
                    if self.cursor.has_selection() {
                        let range = self.cursor.range();
                        let start = x + fonts.regular.measure(&text[..range.start], size);
                        let end = x + fonts.regular.measure(&text[..range.end], size);
                        let height = area.height - 12 * s;
                        let area = Rect::new(start, area.y + 6 * s, end - start, height);
                        let color = design::SELECTION;
                        shapes.push(Shape::Box {
                            area: area.intersect(inside),
                            radius: 3 * s,
                            color,
                        });
                    }
                }
                let (text, color) =
                    if text.is_empty() { (hint, theme.quiet) } else { (text, theme.text) };
                // One pixel more, for the cursor at the end.
                let area = inside.inset(-s);
                shapes.push(Shape::Typed {
                    area,
                    x,
                    baseline: line,
                    size,
                    color,
                    text: text.clone(),
                });
                if let Some(area) = caret {
                    shapes.push(Shape::Box { area, radius: 0, color: theme.accent_soft });
                }
                return;
            }
            Element::Item { cells, selected, .. } => {
                if *selected || state.over {
                    fill(area, RADIUS, if *selected { design::SELECTION } else { theme.surface });
                }
                let gap = 12 * s;
                let inside = Rect { x: area.x + gap, width: area.width - 2 * gap, ..area };
                let fixed: i32 = cells.iter().map(|cell| cell.width * s).sum();
                let rest = inside.width - fixed - gap * (cells.len() as i32 - 1).max(0);
                let mut x = inside.x;
                for cell in cells {
                    let room = if cell.width == 0 { rest.max(0) } else { cell.width * s };
                    let weight = if cell.quiet { Weight::Regular } else { Weight::Medium };
                    let color = if cell.quiet { theme.quiet } else { theme.text };
                    let mut place = Rect { x, width: room, ..area };
                    if cell.right {
                        let size = LABEL_SIZE * s as u16;
                        let wide = fonts.face(weight).measure(&cell.text, size).min(room);
                        (place.x, place.width) = (x + room - wide, wide);
                    }
                    shapes.push(label(place, weight, color, &cell.text));
                    x += room + gap;
                }
            }
            Element::Key { label: name, kind, .. } => {
                let color = match (kind, state.held, state.over) {
                    (KeyKind::Main, false, false) => theme.accent,
                    (KeyKind::Main, ..) => theme.accent_soft,
                    (KeyKind::Normal, false, false) => theme.surface,
                    (KeyKind::Quiet, false, false) => theme.card,
                    (_, false, true) => theme.raised,
                    (_, true, _) => theme.line,
                };
                fill(area, radius::CARD, color);
                let size = 19;
                let face = fonts.face(Weight::Medium);
                let width = face.measure(name, size * s as u16);
                shapes.push(Shape::Text {
                    area: Rect { x: area.x + (area.width - width) / 2, width, ..area },
                    baseline: baseline(area, size),
                    size: size * s as u16,
                    weight: Weight::Medium,
                    color: if *kind == KeyKind::Main { theme.on_accent } else { theme.text },
                    text: name.clone(),
                });
            }
            Element::Number { text, size, quiet } => {
                let weight = if *size > 30 { Weight::Light } else { Weight::Regular };
                let mut used = *size;
                while used > 13 && fonts.face(weight).measure(text, used * s as u16) > area.width {
                    used -= 1;
                }
                let width = fonts.face(weight).measure(text, used * s as u16).min(area.width);
                shapes.push(Shape::Text {
                    area: Rect { x: area.right() - width, width, ..area },
                    baseline: baseline(area, used),
                    size: used * s as u16,
                    weight,
                    color: if *quiet { theme.quiet } else { theme.text },
                    text: text.clone(),
                });
            }
            Element::Graph { values } => {
                fill(area, RADIUS, theme.background);
                for part in 1..4 {
                    fill(
                        Rect { y: area.y + area.height * part / 4, height: s, ..area },
                        0,
                        theme.line,
                    );
                }
                let area = area.inset(s);
                let color = theme.accent_soft;
                shapes.push(Shape::Graph { area, values: values.clone(), line: 2 * s, color });
            }
            Element::Line => fill(area, 0, theme.line),
            Element::Card(_) => {
                fill(area, radius::CARD, theme.card);
                shapes.push(Shape::Outline {
                    area,
                    radius: radius::CARD * s,
                    width: s,
                    color: theme.line,
                });
            }
            Element::Row { .. } | Element::Column { .. } => {}
            Element::Space(_)
            | Element::Fill
            | Element::Wide(_)
            | Element::Tall(_)
            | Element::Scroll(_) => {}
        }
        if state.focused && self.shows_focus {
            shapes.push(Shape::Outline {
                area: area.inset(-3 * s),
                radius: (RADIUS + 3) * s,
                width: 2 * s,
                color: theme.accent_soft,
            });
        }
    }
}

/// How a control looks right now.
#[derive(Clone, Copy)]
struct State {
    over: bool,
    held: bool,
    focused: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, button, column, row, text};
    use luxe_graphics::{Surface, Typeface};

    #[derive(Clone, Debug, PartialEq)]
    enum Message {
        Press,
        Flip,
        Slide(i32),
        Type(String),
        Choose(usize),
    }

    #[derive(Default)]
    struct Sample {
        on: bool,
        value: i32,
        typed: String,
        chosen: usize,
    }

    impl Sample {
        fn view(&self) -> Element<Message> {
            Element::Column {
                gap: 10,
                padding: 20,
                children: vec![
                    text("Heading", TextStyle::Title),
                    row([
                        button("Press", Message::Press),
                        Element::Fill,
                        button("B", Message::Press),
                    ]),
                    Element::Toggle { label: "Flip".into(), on: self.on, message: Message::Flip },
                    Element::Slider { value: self.value, max: 100, message: Message::Slide },
                    Element::Field {
                        text: self.typed.clone(),
                        hint: "Name".into(),
                        message: Message::Type,
                    },
                    Element::Choice {
                        options: vec!["One".into(), "Two".into()],
                        chosen: self.chosen,
                        message: Message::Choose,
                    },
                    Element::Card(Box::new(column([text("Card", TextStyle::Quiet)]))),
                    Element::Button { label: "Off".into(), primary: true, message: None },
                ],
            }
        }

        fn update(&mut self, message: &Message) {
            match message {
                Message::Press => {}
                Message::Flip => self.on = !self.on,
                Message::Slide(value) => self.value = *value,
                Message::Type(text) => self.typed = text.clone(),
                Message::Choose(index) => self.chosen = *index,
            }
        }
    }

    fn fonts() -> Fonts {
        let load = |name: &str| {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/fonts/source/");
            Typeface::parse(std::fs::read(format!("{folder}{name}")).unwrap()).unwrap()
        };
        Fonts {
            regular: load("Inter-Regular.ttf"),
            medium: load("Inter-Medium.ttf"),
            semibold: load("Inter-SemiBold.ttf"),
            light: load("InterDisplay-Light.ttf"),
        }
    }

    fn setup() -> (Sample, Interface, Fonts) {
        let mut interface = Interface::new(Theme::DARK);
        interface.size = (400, 420);
        (Sample::default(), interface, fonts())
    }

    /// The middle of the control with this number.
    fn control(sample: &Sample, number: usize, fonts: &mut Fonts) -> Rect {
        let view = sample.view();
        let mut ui = Interface::new(Theme::DARK);
        ui.size = (400, 420);
        let placed = ui.place(&view, fonts);
        placed.iter().filter(|p| p.element.is_control()).nth(number).unwrap().area
    }

    fn send(
        sample: &mut Sample,
        interface: &mut Interface,
        fonts: &mut Fonts,
        input: Input,
    ) -> Option<Message> {
        let message = interface.handle(&sample.view(), input, fonts);
        if let Some(message) = &message {
            sample.update(message);
        }
        message
    }

    #[test]
    fn clicks_need_press_and_release_on_the_same_control() {
        let (mut app, mut ui, mut fonts) = setup();
        let area = control(&app, 0, &mut fonts);
        let (x, y) = (area.x + 5, area.y + 5);
        assert_eq!(area.x, 20);
        assert_eq!(control(&app, 1, &mut fonts).right(), 380, "the last button is at the edge");
        assert_eq!(send(&mut app, &mut ui, &mut fonts, Input::Press(x, y)), None);
        let release = send(&mut app, &mut ui, &mut fonts, Input::Release(x, y));
        assert_eq!(release, Some(Message::Press));
        send(&mut app, &mut ui, &mut fonts, Input::Press(x, y));
        assert_eq!(send(&mut app, &mut ui, &mut fonts, Input::Release(x, y + 200)), None);
        let area = control(&app, 5, &mut fonts);
        send(&mut app, &mut ui, &mut fonts, Input::Press(area.right() - 5, area.y + 5));
        send(&mut app, &mut ui, &mut fonts, Input::Release(area.right() - 5, area.y + 5));
        assert_eq!(app.chosen, 1);
    }

    #[test]
    fn sliders_follow_the_mouse() {
        let (mut app, mut ui, mut fonts) = setup();
        let area = control(&app, 3, &mut fonts);
        send(&mut app, &mut ui, &mut fonts, Input::Press(area.x + area.width / 2, area.y + 5));
        assert_eq!(app.value, 50);
        send(&mut app, &mut ui, &mut fonts, Input::Move(5000, -50));
        assert_eq!(app.value, 100);
        send(&mut app, &mut ui, &mut fonts, Input::Release(5000, -50));
        send(&mut app, &mut ui, &mut fonts, Input::Move(area.x, area.y));
        assert_eq!(app.value, 100, "it was let go");
    }

    #[test]
    fn everything_works_with_the_keyboard() {
        let (mut app, mut ui, mut fonts) = setup();
        let mut key = |app: &mut Sample, key: Key| {
            send(app, &mut ui, &mut fonts, Input::Key(key, Modifiers::default()))
        };
        key(&mut app, Key::Tab);
        assert_eq!(key(&mut app, Key::Enter), Some(Message::Press));
        key(&mut app, Key::Tab);
        key(&mut app, Key::Tab);
        key(&mut app, Key::Character(' '));
        assert!(app.on);
        key(&mut app, Key::Tab);
        key(&mut app, Key::End);
        key(&mut app, Key::Left);
        assert_eq!(app.value, 95);
        key(&mut app, Key::Tab);
        for c in "Lüxe".chars() {
            key(&mut app, Key::Character(c));
        }
        key(&mut app, Key::Home);
        key(&mut app, Key::Delete);
        key(&mut app, Key::Right);
        key(&mut app, Key::Backspace);
        assert_eq!(app.typed, "xe");
        key(&mut app, Key::Tab);
        key(&mut app, Key::Right);
        assert_eq!(app.chosen, 1);
        // The last button is disabled, so the first control is next.
        key(&mut app, Key::Tab);
        assert_eq!(key(&mut app, Key::Enter), Some(Message::Press));
    }

    #[test]
    fn long_parts_scroll() {
        let mut fonts = fonts();
        let mut ui = Interface::new(Theme::DARK);
        ui.size = (300, 200);
        let item = |number: usize| Element::Item {
            cells: vec![Cell { text: format!("{number}"), width: 0, right: false, quiet: false }],
            selected: false,
            message: Some(number),
        };
        let list = Element::Column { gap: 0, padding: 0, children: (0..50).map(item).collect() };
        let view = column([text("Top", TextStyle::Heading), Element::Scroll(Box::new(list))]);
        let mut click = |ui: &mut Interface, y: i32| {
            ui.handle(&view, Input::Press(20, y), &mut fonts);
            ui.handle(&view, Input::Release(20, y), &mut fonts)
        };
        assert_eq!(click(&mut ui, 40), Some(0));
        assert_eq!(click(&mut ui, 5), None);
        click(&mut ui, 5);
        ui.handle(&view, Input::Wheel(3), &mut super::tests::fonts());
        assert_eq!(click(&mut ui, 40), Some(5));
        ui.handle(&view, Input::Wheel(1000), &mut super::tests::fonts());
        assert_eq!(click(&mut ui, 195), Some(49));
        // The bar goes back to the start, and the keyboard brings items into view.
        let bar = ui.scrollbar().unwrap();
        ui.handle(&view, Input::Press(bar.x, bar.y + 1), &mut super::tests::fonts());
        ui.handle(&view, Input::Move(bar.x, -500), &mut super::tests::fonts());
        ui.handle(&view, Input::Release(bar.x, 0), &mut super::tests::fonts());
        assert_eq!(click(&mut ui, 40), Some(0));
        for _ in 0..20 {
            ui.handle(
                &view,
                Input::Key(Key::Tab, Modifiers::default()),
                &mut super::tests::fonts(),
            );
        }
        assert!(ui.scrolled > 500);
        let enter = Input::Key(Key::Enter, Modifiers::default());
        assert_eq!(ui.handle(&view, enter, &mut super::tests::fonts()), Some(20));
    }

    #[test]
    fn fields_use_the_clipboard() {
        let (mut app, mut ui, mut fonts) = setup();
        app.typed = "one two".into();
        let control = Modifiers { control: true, ..Default::default() };
        for _ in 0..5 {
            send(&mut app, &mut ui, &mut fonts, Input::Key(Key::Tab, Modifiers::default()));
        }
        // Everything is selected after coming with the keyboard.
        send(&mut app, &mut ui, &mut fonts, Input::Key(Key::Control('x'), control));
        assert_eq!(app.typed, "");
        assert_eq!(ui.take_clipboard(), Some(Clipboard::Copy("one two".into())));
        send(&mut app, &mut ui, &mut fonts, Input::Key(Key::Control('v'), control));
        assert_eq!(ui.take_clipboard(), Some(Clipboard::Paste));
        let message = ui.paste(&app.view(), "a\nb\n", &mut fonts);
        assert_eq!(message, Some(Message::Type("a b".into())));
    }

    #[test]
    fn only_changes_are_drawn_and_the_picture_is_the_same() {
        let (mut app, mut ui, mut fonts) = setup();
        let everything = |scene: &Scene| scene.changes_since(&Scene::default());
        let mut pixels = vec![0; 400 * 420];
        let mut old = ui.picture(&app.view(), &mut fonts);
        old.draw(&mut Surface::new(&mut pixels, 400, 420).unwrap(), &mut fonts, &everything(&old));
        let mut random = 17u64;
        let mut drawn = 0i64;
        for _ in 0..300 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let value = (random >> 32) as i32 & 0xff_ffff;
            let (x, y) = (value % 400, value / 400 % 420);
            let input = match value % 6 {
                5 => Input::Wheel(1),
                0 => Input::Press(x, y),
                1 => Input::Release(x, y),
                2 => Input::Key(Key::Tab, Modifiers::default()),
                3 => Input::Key(Key::Character('g'), Modifiers::default()),
                _ => Input::Move(x, y),
            };
            send(&mut app, &mut ui, &mut fonts, input);
            let new = ui.picture(&app.view(), &mut fonts);
            let damage = new.changes_since(&old);
            drawn += damage.parts().iter().map(|r| i64::from(r.width * r.height)).sum::<i64>();
            new.draw(&mut Surface::new(&mut pixels, 400, 420).unwrap(), &mut fonts, &damage);
            let mut complete = vec![0; 400 * 420];
            let mut surface = Surface::new(&mut complete, 400, 420).unwrap();
            new.draw(&mut surface, &mut fonts, &everything(&new));
            assert!(pixels == complete, "a part was not drawn again");
            old = new;
        }
        assert!(drawn / 300 < 400 * 420 / 8, "too much was drawn: {}", drawn / 300);
    }
}
