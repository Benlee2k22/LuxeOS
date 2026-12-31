use alloc::vec::Vec;

use luxe_graphics::{Image, Rect, Surface, palette};
use luxe_sdk::files;
use luxe_ui::Fonts;

const HINT: &str = "Click or press F10 for the menu";

/// What is behind all windows.
pub struct Background {
    /// The logo as a file, or nothing if it is missing.
    logo: Vec<u8>,
    scale: i32,
}

impl Background {
    pub fn load(scale: i32) -> Self {
        let name = if scale == 2 { "logo-2x" } else { "logo" };
        let path = alloc::format!("/system/pictures/{name}.lxi");
        Self { logo: files::read(&path).unwrap_or_default(), scale }
    }

    pub fn draw(&self, surface: &mut Surface, fonts: &mut Fonts) {
        let s = self.scale;
        surface.fill(surface.clip(), palette::MIDNIGHT_BLACK);
        let bounds = surface.bounds();
        let (x, y) = (bounds.width / 2, bounds.height / 2);
        if let Ok(logo) = Image::parse(&self.logo) {
            surface.image(&logo, x - logo.width / 2, y - logo.height / 2 - 20 * s);
        }
        let size = 13 * s as u16;
        let width = fonts.regular.measure(HINT, size);
        let baseline = y + 72 * s;
        let area = Rect::new(x - width / 2, baseline - 20 * s, width, 30 * s);
        if !area.intersect(surface.clip()).is_empty() {
            let place = (area.x, baseline);
            surface.write((&mut fonts.regular, size), place, palette::SECONDARY_TEXT, HINT);
        }
    }
}
