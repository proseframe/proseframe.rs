//! Table geometry: where a grid's columns, rows and cells sit in document
//! space, and the two hit tests a table adds (which slot is under a point,
//! and which column edge a resize handle is on).
//!
//! Nothing here shapes text or touches a window. [`crate::extension::layout::
//! DocumentLayout`] owns one [`TableBox`] per table of the document and
//! places every cell's blocks inside it; this module is the arithmetic
//! that decides the boxes.
//!
//! # Attribution
//!
//! The column-width rule is a port of prosemirror-tables'
//! `tableview.ts::updateColumnsOnResize` and the resize behavior of its
//! `columnresizing.ts` (MIT, Copyright (C) 2015-2016 by Marijn Haverbeke
//! and others); [`TableStyle`](crate::view::typography::TableStyle)'s `min_column_width` and
//! `default_column_width` are its `cellMinWidth` and
//! `defaultCellMinWidth`, and their defaults are its values. The grab geometry around the hairline —
//! `HANDLE_GRAB` on each side of the boundary — is gpui-kit's
//! (`crates/component/src/table/state.rs`, Apache-2.0). See the crate's
//! `NOTICE`.

#[cfg(feature = "internals")]
pub use crate::view::tables::HANDLE_GRAB;
pub use crate::view::tables::TableBox;
