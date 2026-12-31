//! Decides where windows are and what the mouse does to them.
//!
//! Knows nothing about drawing or programs, so all of it runs in ordinary
//! tests. The compositor compares the windows before and after each event.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

use luxe_graphics::Rect;

/// Height of the title bar and width of the edge, before scaling.
pub const TITLE: i32 = 42;
pub const EDGE: i32 = 1;
/// Width of each button in the title bar.
pub const BUTTON: i32 = 44;
/// How far around the edge the mouse can grab it.
const GRAB: i32 = 5;
/// How much of a window always stays on the screen.
const KEEP: i32 = 80;
/// A press only becomes a drag after this distance.
const SLACK: i32 = 4;
/// Two clicks within this time are a double click, in microseconds.
const DOUBLE_CLICK: u64 = 400_000;

pub type WindowId = u64;

/// The sides of a window that a drag moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sides {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Content,
    Title,
    Minimize,
    Maximize,
    Close,
    Edge(Sides),
}

/// Where a window sits, if it is not free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Full,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub id: WindowId,
    /// Everything, including title bar and edge.
    pub frame: Rect,
    pub place: Option<Place>,
    pub minimized: bool,
    /// Where to go back to from a place.
    free_frame: Rect,
    /// Smallest frame.
    min: (i32, i32),
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    /// Pressed on a title bar. Moves once the mouse has left the spot.
    Move {
        id: WindowId,
        start: (i32, i32),
        offset: (i32, i32),
        moving: bool,
    },
    Resize {
        id: WindowId,
        start: (i32, i32),
        frame: Rect,
        sides: Sides,
    },
    Button {
        id: WindowId,
        part: Part,
    },
}

/// What a click asks for that the manager cannot do itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// The press belongs to the contents of this window.
    Content(WindowId),
    /// The press hit the empty desktop.
    Desktop,
    Close(WindowId),
}

pub struct Manager {
    screen: Rect,
    scale: i32,
    /// From bottom to top.
    windows: Vec<Window>,
    next_id: WindowId,
    drag: Option<Drag>,
    pointer: (i32, i32),
    last_click: (u64, WindowId),
}

impl Manager {
    pub fn new(screen: Rect, scale: i32) -> Self {
        Self {
            screen,
            scale,
            windows: Vec::new(),
            next_id: 1,
            drag: None,
            pointer: (screen.width / 2, screen.height / 2),
            last_click: (0, 0),
        }
    }

    /// Goes on with another size of the screen. All windows stay within reach.
    pub fn set_screen(&mut self, screen: Rect, scale: i32) {
        self.drag = None;
        let old = core::mem::replace(&mut self.scale, scale);
        self.screen = screen;
        // The same size for the eye, even if there are more pixels.
        let scaled = |length: i32| length * scale / old;
        let fit = |frame: Rect| {
            let Rect { x, y, width, height } = frame;
            let frame = Rect::new(scaled(x), scaled(y), scaled(width), scaled(height));
            let (width, height) = (frame.width.min(screen.width), frame.height.min(screen.height));
            let x = frame.x.clamp(screen.x, screen.right() - width);
            let y = frame.y.clamp(screen.y, screen.bottom() - height);
            Rect::new(x, y, width, height)
        };
        let places = [Place::Full, Place::Left, Place::Right].map(|p| (p, self.area_of(p)));
        for window in &mut self.windows {
            window.free_frame = fit(window.free_frame);
            window.min = (scaled(window.min.0), scaled(window.min.1));
            let place = places.iter().find(|(place, _)| Some(*place) == window.place);
            window.frame = place.map_or_else(|| fit(window.frame), |(_, area)| *area);
        }
    }

    pub fn windows(&self) -> &[Window] {
        &self.windows
    }

    pub fn find(&self, id: WindowId) -> Option<&Window> {
        self.windows.iter().find(|window| window.id == id)
    }

    fn find_mut(&mut self, id: WindowId) -> Option<&mut Window> {
        self.windows.iter_mut().find(|window| window.id == id)
    }

    /// The window that gets the keys: the highest one on the screen.
    pub fn active(&self) -> Option<WindowId> {
        self.windows.iter().rev().find(|window| !window.minimized).map(|window| window.id)
    }

    /// The part of a frame that belongs to the program.
    pub fn content(&self, frame: Rect) -> Rect {
        let (edge, title) = (EDGE * self.scale, TITLE * self.scale);
        Rect::new(
            frame.x + edge,
            frame.y + title,
            (frame.width - 2 * edge).max(1),
            (frame.height - title - edge).max(1),
        )
    }

