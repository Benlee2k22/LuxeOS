use alloc::string::String;
use alloc::vec::Vec;

use luxe_graphics::{Color, Damage, Rect, Surface, Typeface};

/// The fonts of an interface.
pub struct Fonts {
    pub regular: Typeface,
    pub medium: Typeface,
    pub semibold: Typeface,
    /// For very large text.
    pub light: Typeface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
    Light,
}

impl Fonts {
    pub fn face(&mut self, weight: Weight) -> &mut Typeface {
        match weight {
            Weight::Regular => &mut self.regular,
            Weight::Medium => &mut self.medium,
            Weight::Semibold => &mut self.semibold,
            Weight::Light => &mut self.light,
        }
    }
}

/// Something to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Box {
        area: Rect,
        radius: i32,
        color: Color,
    },
    Outline {
        area: Rect,
        radius: i32,
        width: i32,
        color: Color,
    },
    /// Shortened with "…" if it is wider than `area`.
    Text {
        area: Rect,
        baseline: i32,
        size: u16,
        weight: Weight,
        color: Color,
        text: String,
    },
    /// Text that is moved to the left inside of `area`, for fields.
    Typed {
        area: Rect,
        x: i32,
        baseline: i32,
        size: u16,
        color: Color,
        text: String,
    },
}

impl Shape {
    fn bounds(&self) -> Rect {
        match self {
            Self::Box { area, .. } | Self::Outline { area, .. } => *area,
            // Letters can reach a little beyond their place.
            Self::Text { area, size, .. } => area.inset(-i32::from(*size) / 4),
            Self::Typed { area, .. } => *area,
        }
    }

    fn draw(&self, surface: &mut Surface, fonts: &mut Fonts) {
        match self {
            Self::Box { area, radius, color } => surface.rounded(*area, *radius, *color),
            Self::Outline { area, radius, width, color } => {
                surface.outline(*area, *radius, *width, *color);
            }
            Self::Text { area, baseline, size, weight, color, text } => {
                let face = fonts.face(*weight);
                let place = (area.x, *baseline);
                if face.measure(text, *size) <= area.width {
                    surface.write((face, *size), place, *color, text);
                } else {
                    let room = area.width - face.measure("…", *size);
                    let end = face.fit(text, *size, room);
                    let x = surface.write((face, *size), place, *color, text[..end].trim_end());
                    surface.write((face, *size), (x, *baseline), *color, "…");
                }
            }
            Self::Typed { area, x, baseline, size, color, text } => {
                let clip = surface.clip();
                surface.set_clip(clip.intersect(*area));
                surface.write((&mut fonts.regular, *size), (*x, *baseline), *color, text);
                surface.set_clip(clip);
            }
        }
    }
}

/// Everything that makes up a picture, from back to front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    pub size: (i32, i32),
    pub background: Option<Color>,
    pub shapes: Vec<Shape>,
}

impl Scene {
    /// Finds the parts that look different from an older picture.
    pub fn changes_since(&self, old: &Self) -> Damage {
        let mut damage = Damage::new();
        if (self.size, self.background) != (old.size, old.background) {
            damage.add(Rect::new(0, 0, self.size.0, self.size.1));
            return damage;
        }
        // Shapes that were added or removed in the middle must not make all that
        // follow look different.
        let same = |(a, b): &(&Shape, &Shape)| a == b;
        let start = self.shapes.iter().zip(&old.shapes).take_while(same).count();
        let (new, old) = (&self.shapes[start..], &old.shapes[start..]);
        let end = new.iter().rev().zip(old.iter().rev()).take_while(same).count();
        let (new, old) = (&new[..new.len() - end], &old[..old.len() - end]);
        if new.len() == old.len() {
            for (new, old) in new.iter().zip(old).filter(|(new, old)| new != old) {
                damage.add(new.bounds());
                damage.add(old.bounds());
            }
        } else {
            new.iter().chain(old).for_each(|shape| damage.add(shape.bounds()));
        }
        damage
    }

    /// Draws some parts again.
    pub fn draw(&self, surface: &mut Surface, fonts: &mut Fonts, parts: &Damage) {
        for &part in parts.parts() {
            surface.set_clip(part);
            if let Some(color) = self.background {
                surface.fill(part, color);
            }
            for shape in self.shapes.iter().filter(|s| !s.bounds().intersect(part).is_empty()) {
                shape.draw(surface, fonts);
            }
        }
        surface.set_clip(surface.bounds());
    }
}
