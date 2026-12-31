//! Movements: windows and menus that appear or disappear.
//!
//! A movement is one picture that becomes larger or smaller and fades. It takes
//! the place of the real thing for a moment, so programs are never held up.

use alloc::vec::Vec;

use luxe_graphics::{Rect, Surface};
use luxe_window_manager::WindowId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Window(WindowId),
    Start,
    Status,
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Open,
    Close,
    Minimize,
}

pub struct Ghost {
    pub target: Target,
    pub kind: Kind,
    pub picture: Vec<u32>,
    pub area: Rect,
    pub start: u64,
    pub length: u64,
    pub scale: i32,
}

impl Ghost {
    pub fn is_over(&self, now: u64) -> bool {
        now >= self.start + self.length
    }

    /// Whether the real thing must not be drawn meanwhile.
    pub fn hides(&self, target: Target) -> bool {
        self.kind == Kind::Open && self.target == target
    }

    pub fn draw(&self, surface: &mut Surface, now: u64) {
        let passed = now.saturating_sub(self.start).min(self.length) as i32;
        let left = 1000 - (i64::from(passed) * 1000 / self.length.max(1) as i64) as i32;
        // Fast at first and slow at the end: 1 - left³.
        let done = 1000 - (left as i64 * left as i64 * left as i64 / 1_000_000) as i32;
        let (size, down, opacity) = match self.kind {
            Kind::Open => (970 + done * 30 / 1000, 10 * (1000 - done) / 1000, done),
            Kind::Close => (1000 - done * 25 / 1000, 6 * done / 1000, 1000 - done),
            Kind::Minimize => (1000 - done * 250 / 1000, 40 * done / 1000, 1000 - done),
        };
        let opacity = (opacity * 255 / 1000) as u8;
        surface.mix(&self.picture, self.area, size, down * self.scale, opacity);
    }
}
