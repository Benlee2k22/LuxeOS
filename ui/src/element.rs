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
    /// Whether mouse and keyboard can do something with it.
    pub(crate) fn is_control(&self) -> bool {
        match self {
            Self::Button { message, .. } => message.is_some(),
            Self::Toggle { .. }
            | Self::Choice { .. }
            | Self::Slider { .. }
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
                | Self::Fill
                | Self::Wide(_)
                | Self::Card(_)
        )
    }
}
