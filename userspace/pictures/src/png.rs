use alloc::vec;
use alloc::vec::Vec;

use luxe_graphics::Bitmap;
use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

use crate::{Problem, check_size, finish};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

struct Header {
    width: usize,
    height: usize,
    /// Bits per part of a pixel.
    depth: usize,
    kind: u8,
    interlaced: bool,
}

impl Header {
    /// Parts of a pixel, such as red.
    fn parts(&self) -> usize {
        match self.kind {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        }
    }

    /// Bytes for a row of pixels.
    fn row(&self, width: usize) -> usize {
        (width * self.parts() * self.depth).div_ceil(8)
    }
}

/// The seven steps of an interlaced picture: first pixel and distance to the
/// next one, across and down.
const STEPS: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

pub fn decode(file: &[u8]) -> Result<Bitmap, Problem> {
    let mut rest = file.strip_prefix(&SIGNATURE).ok_or(Problem::Damaged)?;
    let mut header = None;
    let mut palette = Vec::new();
    let mut hidden = Vec::new();
    let mut data = Vec::new();
    while let Some((&length, after)) = rest.split_first_chunk::<4>() {
        let length = u32::from_be_bytes(length) as usize;
        let (Some(kind), Some(body)) =
            (after.get(..4), after.get(4..).and_then(|b| b.get(..length)))
        else {
            break;
        };
        match kind {
            b"IHDR" => header = Some(read_header(body)?),
            b"PLTE" => palette = body.as_chunks::<3>().0.to_vec(),
            b"tRNS" => hidden = body.to_vec(),
            b"IDAT" => data.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        // The checksum at the end of each part is not looked at.
        rest = after.get(8 + length..).unwrap_or_default();
    }
    let header = header.ok_or(Problem::Damaged)?;
    let whole = [(0, 0, 1, 1)];
    let steps: &[_] = if header.interlaced { &STEPS } else { &whole };
    // Width and height of each step.
    let sizes: Vec<(usize, usize)> = steps
        .iter()
        .map(|&(x, y, across, down)| {
            let count =
                |size: usize, first: usize, step: usize| size.saturating_sub(first).div_ceil(step);
            (count(header.width, x, across), count(header.height, y, down))
        })
        .collect();
    let expected: usize =
        sizes.iter().filter(|size| size.0 > 0).map(|size| (header.row(size.0) + 1) * size.1).sum();
    let bytes = decompress_to_vec_zlib_with_limit(&data, expected).map_err(|_| Problem::Damaged)?;
    drop(data);

    let mut pixels = vec![[0; 4]; header.width * header.height];
    let mut rest = &bytes[..];
    for (&(x, y, across, down), (width, height)) in steps.iter().zip(sizes) {
        if width == 0 {
            continue;
        }
        let length = header.row(width);
        let mut above = vec![0; length];
        for row in 0..height {
            let (&filter, after) = rest.split_first().ok_or(Problem::Damaged)?;
            let (line, after) = after.split_at_checked(length).ok_or(Problem::Damaged)?;
            rest = after;
            let mut line = line.to_vec();
            let distance = (header.parts() * header.depth).div_ceil(8);
            unfilter(filter, &mut line, &above, distance)?;
            for column in 0..width {
                let pixel = read_pixel(&header, &line, column, &palette, &hidden)?;
                pixels[(y + row * down) * header.width + x + column * across] = pixel;
            }
            above = line;
        }
    }
    finish(header.width, header.height, pixels)
}

fn read_header(body: &[u8]) -> Result<Header, Problem> {
    let &[w0, w1, w2, w3, h0, h1, h2, h3, depth, kind, compression, filter, interlace] = body
    else {
        return Err(Problem::Damaged);
    };
    let width = u32::from_be_bytes([w0, w1, w2, w3]) as usize;
    let height = u32::from_be_bytes([h0, h1, h2, h3]) as usize;
    let is_possible = match kind {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    };
    if !is_possible || compression != 0 || filter != 0 || interlace > 1 {
        return Err(Problem::Damaged);
    }
    check_size(width, height)?;
    Ok(Header { width, height, depth: depth.into(), kind, interlaced: interlace == 1 })
}

/// Rows are stored as differences to what is left of them and above.
fn unfilter(filter: u8, line: &mut [u8], above: &[u8], distance: usize) -> Result<(), Problem> {
    for at in 0..line.len() {
        let left = if at >= distance { line[at - distance] } else { 0 };
        let corner = if at >= distance { above[at - distance] } else { 0 };
        let up = above[at];
        let guess = match filter {
            0 => return Ok(()),
            1 => left,
            2 => up,
            3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
            4 => {
                let (a, b, c) = (i16::from(left), i16::from(up), i16::from(corner));
                let (to_a, to_b, to_c) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                if to_a <= to_b && to_a <= to_c {
                    left
                } else if to_b <= to_c {
                    up
                } else {
                    corner
                }
            }
            _ => return Err(Problem::Damaged),
        };
        line[at] = line[at].wrapping_add(guess);
    }
    Ok(())
}

fn read_pixel(
    header: &Header,
    line: &[u8],
    column: usize,
    palette: &[[u8; 3]],
    hidden: &[u8],
) -> Result<[u8; 4], Problem> {
    let first = column * header.parts();
    // The value as it is stored, and with 8 bits.
    let raw = |part: usize| -> u16 {
        let index = first + part;
        match header.depth {
            16 => u16::from_be_bytes([line[index * 2], line[index * 2 + 1]]),
            8 => line[index].into(),
            depth => {
                let bit = index * depth;
                let shift = 8 - depth - bit % 8;
                (line[bit / 8] >> shift & ((1 << depth) - 1)).into()
            }
        }
    };
    let small = |part: usize| match header.depth {
        16 => (raw(part) >> 8) as u8,
        8 => raw(part) as u8,
        depth => (raw(part) * 255 / ((1 << depth) - 1)) as u8,
    };
    // One colour can stand for "nothing here".
    let is_hidden = |parts: usize| {
        hidden.len() >= parts * 2
            && (0..parts).all(|part| {
                u16::from_be_bytes([hidden[part * 2], hidden[part * 2 + 1]]) == raw(part)
            })
    };
    let solid = |is_hidden: bool| if is_hidden { 0 } else { 255 };
    Ok(match header.kind {
        0 => {
            let gray = small(0);
            [gray, gray, gray, solid(is_hidden(1))]
        }
        2 => [small(0), small(1), small(2), solid(is_hidden(3))],
        3 => {
            let index = usize::from(raw(0));
            let [r, g, b] = *palette.get(index).ok_or(Problem::Damaged)?;
            [r, g, b, hidden.get(index).copied().unwrap_or(255)]
        }
        4 => [small(0), small(0), small(0), small(1)],
        _ => [small(0), small(1), small(2), small(3)],
    })
}

/// Makes a PNG file from pixels without transparency, `0x00RRGGBB`.
pub fn encode(width: u32, height: u32, pixels: &[u32]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(pixels.len() * 3 + height as usize);
    for row in pixels.chunks_exact(width.max(1) as usize) {
        // Differences to the left compress well and are quick to make.
        raw.push(1);
        let mut left = [0; 3];
        for pixel in row {
            let [_, r, g, b] = pixel.to_be_bytes();
            let new = [r, g, b];
            raw.extend(new.iter().zip(left).map(|(new, left)| new.wrapping_sub(left)));
            left = new;
        }
    }
    let mut file = SIGNATURE.to_vec();
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    add(&mut file, b"IHDR", &header);
    add(&mut file, b"IDAT", &compress_to_vec_zlib(&raw, 3));
    add(&mut file, b"IEND", &[]);
    file
}

fn add(file: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    file.extend((body.len() as u32).to_be_bytes());
    let start = file.len();
    file.extend(kind);
    file.extend(body);
    let mut sum = u32::MAX;
    for byte in &file[start..] {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            sum = if sum & 1 != 0 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 };
        }
    }
    file.extend((!sum).to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_pictures_can_be_read() {
        let pixels: Vec<u32> = (0..70 * 30).map(|n| (n * 7919) & 0xffffff).collect();
        let file = encode(70, 30, &pixels);
        let picture = crate::decode(&file).unwrap();
        assert_eq!((picture.width, picture.height), (70, 30));
        assert!((0..30).flat_map(|y| picture.row(y)).map(|p| p & 0xffffff).eq(pixels));
        crate::tests::survives_damage(&file);
    }

    /// Files from `tests/make.py`, each with the same picture in another form.
    #[test]
    fn all_kinds_look_the_same() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/");
        let read = |name: &str| std::fs::read(format!("{folder}{name}.png")).unwrap();
        let expected = crate::decode(&read("rgb")).unwrap();
        for name in ["rgba", "palette", "interlaced", "rgb16"] {
            let file = read(name);
            assert!(crate::decode(&file).unwrap() == expected, "{name}");
            crate::tests::survives_damage(&file);
        }
        let gray = crate::decode(&read("gray1")).unwrap();
        assert_eq!((gray.row(0)[0], gray.row(0)[8]), (0xff00_0000, 0xffff_ffff));
    }
}
