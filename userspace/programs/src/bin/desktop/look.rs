//! Sizes and pictures of the desktop.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use luxe_graphics::{Backdrop, Bitmap, Rect, Surface, palette};
use luxe_programs::settings::{OWN_WALLPAPER, Quality};
use luxe_sdk::files;
use luxe_ui::design::BLUR;

/// Sizes of the desktop itself. They are made for 1920 × 1080 and become smaller
/// or larger with the height of the screen.
#[derive(Clone, Copy)]
pub struct Units {
    percent: i32,
    /// Lines and window frames only have whole scales.
    pub scale: i32,
}

impl Units {
    pub fn new(screen: Rect, scale: i32) -> Self {
        let percent = (screen.height * 100 / 1080).clamp(74, 120 * scale);
        Self { percent, scale }
    }

    pub fn px(self, size: i32) -> i32 {
        (size * self.percent + 50) / 100
    }

    /// Size of text, which has to stay readable on small screens.
    pub fn text(self, size: i32) -> u16 {
        self.px(size).max((size * 85 / 100).min(13) * self.scale) as u16
    }
}

const WALLPAPER: &str = "/system/wallpapers/ribbons.qoi";

/// What is behind everything, and a blurred copy for glass.
pub struct Wallpaper {
    /// Whether it is the person's own, and which version of it.
    origin: (bool, u64),
    picture: Bitmap,
    pub blurred: Backdrop,
}

impl Wallpaper {
    /// Which version of the person's own wallpaper there is.
    fn origin(is_own: bool) -> (bool, u64) {
        let info = files::info(OWN_WALLPAPER).ok().filter(|_| is_own);
        (is_own, info.map_or(0, |info| info.modified ^ info.size << 32))
    }

    pub fn is_outdated(&self, is_own: bool) -> bool {
        self.origin != Self::origin(is_own)
    }

    pub fn load(screen: Rect, is_own: bool) -> Self {
        let read = |path: &str| luxe_pictures::decode(&files::read(path).ok()?).ok();
        let own = if is_own { read(OWN_WALLPAPER) } else { None };
        let picture = own.or_else(|| read(WALLPAPER)).unwrap_or_default();
        let picture =
            if picture.width > 0 { picture.covering(screen.width, screen.height) } else { picture };
        let mut wallpaper =
            Self { origin: Self::origin(is_own), picture, blurred: Backdrop::empty() };
        let mut pixels = vec![0; (screen.width * screen.height) as usize];
        if let Some(mut surface) =
            Surface::new(&mut pixels, screen.width as u32, screen.height as u32)
        {
            wallpaper.draw(&mut surface);
            wallpaper.blurred =
                Backdrop::new(&surface, screen, BLUR * (screen.height / 1080).max(1));
        }
        wallpaper
    }

    pub fn draw(&self, surface: &mut Surface) {
        if self.picture.width == 0 {
            surface.fill(surface.clip(), palette::BACKGROUND_BLACK);
        } else {
            surface.bitmap(&self.picture, 0, 0, 255);
        }
    }
}

/// Pictures from `/system/icons`. Every size is made once.
#[derive(Default)]
pub struct Icons {
    originals: BTreeMap<String, Bitmap>,
    ready: BTreeMap<(String, i32), Bitmap>,
}

impl Icons {
    fn get(&mut self, name: &str, size: i32) -> &Bitmap {
        let key = (String::from(name), size);
        if !self.ready.contains_key(&key) {
            let original = self.originals.entry(name.into()).or_insert_with(|| {
                let file = files::read(&format!("/system/icons/{name}.qoi")).unwrap_or_default();
                Bitmap::decode(&file).unwrap_or_default()
            });
            let new =
                if original.width > 0 { original.scaled(size, size) } else { Bitmap::default() };
            self.ready.insert(key.clone(), new);
        }
        &self.ready[&key]
    }

    /// Draws an icon in the middle of an area.
    pub fn draw(&mut self, surface: &mut Surface, name: &str, area: Rect, size: i32, opacity: u8) {
        if area.inset((area.width - size) / 2 - 1).intersect(surface.clip()).is_empty() {
            return;
        }
        let (x, y) = (area.x + (area.width - size) / 2, area.y + (area.height - size) / 2);
        surface.bitmap(self.get(name, size), x, y, opacity);
    }
}

/// Decides what shines through a piece of glass.
pub struct Glazing {
    pub quality: Quality,
    /// Blurred parts of the screen with windows, for the best quality.
    pub live: Vec<Backdrop>,
}

impl Glazing {
    pub fn behind<'a>(&'a self, area: Rect, wallpaper: &'a Wallpaper) -> Option<&'a Backdrop> {
        if self.quality == Quality::Performance {
            return None;
        }
        let live = self.live.iter().find(|backdrop| backdrop.area().contains_rect(area));
        Some(live.unwrap_or(&wallpaper.blurred))
    }
}