    fn frame_size(&self, width: i32, height: i32) -> (i32, i32) {
        (width + 2 * EDGE * self.scale, height + (TITLE + EDGE) * self.scale)
    }

    /// Adds a window on top, for contents of this size.
    pub fn open(&mut self, size: (i32, i32), min: (i32, i32)) -> WindowId {
        let (width, height) = self.frame_size(size.0, size.1);
        let margin = 24 * self.scale;
        let min = self.frame_size(min.0, min.1);
        let min = (min.0.min(self.screen.width), min.1.min(self.screen.height));
        let width = width.min(self.screen.width - 2 * margin).max(min.0);
        let height = height.min(self.screen.height - 2 * margin).max(min.1);
        let mut frame = Rect::new(
            self.screen.x + (self.screen.width - width) / 2,
            self.screen.y + (self.screen.height - height) / 2,
            width,
            height,
        );
        // Do not cover the title bar of another window exactly.
        let step = 32 * self.scale;
        for _ in 0..20 {
            let taken = |w: &Window| {
                (w.frame.x - frame.x).abs() < step / 2 && (w.frame.y - frame.y).abs() < step / 2
            };
            if !self.windows.iter().any(taken) {
                break;
            }
            frame = frame.moved(step, step);
            if !self.screen.contains_rect(frame) {
                frame.x = self.screen.x + margin + (frame.x - self.screen.x) % (4 * step);
                frame.y = self.screen.y + margin;
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        self.windows.push(Window {
            id,
            frame,
            place: None,
            minimized: false,
            free_frame: frame,
            min,
        });
        id
    }

    pub fn close(&mut self, id: WindowId) {
        self.windows.retain(|window| window.id != id);
        let dragged = match self.drag {
            Some(Drag::Move { id, .. } | Drag::Resize { id, .. } | Drag::Button { id, .. }) => id,
            None => return,
        };
        if dragged == id {
            self.drag = None;
        }
    }

    /// Brings a window to the top and back to the screen.
    pub fn raise(&mut self, id: WindowId) {
        if let Some(index) = self.windows.iter().position(|window| window.id == id) {
            let mut window = self.windows.remove(index);
            window.minimized = false;
            self.windows.push(window);
        }
    }

    pub fn minimize(&mut self, id: WindowId) {
        if let Some(index) = self.windows.iter().position(|window| window.id == id) {
            let mut window = self.windows.remove(index);
            window.minimized = true;
            // Others come first when somebody switches windows.
            self.windows.insert(0, window);
        }
    }

    /// Goes to the window at the bottom, so that repeating it reaches all.
    pub fn switch(&mut self) {
        if let Some(window) = self.windows.first() {
            self.raise(window.id);
        }
    }

    fn area_of(&self, place: Place) -> Rect {
        let half = self.screen.width / 2;
        match place {
            Place::Full => self.screen,
            Place::Left => Rect { width: half, ..self.screen },
            Place::Right => {
                Rect { x: self.screen.x + half, width: self.screen.width - half, ..self.screen }
            }
        }
    }

    /// Puts a window in a place, or lets it go back to where it was.
    pub fn arrange(&mut self, id: WindowId, place: Option<Place>) {
        let area = place.map(|place| self.area_of(place));
        let Some(window) = self.find_mut(id) else { return };
        if window.place.is_none() {
            window.free_frame = window.frame;
        }
        window.place = place;
        window.frame = area.unwrap_or(window.free_frame);
    }

    pub fn toggle_full(&mut self, id: WindowId) {
        let full = self.find(id).is_some_and(|window| window.place == Some(Place::Full));
        self.arrange(id, (!full).then_some(Place::Full));
    }

    /// Finds the window and the part under a point.
    pub fn at(&self, x: i32, y: i32) -> Option<(WindowId, Part)> {
        let window =
            self.windows.iter().rev().filter(|window| !window.minimized).find(|window| {
                let grab = if window.place.is_none() { GRAB * self.scale } else { 0 };
                window.frame.inset(-grab).contains(x, y)
            })?;
        Some((window.id, self.part(window, x, y)))
    }

    fn part(&self, window: &Window, x: i32, y: i32) -> Part {
        let frame = window.frame;
        if window.place.is_none() {
            // Corners are larger, because they are harder to hit.
            let inside = 2 * self.scale;
            let corner = 14 * self.scale;
            let near = |distance: i32, limit: i32| distance < limit;
            let (left, right) = (x - frame.x, frame.right() - 1 - x);
            let (top, bottom) = (y - frame.y, frame.bottom() - 1 - y);
            let on_edge = [left, right, top, bottom].iter().any(|&d| near(d, inside));
            if on_edge {
                return Part::Edge(Sides {
                    left: near(left, corner) && left <= right,
                    right: near(right, corner) && right < left,
                    top: near(top, corner) && top <= bottom,
                    bottom: near(bottom, corner) && bottom < top,
                });
            }
        }
        if y >= frame.y + TITLE * self.scale {
            return Part::Content;
        }
        match (frame.right() - 1 - x) / (BUTTON * self.scale) {
            0 => Part::Close,
            1 => Part::Maximize,
            2 => Part::Minimize,
            _ => Part::Title,
        }
    }

    /// The button in a title bar that the mouse points at, unless something
    /// else is being dragged.
    pub fn hovered(&self) -> Option<(WindowId, Part)> {
        let found = self.at(self.pointer.0, self.pointer.1)?;
        let is_button = matches!(found.1, Part::Close | Part::Maximize | Part::Minimize);
        let allowed = match self.drag {
            None => true,
            Some(Drag::Button { id, part }) => (id, part) == found,
            Some(_) => false,
        };
        (is_button && allowed).then_some(found)
    }

    /// The sides that the mouse moves or could move, for the shape of the pointer.
    pub fn grabbed_sides(&self) -> Option<Sides> {
        match self.drag {
            Some(Drag::Resize { sides, .. }) => Some(sides),
            Some(_) => None,
            None => match self.at(self.pointer.0, self.pointer.1) {
                Some((_, Part::Edge(sides))) => Some(sides),
                _ => None,
            },
        }
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self.drag, Some(Drag::Move { moving: true, .. } | Drag::Resize { .. }))
    }

    /// The left button was pressed. `now` is in microseconds.
    pub fn press(&mut self, x: i32, y: i32, now: u64) -> Outcome {
        self.pointer = (x, y);
        let Some((id, part)) = self.at(x, y) else { return Outcome::Desktop };
        self.raise(id);
        let Some(window) = self.find(id) else { return Outcome::Nothing };
        let frame = window.frame;
        let double =
            now.saturating_sub(self.last_click.0) < DOUBLE_CLICK && self.last_click.1 == id;
        self.last_click = (0, 0);
        self.drag = Some(match part {
            Part::Content => return Outcome::Content(id),
            Part::Title if double => {
                self.toggle_full(id);
                return Outcome::Nothing;
            }
            Part::Title => {
                self.last_click = (now, id);
                Drag::Move { id, start: (x, y), offset: (x - frame.x, y - frame.y), moving: false }
            }
            Part::Edge(sides) => Drag::Resize { id, start: (x, y), frame, sides },
            part => Drag::Button { id, part },
        });
        Outcome::Nothing
    }

    /// The mouse was moved.
    pub fn motion(&mut self, x: i32, y: i32) {
        self.pointer = (x, y);
        match self.drag {
            Some(Drag::Move { id, start, mut offset, moving }) => {
                let far = (x - start.0).abs().max((y - start.1).abs()) >= SLACK * self.scale;
                if !moving && !far {
                    return;
                }
                let (scale, screen) = (self.scale, self.screen);
                let Some(window) = self.find_mut(id) else { return };
                if window.place.take().is_some() {
                    // Take the window off its place and keep the mouse at the
                    // same part of the title bar.
                    let old = window.frame;
                    window.frame = window.free_frame;
                    offset.0 = offset.0 * window.frame.width / old.width.max(1);
                }
                let keep = KEEP * scale;
                window.frame.x = (x - offset.0)
                    .clamp(screen.x + keep - window.frame.width, screen.right() - keep);
                window.frame.y = (y - offset.1).clamp(screen.y, screen.bottom() - TITLE * scale);
                self.last_click = (0, 0);
                self.drag = Some(Drag::Move { id, start, offset, moving: true });
            }
            Some(Drag::Resize { id, start, frame, sides }) => {
                let (scale, screen, keep) = (self.scale, self.screen, KEEP * self.scale);
                let Some(window) = self.find_mut(id) else { return };
                let (dx, dy) = (x - start.0, y - start.1);
                let mut new = frame;
                if sides.right {
                    new.width = (frame.width + dx).max(window.min.0);
                }
                if sides.left {
                    new.width = (frame.width - dx).max(window.min.0);
                    // The title bar must stay in reach, also when most of the
                    // window is outside of the screen.
                    new.width = new.width.max(frame.right() - (screen.right() - keep).max(frame.x));
                    new.x = frame.right() - new.width;
                }
                if sides.bottom {
                    new.height = (frame.height + dy).max(window.min.1);
                }
                if sides.top {
                    let highest = frame.bottom() - screen.y;
                    new.height = (frame.height - dy).min(highest).max(window.min.1);
                    let lowest = (screen.bottom() - TITLE * scale).max(frame.y);
                    new.height = new.height.max(frame.bottom() - lowest);
                    new.y = frame.bottom() - new.height;
                }
                window.frame = new;
            }
            Some(Drag::Button { .. }) | None => {}
        }
    }

    /// Where a dragged window would go if it was released now.
    pub fn preview(&self) -> Option<Rect> {
        self.target().map(|place| self.area_of(place))
    }

    fn target(&self) -> Option<Place> {
        let Some(Drag::Move { moving: true, .. }) = self.drag else { return None };
        let (x, y) = self.pointer;
        let near = 6 * self.scale;
        if x < self.screen.x + near {
            Some(Place::Left)
        } else if x >= self.screen.right() - near {
            Some(Place::Right)
        } else if y < self.screen.y + near / 2 {
            Some(Place::Full)
        } else {
            None
        }
    }

    /// The left button was released.
    pub fn release(&mut self, x: i32, y: i32) -> Outcome {
        self.motion(x, y);
        let target = self.target();
        match self.drag.take() {
            Some(Drag::Move { id, moving: true, start, offset }) => {
                if target.is_some() {
                    // Going back should lead to where the drag began.
                    let origin = (start.0 - offset.0, start.1 - offset.1);
                    if let Some(window) = self.find_mut(id) {
                        (window.frame.x, window.frame.y) = origin;
                    }
                    self.arrange(id, target);
                }
            }
            Some(Drag::Button { id, part }) if self.at(x, y) == Some((id, part)) => match part {
                Part::Close => return Outcome::Close(id),
                Part::Maximize => self.toggle_full(id),
                Part::Minimize => self.minimize(id),
                _ => {}
            },
            _ => {}
        }
        Outcome::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 1000, 700);

    fn manager() -> (Manager, WindowId) {
        let mut m = Manager::new(SCREEN, 1);
        let id = m.open((400, 300), (200, 100));
        (m, id)
    }

    fn frame(m: &Manager, id: WindowId) -> Rect {
        m.find(id).unwrap().frame
    }

    fn drag(m: &mut Manager, from: (i32, i32), to: (i32, i32)) {
        assert_eq!(m.press(from.0, from.1, 0), Outcome::Nothing);
        m.motion((from.0 + to.0) / 2, (from.1 + to.1) / 2);
        m.release(to.0, to.1);
    }

    #[test]
    fn new_windows_fit_and_do_not_hide_each_other() {
        let mut m = Manager::new(SCREEN, 1);
        let mut corners = Vec::new();
        for _ in 0..15 {
            let id = m.open((600, 400), (10, 10));
            let f = frame(&m, id);
            assert!(SCREEN.contains_rect(f));
            corners.push((f.x, f.y));
        }
        corners.sort_unstable();
        corners.dedup();
        assert!(corners.len() > 8);
        let huge = m.open((5000, 5000), (3000, 100));
        assert_eq!(frame(&m, huge).width, 1000);
        assert_eq!(m.content(Rect::new(0, 0, 402, 343)), Rect::new(1, 42, 400, 300));
    }

    #[test]
    fn moving_snapping_and_coming_back() {
        let (mut m, id) = manager();
        let start = frame(&m, id);
        let title = (start.x + 50, start.y + 10);
        drag(&mut m, title, (title.0 + 30, title.1 - 20));
        let moved = frame(&m, id);
        assert_eq!(moved, start.moved(30, -20));
        // To the left edge of the screen.
        m.press(moved.x + 50, moved.y + 10, 0);
        m.motion(2, 300);
        assert_eq!(m.preview(), Some(Rect::new(0, 0, 500, 700)));
        m.release(2, 300);
        assert_eq!(frame(&m, id), Rect::new(0, 0, 500, 700));
        m.arrange(id, None);
        assert_eq!(frame(&m, id), moved);
        // Dragging takes it off its place, with the mouse still on the title.
        m.arrange(id, Some(Place::Full));
        m.press(800, 10, 0);
        m.motion(600, 200);
        let free = frame(&m, id);
        assert_eq!((free.width, free.height), (moved.width, moved.height));
        assert!(free.contains(600, 200));
        m.release(600, 200);
        // It can never leave the screen completely.
        let f = frame(&m, id);
        drag(&mut m, (f.x + 100, f.y + 5), (999, 699));
        m.arrange(id, None);
        assert!(!frame(&m, id).intersect(SCREEN).is_empty());
    }

    #[test]
    fn resizing_keeps_the_other_side() {
        let (mut m, id) = manager();
        let f = frame(&m, id);
        drag(&mut m, (f.x, f.y + 150), (f.x + 1000, f.y + 150));
        let small = frame(&m, id);
        assert_eq!((small.right(), small.width), (f.right(), 202));
        drag(&mut m, (small.right() - 1, small.bottom() - 1), (small.right() + 49, 690));
        assert_eq!((frame(&m, id).x, frame(&m, id).width), (small.x, 252));
        let f = frame(&m, id);
        drag(&mut m, (f.x + 100, f.y), (f.x + 100, -50));
        assert_eq!((frame(&m, id).y, frame(&m, id).bottom()), (0, f.bottom()));
    }

    #[test]
    fn buttons_act_on_release() {
        let (mut m, id) = manager();
        let f = frame(&m, id);
        let button = |n: i32| (f.right() - BUTTON * n - 10, f.y + 10);
        let (x, y) = button(0);
        m.press(x, y, 0);
        assert_eq!(m.hovered(), Some((id, Part::Close)));
        m.motion(x - 200, y);
        assert_eq!(m.release(x - 200, y), Outcome::Nothing, "moved away before the release");
        m.press(x, y, 0);
        assert_eq!(m.release(x, y), Outcome::Close(id));
        let (x, y) = button(1);
        m.press(x, y, 0);
        m.release(x, y);
        assert_eq!(frame(&m, id), SCREEN);
        m.toggle_full(id);
        let (x, y) = button(2);
        m.press(x, y, 0);
        m.release(x, y);
        assert_eq!(m.active(), None);
        m.switch();
        assert_eq!(m.active(), Some(id));
        // Two clicks on the title.
        for now in [5_000_000, 5_200_000] {
            m.press(f.x + 40, f.y + 10, now);
            m.release(f.x + 40, f.y + 10);
        }
        assert_eq!(frame(&m, id), SCREEN);
    }

    #[test]
    fn the_highest_window_gets_the_press() {
        let (mut m, first) = manager();
        let second = m.open((400, 300), (10, 10));
        assert_eq!(m.active(), Some(second));
        let f = frame(&m, first);
        assert_eq!(m.press(f.x + 10, f.y + 100, 0), Outcome::Content(first));
        assert_eq!(m.active(), Some(first));
        assert_eq!(m.press(1, 1, 0), Outcome::Desktop);
        m.switch();
        assert_eq!(m.active(), Some(second));
    }

    #[test]
    fn random_use_keeps_windows_usable() {
        let mut m = Manager::new(SCREEN, 1);
        let mut random = 3u64;
        for step in 0..60_000u64 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let value = (random >> 30) as i32 & 0xfff_ffff;
            let (x, y) = (value % 1000, value / 1000 % 700);
            match value % 11 {
                0 if m.windows().len() < 6 => _ = m.open((x + 1, y + 1), (x / 4 + 1, y / 4 + 1)),
                1 => m.switch(),
                2..=4 => _ = m.press(x, y, step * 100_000),
                5..=7 => m.motion(x, y),
                8 | 9 => {
                    if let Outcome::Close(id) = m.release(x, y) {
                        m.close(id);
                    }
                }
                _ => {}
            }
            for window in m.windows() {
                let f = window.frame;
                assert!(f.width >= window.min.0 && f.height >= window.min.1);
                // The title bar can always be reached.
                let title = Rect { height: TITLE, ..f };
                assert!(!title.intersect(SCREEN).is_empty(), "{f:?}");
            }
        }
    }

    #[test]
    fn windows_follow_the_size_of_the_screen() {
        let mut manager = Manager::new(Rect::new(0, 0, 1920, 1000), 1);
        let large = manager.open((1700, 900), (200, 200));
        let small = manager.open((300, 200), (200, 200));
        let full = manager.open((300, 200), (200, 200));
        manager.arrange(full, Some(Place::Full));
        let screen = Rect::new(0, 0, 1024, 700);
        manager.set_screen(screen, 1);
        for id in [large, small, full] {
            assert!(screen.contains_rect(manager.find(id).unwrap().frame));
        }
        assert_eq!(manager.find(full).unwrap().frame, screen);
        manager.arrange(full, None);
        assert!(manager.find(full).unwrap().frame.width < 400);
        // Twice the pixels: twice the size of each window.
        let before = manager.find(small).unwrap().frame;
        manager.set_screen(Rect::new(0, 0, 3840, 2000), 2);
        let after = manager.find(small).unwrap().frame;
        assert_eq!((after.width, after.height), (before.width * 2, before.height * 2));
    }
}
