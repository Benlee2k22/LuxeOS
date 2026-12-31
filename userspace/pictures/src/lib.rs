//! Picture files for programs: reads PNG, JPEG, BMP and QOI, writes PNG.
//!
//! Files can come from anywhere, so nothing in them is trusted. Damaged ones
//! lead to an error, never to a crash.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod bmp;
mod jpeg;
mod png;

use alloc::vec::Vec;
use core::fmt;

use luxe_graphics::Bitmap;

pub use png::encode as encode_png;

/// Larger pictures are refused. One of this size needs about 100 MB.
const MOST_PIXELS: usize = 24_000_000;
/// Longest side, as in `luxe-graphics`.
const LONGEST_SIDE: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Not a picture, or of a kind that is not known.
    Unknown,
    Damaged,
    TooLarge,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "This is not a picture that Luxe OS can read",
            Self::Damaged => "This picture is damaged",
            Self::TooLarge => "This picture is too large",
        })
    }
}

/// Endings of files that [`decode`] may be able to read.
pub const ENDINGS: [&str; 5] = [".png", ".jpg", ".jpeg", ".bmp", ".qoi"];

pub fn is_picture(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ENDINGS.iter().any(|ending| name.ends_with(ending))
}

/// Reads a picture. Its first bytes decide about the kind, not its name.
pub fn decode(file: &[u8]) -> Result<Bitmap, Problem> {
    match file {
        [0x89, b'P', b'N', b'G', ..] => png::decode(file),
        [0xff, 0xd8, 0xff, ..] => jpeg::decode(file),
        [b'B', b'M', ..] => bmp::decode(file),
        [b'q', b'o', b'i', b'f', ..] => Bitmap::decode(file).ok_or(Problem::Damaged),
        _ => Err(Problem::Unknown),
    }
}

/// Checks the size of a picture before memory is needed for it.
fn check_size(width: usize, height: usize) -> Result<(), Problem> {
    if width == 0 || height == 0 {
        return Err(Problem::Damaged);
    }
    if width > LONGEST_SIDE || height > LONGEST_SIDE || width * height > MOST_PIXELS {
        return Err(Problem::TooLarge);
    }
    Ok(())
}

fn finish(width: usize, height: usize, pixels: Vec<[u8; 4]>) -> Result<Bitmap, Problem> {
    Bitmap::from_rgba(width as i32, height as i32, pixels.into_iter()).ok_or(Problem::Damaged)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every file with some bytes changed or missing must end without a crash.
    pub fn survives_damage(file: &[u8]) {
        let mut random = 99u32;
        let mut next = |limit: usize| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (random >> 8) as usize % limit
        };
        for _ in 0..400 {
            let mut bad = file.to_vec();
            for _ in 0..=next(4) {
                let at = next(bad.len());
                bad[at] = next(256) as u8;
            }
            bad.truncate(next(bad.len() * 2) + 1);
            let _ = decode(&bad);
        }
    }

    #[test]
    fn other_files_are_refused() {
        assert_eq!(decode(b"Hello"), Err(Problem::Unknown));
        assert_eq!(decode(b""), Err(Problem::Unknown));
        assert!(is_picture("Holiday.JPG") && !is_picture("jpg"));
    }

    #[test]
    fn the_wallpaper_and_the_icons_can_be_read() {
        let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/");
        let read = |name: &str| std::fs::read(format!("{assets}{name}")).unwrap();
        let wallpaper = decode(&read("wallpapers/ribbons.png")).unwrap();
        assert_eq!((wallpaper.width, wallpaper.height), (1920, 1080));
        let icon = read("icons/files.png");
        assert_eq!(decode(&icon).unwrap().row(0)[0], 0);
        survives_damage(&icon);
    }
}
