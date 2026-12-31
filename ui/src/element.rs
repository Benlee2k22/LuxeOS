use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    Title,
    Heading,
    Body,
    Quiet,
}

/// A piece of a row in a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    /// Before scaling. The cell with 0 takes the rest.
    pub width: i32,
    /// Numbers stand at the right.
    pub right: bool,
    pub quiet: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Normal,
    /// Less important, such as brackets.
    Quiet,
    /// The one that finishes the work.
    Main,
}

/// A piece of an interface. `M` is what the program receives.
pub enum Element<M> {
    Text {
        text: String,
        style: TextStyle,
    },
    /// Without a message it cannot be pressed.
    Button {
        label: String,
        primary: bool,
        message: Option<M>,
    },
    Toggle {
        label: String,
        on: bool,
        message: M,
    },
    /// One of a few options.
    Choice {
        options: Vec<String>,
        chosen: usize,
        message: fn(usize) -> M,
    },
    /// A whole number from 0 to `max`.
    Slider {
        value: i32,
        max: i32,
        message: fn(i32) -> M,
    },
    /// A line of text to type. `hint` shows while it is empty.
    Field {
        text: String,
        hint: String,
        message: fn(String) -> M,
    },
    Progress {
        value: i32,
        max: i32,
    },
    /// A row of a list, as wide as there is room. Without a message it is the
    /// titles above it.
    Item {
        cells: Vec<Cell>,
        selected: bool,
        message: Option<M>,
    },
    /// A large key, as on a calculator. Fills its place.
    Key {
        label: String,
        kind: KeyKind,
        message: M,
    },
    /// Large text at the right, made smaller until it fits.
    Number {
        text: String,
        size: u16,
        quiet: bool,
    },
    /// Values from 0 to 1000 over time, the newest at the right.
    Graph {
        values: Vec<i32>,
    },
    /// A thin line between parts.
    Line,
    /// An empty place of this size.
    Space(i32),
    /// An empty place that takes all the room that is left.
    Fill,
    Row {
        gap: i32,
        children: Vec<Element<M>>,
    },
    Column {
        gap: i32,
        padding: i32,
        children: Vec<Element<M>>,
    },
    /// Takes all the room that is left in a row.
    Wide(Box<Element<M>>),
    /// Takes a share of the height that is left in a column.
    Tall(Box<Element<M>>),
    /// Takes a share of the height as well and shows a part of something longer.
    /// There can be one in a window.
    Scroll(Box<Element<M>>),
    /// Stands out from the background.
    Card(Box<Element<M>>),
}

pub fn text<M>(text: impl Into<String>, style: TextStyle) -> Element<M> {
    Element::Text { text: text.into(), style }
}

pub fn button<M>(label: impl Into<String>, message: M) -> Element<M> {
    Element::Button { label: label.into(), primary: false, message: Some(message) }
}

pub fn row<M>(children: impl Into<Vec<Element<M>>>) -> Element<M> {
    Element::Row { gap: 12, children: children.into() }
}

pub fn column<M>(children: impl Into<Vec<Element<M>>>) -> Element<M> {
    Element::Column { gap: 12, padding: 0, children: children.into() }
}

impl<M> Element<M> {
    /// Whether it takes a share of the height that is left in a column.
    pub(crate) fn is_tall(&self) -> bool {
        matches!(self, Self::Fill | Self::Tall(_) | Self::Scroll(_))
    }

    /// Whether mouse and keyboard can do something with it.
    pub(crate) fn is_control(&self) -> bool {
        match self {
            Self::Button { message, .. } | Self::Item { message, .. } => message.is_some(),
            Self::Toggle { .. }
            | Self::Choice { .. }
            | Self::Slider { .. }
            | Self::Key { .. }
            | Self::Field { .. } => true,
            _ => false,
        }
    }

    /// Whether it takes the room that is left in a row.
    pub(crate) fn is_wide(&self) -> bool {
        matches!(
            self,
            Self::Slider { .. }
                | Self::Field { .. }
                | Self::Progress { .. }
                | Self::Item { .. }
                | Self::Key { .. }
                | Self::Number { .. }
                | Self::Graph { .. }
                | Self::Scroll(_)
                | Self::Tall(_)
                | Self::Fill
                | Self::Wide(_)
                | Self::Card(_)
        )
    }
}
