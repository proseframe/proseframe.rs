//! The editing engine for Meaning's rich-text surfaces: commands, selection,
//! stored marks, IME composition, keymap, input rules and clipboard over
//! [`crate::model`]. Headless: nothing here knows about lines or pixels.
//!
//! # State model
//!
//! A [`crate::Document`] holds the engine's state: its content, a
//! [`Selection`] (anchor and head in document positions, always legal:
//! `1..=len()`, never on the root marker), optional *stored marks* (the
//! formatting the next typed text carries after a toggle on a collapsed
//! selection; cleared by any selection movement), an optional input
//! method's composition (ordinary document text tracked as a range), and
//! the profile's [`SurfaceConfig`].
//!
//! The selection is also recorded on the document as cursors after every
//! command, so Undo steps capture it and it survives a teammate's change.
//! Multi-step commands (paste, split-and-retype, compositions) are one Undo
//! step.
//!
//! # Driving it
//!
//! Run a command with [`crate::Document::execute`], or from code inside
//! [`crate::Document::edit`] with [`crate::document::Edit::execute`]. A view
//! looks each keystroke up in the [`Keymap`] and types unbound printable
//! keys. Each answers an [`Outcome`]: the model's
//! [`Change`](crate::model::Change)s, whether the selection moved, a
//! scroll hint, and for copy and cut the [`ClipboardPayload`]. A surface
//! that does not allow a command answers [`Outcome::Rejected`] instead of
//! failing.
//!
//! Anything that needs line geometry is the view's: it hit-tests a point
//! or computes the position one line up and runs [`Command::MoveTo`] with
//! the result. An input method goes through the view
//! ([`crate::adapter::front_end::View::ime`]).
//!
//! # Extending it
//!
//! An application layers its own behavior on the engine through five
//! seams, none of which the engine special-cases — the built-in input
//! rules are added the way a feature adds its own, and the default keymap
//! is the bottom layer of the same stack:
//!
//! | seam | entry point |
//! |---|---|
//! | custom commands | [`crate::document::Feature::command`], run by [`Command::Custom`] |
//! | command interception | [`crate::document::Plugin::allows`], [`crate::document::Plugin::rewrite`] |
//! | input rules | [`crate::document::Feature::input_rule`], [`input_rules::InputRule`] |
//! | clipboard transformers | [`crate::document::Plugin::on_copy`] / [`crate::document::Plugin::on_paste`] |
//! | keymap layers | [`crate::document::Feature::key`], [`Keymap::push_layer`] / [`Keymap::pop_layer`] |
//!
//! A plugin's hooks read the document and cannot run a command; a
//! follow-up write belongs in [`crate::document::Plugin::after_edit`],
//! inside the command's Undo step. A command run from inside another is
//! not shown to the plugins again, so replacing a command cannot recurse.
//! See [`plugin`].
//!
//! See `README.md` for the command list, the default keymap and the input
//! rules.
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
    HiddenKind, HiddenRange, HiddenText, HideAnnotations, HideMarks, Placeholder, PlaceholderSize,
};
pub use html::{AtomCodecs, AtomElement, InlineText, InstanceCodec};
#[cfg(feature = "internals")]
pub use html::{from_html, from_html_with, to_html, to_html_with};
pub use keymap::{Keymap, Keystroke, Platform};
pub use moving::{Boundary, NodeRef};
pub use plugin::{CompositionAt, Request};
pub use selection::{CellSelection, Collapse, Selection};
pub use stops::Stop;
