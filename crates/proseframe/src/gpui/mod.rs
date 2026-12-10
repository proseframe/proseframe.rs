//! The GPUI adapter for the editor: the window half of the view.
//!
//! The framework-neutral half — layout, shaping, typography, theme,
//! editing, tables, glyph enumeration and the extension API — is
//! [`crate::view`]. What is here is what needs a `Window` or an `App`.
//!
//! - [`EditorView`] is a GPUI entity over a
//!   [`crate::adapter::front_end::View`]; its element lays the view out,
//!   paints it and exposes it to assistive technology through the view's
//!   doors. One frame's work is neutral and returns document space
//!   ([`crate::adapter::front_end::View::frame`]); the element adds the
//!   column's window origin.
//! - [`shaper`] is GPUI's [`crate::extension::shaper::Shaper`]:
//!   [`shaper::GpuiShaper`] and the shaped line it hands back.
//! - [`crate::extension::GpuiPainter`] is GPUI's [`crate::extension::Painter`], and
//!   the escape hatch back to the window for an extension that paints
//!   natively.
//! - The element's [`crate::adapter::front_end::paint::Hooks`] draw the four things
//!   [`crate::adapter::front_end::paint::run`] cannot express in the step list on this
//!   backend: a compositing layer, a block's shaped rows, a list marker
//!   and the default chip of an inline atom.
//! - [`fonts`] is the text system's font names (its UI font and the
//!   platform's monospace, which a view made with [`EditorView::new`]
//!   sets its text and code in unless an element around it names another
//!   family) and the registration that needs the `App`. The GPUI front
//!   end loads none of the font files the crate ships (those are the
//!   egui front end's).
//! - [`convert`] is the one place the editor's own colors, font
//!   identities, modifiers and cursors become GPUI's and back.
//! - [`GpuiNodeView`] is a node view ([`crate::extension::node`]) that also
//!   hosts a live GPUI element in its node, which `EditorElement` lays
//!   out at the node's frame in the frame the text moved
//!   ([`ViewNodes::set_node_view`](crate::gpui::ViewNodes::set_node_view)); [`nested_editor`](crate::extension::nested_editor) is the slot an
//!   editor nested in a node goes in.
//! - `a11y` turns rows into AccessKit `TextRun` nodes (egui's shape).
//! - `input` turns a `gpui::Keystroke` into the engine's. What happens
//!   *after* that — the extensions' first look, the routing, the gesture
//!   state, the paste — is the view's ([`crate::adapter::front_end::View`]); each
//!   handler of the element converts its event, delivers it through a door
//!   and applies the [`crate::adapter::front_end::Response`].
//! - The view's pasteboard adds the HTML flavor to the macOS clipboard,
//!   which `gpui::ClipboardItem` cannot carry at this rev.
//!
//! # Right-to-left text
//!
//! Not supported in this release: the view lays text out left to right
//! ([`crate::extension::layout`]). GPUI draws a right-to-left paragraph's glyphs where its
//! text system puts them, while the caret, clicks and selections follow
//! the characters' logical order, so the two disagree; nothing panics.
//!
//! # Writing another adapter
//!
//! This module is one backend, not the only possible one. A backend
//! implements five things and calls four: implement
//! [`crate::extension::shaper::Shaper`] over its text system (here
//! [`shaper::GpuiShaper`]), [`crate::extension::Painter`] over its drawing
//! API (here [`crate::extension::GpuiPainter`]), [`crate::adapter::front_end::paint::Hooks`] for what the
//! step list cannot express, [`crate::adapter::front_end::clipboard::Pasteboard`] over
//! the system clipboard, and the platform's own objects — the element,
//! focus, the input-method protocol bound to [`crate::adapter::front_end::ime`], and
//! the accessibility nodes (here [`EditorView`] and `a11y`).
//!
//! The layout model and the contracts of its geometry queries are
//! [`crate::extension::layout`]'s documentation, and the order of one frame's
//! work is [`crate::extension::frame`]'s.

pub(crate) mod a11y;
#[cfg(feature = "internals")]
mod binding;
pub mod block_drag;
mod compat;
pub mod convert;
pub(crate) mod doors;
pub mod fonts;
pub(crate) mod image;
pub(crate) mod input;
pub(crate) mod node;
mod paint_hooks;
pub(crate) mod painter;
mod pasteboard;
mod replay;
pub mod runs;
pub mod shaper;
mod toolkit;
mod view;

pub use doors::{ViewNodes, ViewStyle, ViewStyleMut};
pub(crate) use image::NodeImageElement;
pub(crate) use node::GpuiNodeView;
pub use replay::ReplayTotals;
pub use view::{CaretBlink, EditorEvent, EditorView};
