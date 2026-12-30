//! Turns the logo artwork into the pictures the kernel draws.

use std::fs::File;
use std::io::BufReader;

use crate::{Result, root};

struct Part {
    name: &'static str,
    /// Left, top, width and height in the artwork.
    area: (usize, usize, usize, usize),
    /// Width on a normal screen. High-resolution screens use twice as much.
    width: usize,
}

const PARTS: [Part; 2] = [
    Part { name: "mark", area: (362, 241, 537, 590), width: 102 },
    Part { name: "wordmark", area: (412, 910, 432, 80), width: 252 },
];

/// Darker values are noise in the black background.
const NOISE: f32 = 2.0;

struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 3]>,
}

pub fn generate() -> Result<()> {
    let folder = root().join("assets/logo");
    let artwork = read(&folder.join("luxe-os.png"))?;
    for part in &PARTS {
        let cropped = crop(&artwork, part.area)?;
        for scale in [1, 2] {
            let width = part.width * scale;
            let height = (width * cropped.height).div_ceil(cropped.width);
            let small = transpose(&resize(&cropped, width));
            let picture = transpose(&resize(&small, height));
            let mut file = b"LXI1".to_vec();
            file.extend(u16::try_from(picture.width)?.to_le_bytes());
            file.extend(u16::try_from(picture.height)?.to_le_bytes());
            file.extend(picture.pixels.iter().flatten().map(|value| value.round() as u8));
            let suffix = if scale == 2 { "-2x" } else { "" };
            let path = folder.join(format!("{}{suffix}.lxi", part.name));
            std::fs::write(&path, &file)?;
            println!("{} ({} bytes)", path.display(), file.len());
        }
    }
    Ok(())
}

fn read(path: &std::path::Path) -> Result<Picture> {
    let mut reader = png::Decoder::new(BufReader::new(File::open(path)?)).read_info()?;
    let mut bytes = vec![0; reader.output_buffer_size().ok_or("the logo is too large")?];
    let info = reader.next_frame(&mut bytes)?;
    if (info.color_type, info.bit_depth) != (png::ColorType::Rgb, png::BitDepth::Eight) {
        return Err("the logo must be an 8-bit RGB picture on black".into());
    }
    let clean = |value: u8| if f32::from(value) <= NOISE { 0.0 } else { f32::from(value) };
    let pixels = bytes.as_chunks::<3>().0.iter().map(|pixel| pixel.map(clean)).collect();
    Ok(Picture { width: info.width as usize, height: info.height as usize, pixels })
}

fn crop(from: &Picture, (x, y, width, height): (usize, usize, usize, usize)) -> Result<Picture> {
    if x + width > from.width || y + height > from.height {
        return Err("the logo artwork has changed size. Update PARTS in logo.rs".into());
    }
    let row = |row: usize| from.pixels[row * from.width + x..][..width].iter().copied();
    Ok(Picture { width, height, pixels: (y..y + height).flat_map(row).collect() })
}

fn transpose(from: &Picture) -> Picture {
    let column = |x: usize| (0..from.height).map(move |y| from.pixels[y * from.width + x]);
    Picture {
        width: from.height,
        height: from.width,
        pixels: (0..from.width).flat_map(column).collect(),
    }
}

/// Changes the width with a Catmull-Rom filter, which keeps edges sharp.
fn resize(from: &Picture, width: usize) -> Picture {
    let step = from.width as f32 / width as f32;
    let blur = step.max(1.0);
    let filter = |distance: f32| {
        let x = (distance / blur).abs();
        if x < 1.0 {
            1.5 * x * x * x - 2.5 * x * x + 1.0
        } else if x < 2.0 {
            -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0
        } else {
            0.0
        }
    };
    let mut pixels = Vec::with_capacity(width * from.height);
    for row in from.pixels.chunks_exact(from.width) {
        for x in 0..width {
            let centre = (x as f32 + 0.5) * step - 0.5;
            let reach = (2.0 * blur).ceil() as isize;
            let mut sum = [0.0; 3];
            let mut total = 0.0;
            for at in centre as isize - reach..=centre as isize + reach + 1 {
                let weight = filter(at as f32 - centre);
                let pixel = row[at.clamp(0, from.width as isize - 1) as usize];
                for (sum, value) in sum.iter_mut().zip(pixel) {
                    *sum += weight * value;
                }
                total += weight;
            }
            pixels.push(sum.map(|value| (value / total).clamp(0.0, 255.0)));
        }
    }
    Picture { width, height: from.height, pixels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resizing_keeps_flat_areas_and_order() {
        let mut pixels = vec![[200.0; 3]; 40];
        pixels[..20].fill([0.0; 3]);
        let half = resize(&Picture { width: 40, height: 1, pixels }, 20);
        assert_eq!(half.pixels[2], [0.0; 3]);
        assert!((half.pixels[17][0] - 200.0).abs() < 0.01);
    }
}
