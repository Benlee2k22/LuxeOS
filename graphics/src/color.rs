/// An opaque colour stored as `0x00RRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    /// Mixes `self` over `under`. `coverage` runs from 0 (none) to 255 (full).
    pub fn over(self, under: Color, coverage: u8) -> Color {
        let (a, rest) = (u32::from(coverage), 255 - u32::from(coverage));
        // Red and blue fit into one number. Adding the upper half to the lower
        // one divides by 255 instead of 256.
        let both = (self.0 & 0xff00ff) * a + (under.0 & 0xff00ff) * rest + 0x80_00_80;
        let both = (both + (both >> 8 & 0xff00ff)) >> 8 & 0xff00ff;
        let green = (self.0 >> 8 & 0xff) * a + (under.0 >> 8 & 0xff) * rest + 0x80;
        let green = (green + (green >> 8)) & 0xff00;
        Color(both | green)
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
    pub const BACKGROUND_BLACK: Color = Color(0x050507);
    pub const GRAPHITE: Color = Color(0x18181b);
    pub const DARK_SURFACE: Color = Color(0x202027);
    pub const SURFACE_GREY: Color = Color(0x27272a);
    pub const ELECTRIC_PURPLE: Color = Color(0x8b5cf6);
    pub const SOFT_PURPLE: Color = Color(0xa78bfa);
    pub const LIGHT_LAVENDER: Color = Color(0xc4b5fd);
    /// Only for small details.
    pub const ACCENT_PINK: Color = Color(0xec4899);
    pub const PLATINUM_WHITE: Color = Color(0xfafafa);
    pub const SECONDARY_TEXT: Color = Color(0xa1a1aa);
    pub const DISABLED_TEXT: Color = Color(0x71717a);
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
        for strength in 0..=255u8 {
            for value in (0..=255u32).step_by(5) {
                let exact = (value * u32::from(strength) * 2 + 255) / 510;
                let mixed = Color(value * 0x010101).over(Color(0), strength);
                assert_eq!(mixed, Color(exact * 0x010101));
            }
        }
    }
}
