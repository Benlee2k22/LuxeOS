//! Chooses a screen mode and describes the framebuffer.

use alloc::format;

use luxe_boot_protocol::{DIRECT_MAP_BASE, FRAMEBUFFER_BASE, FramebufferInfo, PixelFormat};
use uefi::boot;
use uefi::proto::console::gop::{GraphicsOutput, ModeInfo, PixelFormat as GopFormat};

use crate::paging::{Access, AddressSpace};
use crate::{Result, allocate};

const MIN_WIDTH: usize = 1024;
const MIN_HEIGHT: usize = 768;
const MAX_WIDTH: usize = 1920;
const MAX_HEIGHT: usize = 1200;

#[derive(Clone, Copy)]
pub struct Screen {
    base: u64,
    width: u32,
    height: u32,
    stride: u32,
    format: PixelFormat,
}

fn pixel_format(mode: &ModeInfo) -> PixelFormat {
    match mode.pixel_format() {
        GopFormat::Rgb => PixelFormat::RGBX,
        GopFormat::Bgr => PixelFormat::BGRX,
        GopFormat::Bitmask | GopFormat::BltOnly => PixelFormat::NONE,
    }
}

/// Returns `None` when there is no usable display. The kernel then runs with
/// serial output only.
pub fn set_up() -> Result<Option<Screen>> {
    let Ok(handle) = boot::get_handle_for_protocol::<GraphicsOutput>() else {
        return Ok(None);
    };
    let mut gop = boot::open_protocol_exclusive::<GraphicsOutput>(handle)
        .map_err(|e| format!("Cannot open the display ({e})."))?;

    // The firmware's own choice is normally the panel's native mode, so keep it
    // unless it is too small or cannot be drawn to directly.
    let current = gop.current_mode_info();
    let (width, height) = current.resolution();
    if width < MIN_WIDTH || height < MIN_HEIGHT || pixel_format(&current) == PixelFormat::NONE {
        let best = gop
            .modes()
            .filter(|mode| {
                let (w, h) = mode.info().resolution();
                w <= MAX_WIDTH && h <= MAX_HEIGHT && pixel_format(mode.info()) != PixelFormat::NONE
            })
            .max_by_key(|mode| {
                let (w, h) = mode.info().resolution();
                w * h
            });
        if let Some(mode) = best {
            // On failure the current mode stays active, which is still valid.
            let _ = gop.set_mode(&mode);
        }
    }

    let mode = gop.current_mode_info();
    let format = pixel_format(&mode);
    if format == PixelFormat::NONE {
        return Ok(None);
    }
    let (width, height) = mode.resolution();
    Ok(Some(Screen {
        base: gop.frame_buffer().as_mut_ptr() as u64,
        width: width as u32,
        height: height as u32,
        stride: mode.stride() as u32,
        format,
    }))
}

impl Screen {
    fn size(&self) -> u64 {
        u64::from(self.stride) * u64::from(self.height) * 4
    }

    pub fn physical_range(&self) -> (u64, u64) {
        (self.base, self.base + self.size())
    }

    /// Maps the framebuffer and allocates a back buffer of the same size.
    ///
    /// The bootloader does this because the kernel has no memory allocator yet
    /// and only the bootloader knows the screen size beforehand.
    pub fn map(&self, space: &mut AddressSpace) -> Result<FramebufferInfo> {
        space.map(FRAMEBUFFER_BASE, self.base, self.size(), Access::Framebuffer)?;
        let back_buffer = allocate(u64::from(self.width) * u64::from(self.height) * 4)?;
        Ok(FramebufferInfo {
            address: FRAMEBUFFER_BASE,
            back_buffer: DIRECT_MAP_BASE + back_buffer,
            width: self.width,
            height: self.height,
            stride: self.stride,
            format: self.format,
        })
    }
}
