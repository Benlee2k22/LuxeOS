//! Reader for `.lxi` pictures.
//!
//! These hold light on a black background, such as the logo. `cargo xtask
//! logo` makes them. The brightest channel of a pixel says how much of the
//! background it covers, so soft edges and glows work on any dark background.
//!
//! Layout: `LXI1`, width `u16`, height `u16` (little-endian), then one red,
//! green and blue byte for each pixel.

const HEADER: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    WrongFormat,
    WrongSize,
}

#[derive(Clone, Copy, Debug)]
pub struct Image<'a> {
    pub width: i32,
    pub height: i32,
    pub(crate) pixels: &'a [[u8; 3]],
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, ImageError> {
        let (header, body) = bytes.split_at_checked(HEADER).ok_or(ImageError::WrongFormat)?;
        if header[..4] != *b"LXI1" {
            return Err(ImageError::WrongFormat);
        }
        let width = u16::from_le_bytes([header[4], header[5]]);
        let height = u16::from_le_bytes([header[6], header[7]]);
        let (pixels, rest) = body.as_chunks::<3>();
        if !rest.is_empty() || pixels.len() != usize::from(width) * usize::from(height) {
            return Err(ImageError::WrongSize);
        }
        Ok(Self { width: i32::from(width), height: i32::from(height), pixels })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Surface};

    #[test]
    fn light_covers_the_background_by_its_brightness() {
        let mut file = b"LXI1\x03\0\x01\0".to_vec();
        file.extend([0, 0, 0, 255, 0, 0, 0, 0, 128]);
        let image = Image::parse(&file).unwrap();
        let mut pixels = [0x646464; 3];
        Surface::new(&mut pixels, 3, 1).unwrap().image(&image, 0, 0);
        assert_eq!(pixels, [0x646464, 0xff0000, 0x3232b2]);
    }

    #[test]
    fn pictures_are_clipped() {
        let file = b"LXI1\x02\0\x01\0\x09\x09\x09\xff\xff\xff";
        let image = Image::parse(file).unwrap();
        let mut pixels = [0; 1];
        Surface::new(&mut pixels, 1, 1).unwrap().image(&image, -1, 0);
        assert_eq!(Color(pixels[0]), Color(0xffffff));
    }

    #[test]
    fn damaged_pictures_are_refused() {
        assert_eq!(Image::parse(b"LXI").unwrap_err(), ImageError::WrongFormat);
        assert_eq!(Image::parse(b"LXI1\x02\0\x01\0abc").unwrap_err(), ImageError::WrongSize);
        assert_eq!(Image::parse(b"LXI1\x01\0\x01\0abcd").unwrap_err(), ImageError::WrongSize);
    }
}
