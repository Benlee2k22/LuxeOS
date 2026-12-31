use alloc::vec::Vec;

use luxe_graphics::Bitmap;

use crate::{Problem, check_size, finish};

fn u32_at(file: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*file.get(at..)?.first_chunk()?))
}

/// Reads BMP files without compression, with 8, 24 or 32 bits per pixel.
pub fn decode(file: &[u8]) -> Result<Bitmap, Problem> {
    let get = |at: usize| u32_at(file, at).ok_or(Problem::Damaged);
    let (start, header) = (get(10)? as usize, get(14)? as usize);
    let (width, height) = (get(18)? as i32, get(22)? as i32);
    let (bits, compression) = ((get(26)? >> 16) as usize, get(30)?);
    // 3 means that colours lie at unusual places. The usual ones are common.
    let is_plain = compression == 0 || compression == 3 && bits == 32;
    if header < 40 || !is_plain || ![8, 24, 32].contains(&bits) {
        return Err(Problem::Unknown);
    }
    let from_top = height < 0;
    let width = usize::try_from(width).map_err(|_| Problem::Damaged)?;
    let height = height.unsigned_abs() as usize;
    check_size(width, height)?;
    let stride = (width * bits).div_ceil(32) * 4;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        let row = if from_top { y } else { height - 1 - y };
        let begin = row.checked_mul(stride).and_then(|at| at.checked_add(start));
        let line = begin
            .and_then(|begin| file.get(begin..begin.checked_add(stride)?))
            .ok_or(Problem::Damaged)?;
        for x in 0..width {
            let color = match bits {
                8 => {
                    let at = 14 + header + usize::from(line[x]) * 4;
                    file.get(at..at + 3).ok_or(Problem::Damaged)?
                }
                _ => &line[x * bits / 8..],
            };
            pixels.push([color[2], color[1], color[0], 255]);
        }
    }
    finish(width, height, pixels)
}

#[cfg(test)]
mod tests {

    #[test]
    fn rows_start_at_the_bottom() {
        let mut file = b"BM".to_vec();
        for number in [0u32, 0, 54, 40, 2, 2, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
            file.extend(number.to_le_bytes());
        }
        file.extend([1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0]);
        let picture = crate::decode(&file).unwrap();
        assert_eq!(picture.row(0), [0xff09_0807, 0xff0c_0b0a]);
        assert_eq!(picture.row(1), [0xff03_0201, 0xff06_0504]);
        crate::tests::survives_damage(&file);
    }
}
