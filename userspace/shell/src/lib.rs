//! The parts of the shell that need no system: understanding command lines,
//! editing them and the list of commands.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod commands;
mod editor;
mod parse;
mod pattern;

pub use commands::{COMMANDS, Command, Group, find, nearest};
pub use editor::{Action, Editor, Key, KeyDecoder};
pub use parse::{Job, Output, Stage, Word, join, parse, word_before};
pub use pattern::matches;
