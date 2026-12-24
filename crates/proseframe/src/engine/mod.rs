//! The editing engine for Meaning's rich-text surfaces: commands, selection,
//! stored marks, IME composition, keymap, input rules and clipboard over
//! [`crate::model`]. Headless: nothing here knows about lines or pixels.
//!
//! # Attribution
//!
//! The table commands and the cell selection ([`tables`]) are a port of
//! [prosemirror-tables](https://github.com/ProseMirror/prosemirror-tables)
//! (MIT, Copyright (C) 2015-2016 by Marijn Haverbeke <marijnh@gmail.com>
//! and others). See `NOTICE` for the license and for what was ported.
//!
//! Find and replace ([`search`]) is a port of
//! [prosemirror-search](https://github.com/ProseMirror/prosemirror-search)
//! (MIT, Copyright (C) 2024 by Marijn Haverbeke <marijn@haverbeke.berlin>
//! and others); `NOTICE` has its license too.

macro_rules! decided {
    ($decision:expr) => {
        match $decision {
            Ok(value) => value,
            Err(reason) => return Ok($crate::engine::CommandStep::Rejected(reason)),
        }
    };
}

mod active;
pub(crate) mod binding;
pub mod block_cache;
mod blocks;
mod can;
mod capture_keys;
mod cell_paste;
pub mod clipboard;
pub mod command;
pub mod composition;
pub mod config;
mod containers;
pub mod drawn;
pub mod editing;
#[cfg(feature = "internals")]
pub mod editor;
#[cfg(not(feature = "internals"))]
pub(crate) mod editor;
mod fitter;
pub mod gap_cursor;
pub mod hidden;
pub mod html;
mod inline_editing;
pub mod input_rules;
mod joining;
pub mod keymap;
mod list_keymap;
mod list_numbering;
pub mod movement;
pub mod moving;
pub mod paste;
mod paste_rules;
pub mod plugin;
pub mod search;
pub mod segmentation;
pub mod selection;
pub mod stops;
pub mod structure;
pub mod suggest;
mod table_arrows;
pub mod tables;
mod tree;

pub use binding::FieldEdit;
pub use clipboard::ClipboardPayload;
pub use command::{
    Access, Applied, ArgValue, Case, Command, CommandArgs, CommandEffects, CommandSpec,
    CommandSpecWithoutEffect, CommandStep, Direction, Effect, Granularity, MoveUnit, Outcome,
    Placed, RolledBack, TextUnit, Writes,
};
pub use config::{Rejection, SurfaceConfig};
pub(crate) use editor::CustomCommand;
#[cfg(feature = "internals")]
pub use editor::Editor;
#[cfg(not(feature = "internals"))]
pub(crate) use editor::Editor;
pub use hidden::{
    HiddenKind, HiddenRange, HiddenText, HideAnnotations, HideMarks, Placeholder,
    PlaceholderBreaks, PlaceholderSize,
};
pub use html::{AtomCodecs, AtomElement, InlineText, InstanceCodec};
#[cfg(feature = "internals")]
pub use html::{from_html, from_html_with, to_html, to_html_with};
pub use keymap::{Keymap, Keystroke, Platform};
pub use moving::{Boundary, NodeRef};
pub use plugin::{CompositionAt, Request};
pub use selection::{CellSelection, Collapse, Selection};
pub use stops::Stop;
