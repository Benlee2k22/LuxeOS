//! The Luxe Glass design system in numbers. DESIGN_SYSTEM.md explains it.
//!
//! Sizes are for a scale of 1. Nothing outside of this file and [`crate::Theme`]
//! should choose its own colours, corners or times.

use luxe_graphics::{Color, Glass, Rect, Surface, palette};

use crate::Theme;
use crate::scene::{Fonts, Weight};

/// Round corners.
pub mod radius {
    pub const CONTROL: i32 = 8;
    pub const CARD: i32 = 12;
    pub const MENU: i32 = 16;
    pub const WINDOW: i32 = 18;
    pub const PANEL: i32 = 40;
}

/// Distances.
pub mod space {
    pub const SMALL: i32 = 8;
    pub const NORMAL: i32 = 12;
    pub const LARGE: i32 = 20;
    /// Inside of large panels.
    pub const PANEL: i32 = 32;
}

/// Sizes of text.
pub mod size {
    pub const SMALL: u16 = 13;
    pub const BODY: u16 = 14;
    pub const HEADING: u16 = 16;
    pub const TITLE: u16 = 24;
}

/// How long movements take, in microseconds.
pub mod time {
    pub const PANEL_OPEN: u64 = 200_000;
    pub const PANEL_CLOSE: u64 = 150_000;
    pub const WINDOW_OPEN: u64 = 180_000;
    pub const WINDOW_CLOSE: u64 = 140_000;
    pub const WINDOW_MINIMIZE: u64 = 200_000;
    pub const MENU_OPEN: u64 = 120_000;
    /// The mouse rests on something for this long before a tooltip appears.
    pub const TOOLTIP_DELAY: u64 = 500_000;
}

/// Radius of the blur behind glass.
pub const BLUR: i32 = 28;
const TINT: Color = Color(0x15_11_26);
/// White that marks what the mouse points at, from 0 to 255.
pub const HOVER: u8 = 26;
pub const SELECTED: u8 = 40;

/// Glass for the taskbar, the Start menu and other panels.
pub fn panel(radius: i32, scale: i32) -> Glass {
    Glass { radius, tint: TINT, opacity: 138, edge: 170, edge_width: scale, shine: 30 }
}

/// Glass for small menus, which need more contrast.
pub fn menu(radius: i32, scale: i32) -> Glass {
    Glass { opacity: 178, edge: 130, shine: 18, ..panel(radius, scale) }
}

/// The title bar of a window. Inactive ones step back.
pub fn title_bar(scale: i32, active: bool) -> Glass {
    let (opacity, shine) = if active { (150, 18) } else { (205, 6) };
    Glass { radius: 0, tint: TINT, opacity, edge: 0, edge_width: scale, shine }
}

/// Behind selected text and selected rows.
pub const SELECTION: Color = Color(0x4a_38_85);

/// The rounded area behind something that is active or under the mouse.
pub fn highlight(surface: &mut Surface, area: Rect, radius: i32, strength: u8) {
    surface.glow(area, radius, palette::PLATINUM_WHITE, strength);
}

/// A thin bar that shows which part of something long is visible. Returns its
/// handle, or nothing if everything is visible.
pub fn scrollbar(area: Rect, visible: i32, whole: i32, first: i32) -> Option<Rect> {
    if whole <= visible || visible <= 0 {
        return None;
    }
    let part = |value: i32| (i64::from(area.height) * i64::from(value) / i64::from(whole)) as i32;
    let height = part(visible).max(area.width * 4).min(area.height);
    let room = i64::from(area.height - height);
    let y = area.y + (room * i64::from(first) / i64::from(whole - visible)) as i32;
    Some(Rect::new(area.x, y, area.width, height))
}

/// Text in the middle of an area, shortened if it is too wide.
pub fn centered(
    surface: &mut Surface,
    fonts: &mut Fonts,
    area: Rect,
    (weight, size): (Weight, u16),
    color: Color,
    text: &str,
) {
    let face = fonts.face(weight);
    let width = face.measure(text, size).min(area.width);
    let x = area.x + (area.width - width) / 2;
    label(surface, fonts, Rect { x, width, ..area }, (weight, size), color, text);
}

/// Text at the left of an area and in the middle of its height.
pub fn label(
    surface: &mut Surface,
    fonts: &mut Fonts,
    area: Rect,
    (weight, size): (Weight, u16),
    color: Color,
    text: &str,
) {
    let touched = area.inset(-i32::from(size) / 3);
    if touched.intersect(surface.clip()).is_empty() {
        return;
    }
    let face = fonts.face(weight);
    let baseline = area.y + (area.height + i32::from(size) * 73 / 100) / 2;
    if face.measure(text, size) <= area.width {
        surface.write((face, size), (area.x, baseline), color, text);
    } else {
        let room = area.width - face.measure("…", size);
        let end = face.fit(text, size, room);
        let x = surface.write((face, size), (area.x, baseline), color, text[..end].trim_end());
        surface.write((face, size), (x, baseline), color, "…");
    }
}

/// The colours of controls, for programs that draw them themselves.
pub const THEME: Theme = Theme::DARK;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbars_reach_both_ends() {
        let area = Rect::new(5, 10, 4, 100);
        assert_eq!(scrollbar(area, 50, 50, 0), None);
        let start = scrollbar(area, 50, 200, 0).unwrap();
        let end = scrollbar(area, 50, 200, 150).unwrap();
        assert_eq!((start.y, start.height, end.bottom()), (10, 25, 110));
        assert_eq!(scrollbar(area, 1, 100_000, 99_999).unwrap().bottom(), 110);
    }
}
