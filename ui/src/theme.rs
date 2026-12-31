use luxe_graphics::{Color, palette};

/// Colours of an interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub background: Color,
    /// Areas that stand out from the background.
    pub card: Color,
    /// Controls.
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
        background: palette::MIDNIGHT_BLACK,
        card: palette::GRAPHITE,
        surface: Color(0x2a_2a_33),
        raised: Color(0x38_38_43),
        line: Color(0x2c_2c_34),
        accent: palette::ELECTRIC_PURPLE,
        accent_soft: palette::SOFT_PURPLE,
        text: palette::PLATINUM_WHITE,
        quiet: palette::SECONDARY_TEXT,
        on_accent: Color(0xff_ff_ff),
    };
}
