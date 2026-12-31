use luxe_graphics::{Color, palette};

/// Colours of an interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub background: Color,
    /// Controls and cards.
    pub surface: Color,
    /// Controls under the mouse.
    pub raised: Color,
    pub line: Color,
    pub accent: Color,
    /// The accent under the mouse.
    pub accent_soft: Color,
    pub text: Color,
    pub quiet: Color,
    /// Text on the accent.
    pub on_accent: Color,
}

impl Theme {
    pub const DARK: Self = Self {
        background: palette::GRAPHITE,
        surface: palette::SURFACE_GREY,
        raised: Color(0x34_34_38),
        line: Color(0x34_34_38),
        accent: palette::ELECTRIC_PURPLE,
        accent_soft: palette::SOFT_PURPLE,
        text: palette::PLATINUM_WHITE,
        quiet: palette::SECONDARY_TEXT,
        on_accent: Color(0xff_ff_ff),
    };
}
