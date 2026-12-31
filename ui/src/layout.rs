//! Finds a place for every element.

use alloc::vec::Vec;

use luxe_graphics::Rect;

use crate::design::size;
use crate::element::{Element, TextStyle};
use crate::scene::{Fonts, Weight};

/// Height of controls and other sizes, before scaling.
pub const CONTROL: i32 = 34;
pub const TOGGLE: (i32, i32) = (38, 22);
const CARD_PADDING: i32 = 16;

pub struct Placed<'a, M> {
    pub area: Rect,
    pub element: &'a Element<M>,
}

pub struct Layout<'a, 'f, M> {
    pub placed: Vec<Placed<'a, M>>,
    pub fonts: &'f mut Fonts,
    pub scale: i32,
}

/// Size and weight of a text, before scaling.
pub fn font_of(style: TextStyle) -> (u16, Weight) {
    match style {
        TextStyle::Title => (size::TITLE, Weight::Semibold),
        TextStyle::Heading => (size::HEADING, Weight::Semibold),
        TextStyle::Body | TextStyle::Quiet => (size::BODY, Weight::Regular),
    }
}

pub const LABEL_SIZE: u16 = 14;

impl<'a, M> Layout<'a, '_, M> {
    fn text_width(&mut self, text: &str, size: u16, weight: Weight) -> i32 {
        self.fonts.face(weight).measure(text, size * self.scale as u16)
    }

    /// The size that an element wants to have.
    fn natural(&mut self, element: &Element<M>) -> (i32, i32) {
        let s = self.scale;
        match element {
            Element::Text { text, style } => {
                let (size, weight) = font_of(*style);
                let height = i32::from(size) * 10 / 7 * s;
                (self.text_width(text, size, weight), height)
            }
            Element::Button { label, .. } => {
                (self.text_width(label, LABEL_SIZE, Weight::Medium) + 32 * s, CONTROL * s)
            }
            Element::Toggle { label, .. } => {
                let gap = if label.is_empty() { 0 } else { 10 * s };
                let label = self.text_width(label, LABEL_SIZE, Weight::Regular);
                (TOGGLE.0 * s + gap + label, TOGGLE.1.max(20) * s)
            }
            Element::Choice { options, .. } => {
                let widest =
                    options.iter().map(|o| self.text_width(o, LABEL_SIZE, Weight::Medium)).max();
                let one = widest.unwrap_or(0) + 28 * s;
                (one * options.len() as i32, CONTROL * s)
            }
            Element::Slider { .. } => (160 * s, 20 * s),
            Element::Field { .. } => (200 * s, CONTROL * s),
            Element::Progress { .. } => (160 * s, 6 * s),
            Element::Line => (0, s),
            Element::Space(size) => (size * s, size * s),
            Element::Fill => (0, 0),
            Element::Row { gap, children } => {
                let mut size = (0, 0);
                for (index, child) in children.iter().enumerate() {
                    let (width, height) = self.natural(child);
                    size.0 += width + if index > 0 { gap * s } else { 0 };
                    size.1 = size.1.max(height);
                }
                size
            }
            Element::Column { gap, padding, children } => {
                let mut size = (0, 0);
                for (index, child) in children.iter().enumerate() {
                    let (width, height) = self.natural(child);
                    size.0 = size.0.max(width);
                    size.1 += height + if index > 0 { gap * s } else { 0 };
                }
                (size.0 + 2 * padding * s, size.1 + 2 * padding * s)
            }
            Element::Wide(child) => self.natural(child),
            Element::Card(child) => {
                let (width, height) = self.natural(child);
                (width + 2 * CARD_PADDING * s, height + 2 * CARD_PADDING * s)
            }
        }
    }

    pub fn place(&mut self, element: &'a Element<M>, area: Rect) {
        let s = self.scale;
        match element {
            Element::Fill | Element::Space(_) => return,
            Element::Wide(child) => return self.place(child, area),
            _ => self.placed.push(Placed { area, element }),
        }
        match element {
            Element::Card(child) => self.place(child, area.inset(CARD_PADDING * s)),
            Element::Row { gap, children } => {
                let gaps = gap * s * (children.len() as i32 - 1).max(0);
                let sizes: Vec<_> = children.iter().map(|child| self.natural(child)).collect();
                let fixed: i32 = children
                    .iter()
                    .zip(&sizes)
                    .filter(|(child, _)| !child.is_wide())
                    .map(|(_, size)| size.0)
                    .sum();
                let wide = children.iter().filter(|child| child.is_wide()).count() as i32;
                let mut rest = (area.width - gaps - fixed).max(0);
                let mut left = wide;
                let mut x = area.x;
                for (child, size) in children.iter().zip(sizes) {
                    let width = if child.is_wide() {
                        // The last one gets what rounding leaves over.
                        let share = rest / left;
                        rest -= share;
                        left -= 1;
                        share
                    } else {
                        size.0
                    };
                    let height = match child {
                        Element::Card(_) | Element::Wide(_) | Element::Column { .. } => area.height,
                        _ => size.1.min(area.height),
                    };
                    let y = area.y + (area.height - height) / 2;
                    self.place(child, Rect::new(x, y, width, height));
                    x += width + gap * s;
                }
            }
            Element::Column { gap, padding, children } => {
                let area = area.inset(padding * s);
                let gaps = gap * s * (children.len() as i32 - 1).max(0);
                let heights: Vec<_> = children.iter().map(|child| self.natural(child).1).collect();
                let fills = children.iter().filter(|c| matches!(c, Element::Fill)).count() as i32;
                let rest = (area.height - gaps - heights.iter().sum::<i32>()).max(0);
                let mut y = area.y;
                for (child, height) in children.iter().zip(heights) {
                    let height = if matches!(child, Element::Fill) { rest / fills } else { height };
                    // Controls with a natural width keep it. The rest is as wide
                    // as the column.
                    let width = match child {
                        Element::Button { .. }
                        | Element::Toggle { .. }
                        | Element::Choice { .. } => self.natural(child).0.min(area.width),
                        _ => area.width,
                    };
                    self.place(child, Rect::new(area.x, y, width, height));
                    y += height + gap * s;
                }
            }
            _ => {}
        }
    }
}
