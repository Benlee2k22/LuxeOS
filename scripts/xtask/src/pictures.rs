//! Turns PNG files into QOI files, which Luxe OS can read.
//!
//! The format is described at <https://qoiformat.org>.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use crate::Result;

/// Reads a PNG file with 8 bits per channel and returns a QOI file.
pub fn convert(path: &Path) -> Result<Vec<u8>> {
    let mut decoder = png::Decoder::new(BufReader::new(File::open(path)?));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let mut bytes = vec![0; reader.output_buffer_size().ok_or("the picture is too large")?];
    let info = reader.next_frame(&mut bytes)?;
    let bytes = &bytes[..info.buffer_size()];
    let pixels: Vec<[u8; 4]> = match info.color_type {
        png::ColorType::Rgb => {
            bytes.as_chunks::<3>().0.iter().map(|&[r, g, b]| [r, g, b, 255]).collect()
        }
        png::ColorType::Rgba => bytes.as_chunks::<4>().0.to_vec(),
        other => return Err(format!("{}: cannot use {other:?}", path.display()).into()),
    };
    Ok(encode(info.width, info.height, &pixels))
}

fn encode(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    let mut file = b"qoif".to_vec();
    file.extend(width.to_be_bytes());
    file.extend(height.to_be_bytes());
    file.extend([4, 0]);
    let mut seen = [[0u8; 4]; 64];
    let mut last = [0, 0, 0, 255];
    let mut run = 0;
    for &pixel in pixels {
        if pixel == last {
            run += 1;
            if run == 62 {
                file.push(0xc0 | (run - 1));
                run = 0;
            }
            continue;
        }
        if run > 0 {
            file.push(0xc0 | (run - 1));
            run = 0;
        }
        let [r, g, b, a] = pixel;
        let index =
            pixel.iter().zip([3, 5, 7, 11]).map(|(&v, by)| usize::from(v) * by).sum::<usize>();
        let index = index % 64;
        let change = |at: usize| pixel[at].wrapping_sub(last[at]) as i8;
        let (red, green, blue) = (change(0), change(1), change(2));
        if seen[index] == pixel {
            file.push(index as u8);
        } else if a != last[3] {
            file.extend([0xff, r, g, b, a]);
        } else if [red, green, blue].iter().all(|v| (-2..2).contains(v)) {
            file.push(0x40 | ((red + 2) << 4 | (green + 2) << 2 | (blue + 2)) as u8);
        } else {
            let (red, blue) = (red.wrapping_sub(green), blue.wrapping_sub(green));
            let is_near = |v: i8| (-8..8).contains(&v);
            if (-32..32).contains(&green) && is_near(red) && is_near(blue) {
                file.push(0x80 | (green + 32) as u8);
                file.push(((red + 8) << 4) as u8 | (blue + 8) as u8);
            } else {
                file.extend([0xfe, r, g, b]);
            }
        }
        seen[index] = pixel;
        last = pixel;
    }
    if run > 0 {
        file.push(0xc0 | (run - 1));
    }
    file.extend([0, 0, 0, 0, 0, 0, 0, 1]);
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxe_graphics::{Bitmap, Color, Rect, Surface};

    #[test]
    fn pictures_survive_the_way() {
        let mut random = 7u32;
        let pixels: Vec<[u8; 4]> = (0..90 * 40)
            .map(|index| {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = if index % 7 < 4 { (random >> 24) as u8 % 9 } else { 0 };
                let step = (index / 90 * 6) as u8;
                [step.wrapping_add(noise), step, (random >> 30) as u8 * 60, 255]
            })
            .collect();
        let picture = Bitmap::decode(&encode(90, 40, &pixels)).unwrap();
        let mut seen = vec![0; 90 * 40];
        let mut surface = Surface::new(&mut seen, 90, 40).unwrap();
        surface.fill(Rect::new(0, 0, 90, 40), Color(0x123456));
        surface.bitmap(&picture, 0, 0, 255);
        let expected = |[r, g, b, _]: &[u8; 4]| u32::from_be_bytes([0, *r, *g, *b]);
        assert!(pixels.iter().map(expected).eq(seen));
    }
}
