//! Renders TrueType fonts to the bitmap format in `graphics/src/font.rs`.

use fontdue::{Font, FontSettings};

use crate::{Result, root};

struct Style {
    name: &'static str,
    source: &'static str,
    pixels: f32,
    /// Whether all characters have the same width. Such a font also gets the
    /// accented letters, because it has to show any text file.
    fixed: bool,
    /// Extra space between characters, as a fraction of the size.
    tracking: f32,
}

const EXTRA: &str = "…·×–—’“”°é£€¬¦";

const STYLES: [Style; 4] = [
    Style { name: "title", source: "-Regular", pixels: 24.0, fixed: false, tracking: -0.012 },
    Style { name: "body", source: "-Regular", pixels: 15.0, fixed: false, tracking: -0.006 },
    Style { name: "strong", source: "-Medium", pixels: 15.0, fixed: false, tracking: -0.006 },
    Style { name: "mono", source: "Mono-Regular", pixels: 15.0, fixed: true, tracking: 0.0 },
];

pub fn generate() -> Result<()> {
    let folder = root().join("assets/fonts");
    for style in &STYLES {
        let source = folder.join(format!("source/Geist{}.ttf", style.source));
        for scale in [1, 2] {
            let pixels = style.pixels * scale as f32;
            // The scale setting tells fontdue which size to be most exact at.
            let settings = FontSettings { scale: pixels, ..FontSettings::default() };
            let font = Font::from_bytes(std::fs::read(&source)?, settings)?;
            let suffix = if scale == 2 { "-2x" } else { "" };
            let path = folder.join(format!("{}{suffix}.lxf", style.name));
            let bytes = render(&font, style, pixels)?;
            std::fs::write(&path, &bytes)?;
            println!("{} ({} bytes)", path.display(), bytes.len());
        }
    }
    Ok(())
}

fn render(font: &Font, style: &Style, pixels: f32) -> Result<Vec<u8>> {
    let mut characters: Vec<char> = (' '..='~').chain(EXTRA.chars()).collect();
    if style.fixed {
        let more = ('\u{a0}'..='\u{17f}').chain("‹›•‘→←↑↓\u{fffd}".chars());
        characters.extend(more.filter(|&c| font.has_glyph(c)));
    }
    characters.sort_unstable();
    characters.dedup();

    let line = font.horizontal_line_metrics(pixels).ok_or("the font has no line metrics")?;
    let mut records = Vec::new();
    let mut coverage = Vec::new();
    for &c in &characters {
        if !font.has_glyph(c) {
            return Err(format!("the font has no character '{c}'").into());
        }
        let (metrics, bitmap) = font.rasterize(c, pixels);
        let top = metrics.ymin + metrics.height as i32;
        let advance = (metrics.advance_width + style.tracking * pixels) * 64.0;
        records.extend((c as u32).to_le_bytes());
        records.extend((coverage.len() as u32).to_le_bytes());
        records.extend((metrics.width as u16).to_le_bytes());
        records.extend((metrics.height as u16).to_le_bytes());
        records.extend((metrics.xmin as i16).to_le_bytes());
        records.extend((top as i16).to_le_bytes());
        records.extend((advance.round() as u16).to_le_bytes());
        records.extend([0, 0]);
        coverage.extend(bitmap);
    }

    let mut file = b"LXF1".to_vec();
    file.extend((characters.len() as u32).to_le_bytes());
    file.extend((line.ascent.round() as i16).to_le_bytes());
    file.extend((line.descent.round() as i16).to_le_bytes());
    file.extend((line.new_line_size.round() as u16).to_le_bytes());
    file.extend([0, 0]);
    file.extend(records);
    file.extend(coverage);
    Ok(file)
}
