//! Luxe UI: the controls of Luxe OS programs.
//!
//! A program describes what its window should look like as a tree of
//! [`Element`]s, made from its own state. After every change it describes all of
//! it again, and Luxe UI finds out which parts of the picture are different.
//! Only those are drawn.
//!
//! Nothing here depends on the system, so all of it runs in ordinary tests.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;

use luxe_abi::{Key, Modifiers};

pub mod design;
pub mod document;
pub mod editing;
mod element;
mod interface;
mod layout;
mod scene;
mod theme;

pub use element::{Cell, Element, KeyKind, TextStyle, button, column, row, text};
pub use interface::{Clipboard, Input, Interface};
pub use scene::{Fonts, Scene, Shape, Weight};
pub use theme::Theme;

/// A program with a window.
pub trait App {
    /// What can happen in the window, such as "the button was pressed".
    type Message: Clone;

    /// Describes the contents of the window.
    fn view(&self) -> Element<Self::Message>;

    /// Changes the state.
    fn update(&mut self, message: Self::Message);

    /// What a key means that no control wanted.
    fn key(&self, _key: Key, _modifiers: Modifiers) -> Option<Self::Message> {
        None
    }

    /// Text from the clipboard that belongs to no field.
    fn paste(&self, _text: &str) -> Option<Self::Message> {
        None
    }

    /// Text that the last message put on the clipboard.
    fn take_copy(&mut self) -> Option<String> {
        None
    }

    /// A file, folder or program that the last message wants to open.
    fn take_path(&mut self) -> Option<String> {
        None
    }

    /// Whether the last message changed settings of the desktop.
    fn changes_desktop(&mut self) -> bool {
        false
    }

    /// Whether the last message led to another page, which starts at its top.
    fn is_new_page(&mut self) -> bool {
        false
    }

    /// A message to receive again and again, and the time between two in
    /// microseconds. `None` lets the program sleep until something happens.
    fn timer(&self) -> Option<(u64, Self::Message)> {
        None
    }
}
