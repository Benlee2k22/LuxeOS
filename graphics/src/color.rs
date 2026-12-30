/// An opaque colour stored as `0x00RRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    /// Mixes `self` over `under`. `coverage` runs from 0 (none) to 255 (full).
    pub fn over(self, under: Color, coverage: u8) -> Color {
        let a = u32::from(coverage);
        let mix = |shift: u32| {
            let top = (self.0 >> shift) & 0xff;
            let bottom = (under.0 >> shift) & 0xff;
            ((top * a + bottom * (255 - a) + 127) / 255) << shift
        };
        Color(mix(16) | mix(8) | mix(0))
    }

    /// Adds light that hides the colour below it by its own brightness.
    pub(crate) fn lit_by(self, [red, green, blue]: [u8; 3]) -> Color {
        let below = 255 - u32::from(red.max(green).max(blue));
        let mix = |light: u8, shift: u32| {
            (u32::from(light) + (((self.0 >> shift) & 0xff) * below + 127) / 255) << shift
        };
        Color(mix(red, 16) | mix(green, 8) | mix(blue, 0))
    }
}

/// The default Luxe OS colours.
pub mod palette {
    use super::Color;

    pub const MIDNIGHT_BLACK: Color = Color(0x09090b);
    pub const GRAPHITE: Color = Color(0x18181b);
    pub const SURFACE_GREY: Color = Color(0x27272a);
    pub const ELECTRIC_PURPLE: Color = Color(0x8b5cf6);
    pub const SOFT_PURPLE: Color = Color(0xa78bfa);
    pub const PLATINUM_WHITE: Color = Color(0xfafafa);
    pub const SECONDARY_TEXT: Color = Color(0xa1a1aa);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_is_exact_at_both_ends() {
        let (a, b) = (palette::ELECTRIC_PURPLE, palette::MIDNIGHT_BLACK);
        assert_eq!(a.over(b, 255), a);
        assert_eq!(a.over(b, 0), b);
        assert_eq!(Color(0xffffff).over(Color(0), 128), Color(0x808080));
    }
}
