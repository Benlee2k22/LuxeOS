//! The screen: a back buffer in RAM, copied to the framebuffer one changed
//! rectangle at a time.

use luxe_boot_protocol::{FramebufferInfo, PixelFormat};
use luxe_graphics::{Font, Image, Rect, Surface};

use crate::sync::SpinLock;

pub static DISPLAY: SpinLock<Option<Display>> = SpinLock::new(None);

pub struct Display {
    pub surface: Surface<'static>,
    pub fonts: Fonts,
    pub logo: Logo,
    /// 2 on high-resolution screens, otherwise 1.
    pub scale: i32,
    front: *mut u32,
    stride: usize,
    format: PixelFormat,
}

// SAFETY: `front` points to the framebuffer, which any processor may write.
// The lock around `Display` keeps writers apart.
unsafe impl Send for Display {}

pub struct Fonts {
    pub title: Font<'static>,
    pub body: Font<'static>,
    pub strong: Font<'static>,
    pub mono: Font<'static>,
}

/// The logo from `assets/logo`, ready to draw.
pub struct Logo {
    pub mark: Image<'static>,
    pub wordmark: Image<'static>,
}

macro_rules! picture {
    ($name:literal) => {
        Image::parse(include_bytes!(concat!("../../assets/logo/", $name, ".lxi")))
            .expect(concat!("damaged built-in picture ", $name))
    };
}

impl Logo {
    fn load(scale: i32) -> Self {
        if scale == 1 {
            Self { mark: picture!("mark"), wordmark: picture!("wordmark") }
        } else {
            Self { mark: picture!("mark-2x"), wordmark: picture!("wordmark-2x") }
        }
    }
}

macro_rules! font {
    ($name:literal) => {
        Font::parse(include_bytes!(concat!("../../assets/fonts/", $name, ".lxf")))
            .expect(concat!("damaged built-in font ", $name))
    };
}

impl Fonts {
    fn load(scale: i32) -> Self {
        if scale == 1 {
            Self {
                title: font!("title"),
                body: font!("body"),
                strong: font!("strong"),
                mono: font!("mono"),
            }
        } else {
            Self {
                title: font!("title-2x"),
                body: font!("body-2x"),
                strong: font!("strong-2x"),
                mono: font!("mono-2x"),
            }
        }
    }
}

/// Returns the screen size, or `None` if there is no usable framebuffer.
///
/// # Safety
///
/// `info` must describe a mapped framebuffer and a mapped back buffer that
/// nothing else uses. This may be called only once.
pub unsafe fn init(info: &FramebufferInfo) -> Option<(u32, u32)> {
    if !matches!(info.format, PixelFormat::RGBX | PixelFormat::BGRX) || info.stride < info.width {
        return None;
    }
    let pixels = info.width as usize * info.height as usize;
    // SAFETY: guaranteed by the caller. The bootloader allocated `pixels`
    // zeroed 32-bit values here.
    let back = unsafe { core::slice::from_raw_parts_mut(info.back_buffer as *mut u32, pixels) };
    let scale = if info.height >= 1800 { 2 } else { 1 };
    *DISPLAY.lock() = Some(Display {
        surface: Surface::new(back, info.width, info.height)?,
        fonts: Fonts::load(scale),
        logo: Logo::load(scale),
        scale,
        front: info.address as *mut u32,
        stride: info.stride as usize,
        format: info.format,
    });
    Some((info.width, info.height))
}

impl Display {
    /// Pixels per row in screen memory, and their format.
    pub fn arrangement(&self) -> (usize, PixelFormat) {
        (self.stride, self.format)
    }

    /// Copies one rectangle of the back buffer to the screen.
    pub fn present(&mut self, area: Rect) {
        let area = area.intersect(self.surface.bounds());
        for y in area.y..area.y + area.height {
            let row = self.surface.row(y, area.x, area.width);
            let start = y as usize * self.stride + area.x as usize;
            for (x, &pixel) in row.iter().enumerate() {
                let value =
                    if self.format == PixelFormat::RGBX { pixel.swap_bytes() >> 8 } else { pixel };
                // SAFETY: `area` is clipped to the screen and `stride` is at
                // least the width, so this stays inside the framebuffer.
                // Volatile, because the display hardware reads it.
                unsafe { self.front.add(start + x).write_volatile(value) };
            }
        }
    }
}
