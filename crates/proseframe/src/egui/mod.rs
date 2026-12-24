//! An egui front end for [`crate::view`].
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

pub mod a11y;
pub mod clipboard;
mod doors;
pub mod fonts;
pub(crate) mod ime;
pub(crate) mod input;
mod node;
pub mod shaper;
mod toolkit;
mod widget;

pub use doors::{WidgetNodes, WidgetStyleMut};
pub use node::EguiNodeView;
pub use widget::EditorWidget;
