//! An egui front end for [`crate::view`].
//!
//! **Experimental: the core team does not actively develop it, and
//! contributors are welcome to take it on.** It exists to find out
//! whether `proseframe::view`'s interaction seam is really framework-neutral,
//! by driving it from an **immediate mode** framework — one that redraws
//! everything every frame and keeps no widgets — which is the opposite of
//! GPUI's retained model.
//!
//! It covers the **display** (the document on screen, wrapped, marked
//! up, virtualized, with tables, a caret and a selection); the pointer,
//! the keyboard and the clipboard (click, double, triple and drag
//! selection, typing, the shortcuts, the input rules, tables, and copy
//! and paste through a clipboard egui will not let you read:
//! [`clipboard`] says what that costs); the input method (`ime`:
//! egui's composition events on `crate::adapter::front_end::ime`, and the caret
//! rectangle that is also what turns an input method on); and
//! accessibility ([`a11y`]: every visual row as an AccessKit `TextRun`
//! under the widget's own node, the selection over them, and the
//! actions coming back). Node views ([`crate::extension::node`]) show their
//! own widgets in a child `Ui` at each node's frame ([`EguiNodeView`]).
//!
//! ```no_run
//! use proseframe::document::{Initial, Memory, Profile, Session};
//! use proseframe::egui::EditorWidget;
//! use proseframe::model::Schema;
//! use proseframe::{Document, SurfaceConfig};
//!
//! let profile = Profile::new("notes", Schema::builtin(), SurfaceConfig::rich_text());
//! let doc = Document::create(Memory, profile, Session::new("p-17"), Initial::new())?;
//! let ctx = egui::Context::default();
//! let mut widget = EditorWidget::new(doc.clone(), &ctx);
//! // ... inside an `egui::CentralPanel`: `widget.ui(ui);`
//! # Ok::<(), proseframe::document::Error>(())
//! ```
//!
//! It depends on `proseframe::view` and `egui` and on nothing else: no
//! `gpui`. (`eframe` is only the example's window.)
//!
//! **Right-to-left text.** The view orders each row by the Unicode
//! Bidirectional Algorithm and asks for each directional run on its own
//! ([`crate::extension::layout`]). epaint shapes each run of one face in
//! the direction its script suggests, so Hebrew and Arabic words are drawn
//! right to left and Arabic joined, and [`shaper::EguiShaper`] reads each
//! word's glyphs back to its letters: rows break in reading order, and the
//! caret, clicks and selections fall on the letters as drawn. The bundled
//! faces have no Hebrew or Arabic, so add a face that does. Two things it
//! cannot do: a line set in one face that has both the letters and the
//! spaces between them stays on one row, wider than the column, and a
//! bracket from another face than its letters is drawn unmirrored.

pub mod a11y;
#[cfg(feature = "internals")]
mod binding;
pub mod clipboard;
mod doors;
pub mod fonts;
pub(crate) mod ime;
pub(crate) mod input;
mod node;
pub mod shaper;
mod toolkit;
mod widget;

#[cfg(feature = "internals")]
pub use binding::TextBinding;
pub use doors::{WidgetNodes, WidgetStyleMut};
pub use node::EguiNodeView;
pub use widget::EditorWidget;
