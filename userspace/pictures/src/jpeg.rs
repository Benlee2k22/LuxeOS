use alloc::vec::Vec;

use luxe_graphics::Bitmap;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::{LONGEST_SIDE, Problem, check_size, finish};

pub fn decode(file: &[u8]) -> Result<Bitmap, Problem> {
    let options = DecoderOptions::default()
        .set_max_width(LONGEST_SIDE)
        .set_max_height(LONGEST_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(file), options);
    decoder.decode_headers().map_err(|_| Problem::Damaged)?;
    let (width, height) = decoder.dimensions().ok_or(Problem::Damaged)?;
    check_size(width, height)?;
    let bytes = decoder.decode().map_err(|_| Problem::Damaged)?;
    let pixels = bytes.as_chunks::<3>().0.iter().map(|&[r, g, b]| [r, g, b, 255]).collect();
    turn(width, height, pixels, orientation(file))
}

/// Cameras store how they were held in the EXIF part. Returns a value from 1 to
/// 8, where 1 means upright.
fn orientation(file: &[u8]) -> u16 {
    find_orientation(file).filter(|value| (1..=8).contains(value)).unwrap_or(1)
}

fn find_orientation(file: &[u8]) -> Option<u16> {
    const APP1: u8 = 0xe1;
    const START_OF_SCAN: u8 = 0xda;
    let mut at = 2;
    let exif = loop {
        let [0xff, kind, high, low] = *file.get(at..)?.first_chunk()? else { return None };
        let length = usize::from(u16::from_be_bytes([high, low]));
        let part = file.get(at + 4..(at + 2).checked_add(length)?)?;
        if kind == APP1 && part.starts_with(b"Exif\0\0") {
            break &part[6..];
        }
        if kind == START_OF_SCAN {
            return None;
        }
        at += 2 + length;
    };
    let is_little = exif.starts_with(b"II");
    let u16_at = |at: usize| {
        let bytes = *exif.get(at..)?.first_chunk()?;
        Some(if is_little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) })
    };
    let u32_at = |at: usize| {
        let bytes = *exif.get(at..)?.first_chunk()?;
        Some(if is_little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) })
    };
    let table = u32_at(4)? as usize;
    let count = usize::from(u16_at(table)?);
    (0..count)
        .map(|index| table + 2 + index * 12)
        .find(|&at| u16_at(at) == Some(0x112))
        .and_then(|entry| u16_at(entry + 8))
}

/// Turns and mirrors a picture so that it stands upright.
fn turn(
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
    orientation: u16,
) -> Result<Bitmap, Problem> {
    if pixels.len() < width * height {
        return Err(Problem::Damaged);
    }
    if orientation == 1 {
        return finish(width, height, pixels);
    }
    let (right, bottom) = (width - 1, height - 1);
    let (new_width, new_height) = if orientation >= 5 { (height, width) } else { (width, height) };
    let mut turned = Vec::with_capacity(pixels.len());
    for y in 0..new_height {
        for x in 0..new_width {
            let (from_x, from_y) = match orientation {
                2 => (right - x, y),
                3 => (right - x, bottom - y),
                4 => (x, bottom - y),
                5 => (y, x),
                6 => (y, bottom - x),
                7 => (right - y, bottom - x),
                _ => (right - y, x),
            };
            turned.push(pixels[from_y * width + from_x]);
        }
    }
    finish(new_width, new_height, turned)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with Pillow: 24 × 16 pixels, the left half red, the right one blue.
    const SAMPLE: &[u8] = include_bytes!("../tests/sample.jpg");
    /// The same, in several steps from rough to fine, as many websites use it.
    const PROGRESSIVE: &[u8] = include_bytes!("../tests/progressive.jpg");
    const GRAY: &[u8] = include_bytes!("../tests/gray.jpg");
    /// The same, with a note that the camera was held on its side.
    const TURNED: &[u8] = include_bytes!("../tests/turned.jpg");

    fn is_red(pixel: u32) -> bool {
        (pixel >> 16 & 0xff) > 200 && pixel & 0xff < 60
    }

    #[test]
    fn photos_can_be_read() {
        let picture = crate::decode(SAMPLE).unwrap();
        assert_eq!((picture.width, picture.height), (24, 16));
        assert!(is_red(picture.row(8)[2]) && !is_red(picture.row(8)[21]));
        let turned = crate::decode(TURNED).unwrap();
        assert_eq!((turned.width, turned.height), (16, 24));
        assert!(is_red(turned.row(2)[8]) && !is_red(turned.row(21)[8]));
        let picture = crate::decode(PROGRESSIVE).unwrap();
        assert!(is_red(picture.row(8)[2]) && !is_red(picture.row(8)[21]));
        let gray = crate::decode(GRAY).unwrap().row(8)[2];
        assert_eq!((gray >> 16 & 0xff, gray >> 8 & 0xff), (gray & 0xff, gray & 0xff));
        crate::tests::survives_damage(PROGRESSIVE);
        crate::tests::survives_damage(SAMPLE);
        crate::tests::survives_damage(TURNED);
    }

    #[test]
    fn every_way_to_hold_a_camera() {
        let pixels: Vec<[u8; 4]> = (0..6).map(|n| [n, 0, 0, 255]).collect();
        let first = |orientation| {
            let picture = turn(3, 2, pixels.clone(), orientation).unwrap();
            (picture.width, picture.row(0).iter().map(|p| p >> 16 & 0xff).collect::<Vec<_>>())
        };
        assert_eq!(first(1), (3, vec![0, 1, 2]));
        assert_eq!(first(2), (3, vec![2, 1, 0]));
        assert_eq!(first(3), (3, vec![5, 4, 3]));
        assert_eq!(first(4), (3, vec![3, 4, 5]));
        assert_eq!(first(5), (2, vec![0, 3]));
        assert_eq!(first(6), (2, vec![3, 0]));
        assert_eq!(first(7), (2, vec![5, 2]));
        assert_eq!(first(8), (2, vec![2, 5]));
    }
}
