//! Accessibility exposure of the text, without a platform accessibility
//! API in it: every visual row of every laid-out block becomes a
//! [`TextRunNode`](crate::extension::a11y::TextRunNode) — its value, per-character byte lengths, positions,
//! widths and word starts, its bounds, and where it sits in a table — and
//! every other block's text is there too, without the geometry. Rows
//! longer than [`MAX_CHARS_PER_RUN`] characters are split into chunks,
//! because AccessKit's `word_starts` are `u8` indices and every other
//! platform tree this has been checked against indexes runs the same way.
//!
//! The shape is egui's `accesskit_text.rs`.
//!
//! # Blocks that are not laid out
//!
//! The view lays out only the blocks near the screen. A screen reader's
//! read-all, its find and its moves by paragraph need the whole text
//! (docs/accessibility/whole-text-study.md), so while one is connected
//! the view's snapshot ([`crate::extension::a11y::A11ySnapshot`]) has
//! every block's runs: a laid-out block's as above, and any other block's
//! from its text alone, made without shaping it
//! ([`crate::extension::layout::DocumentLayout::spoken_blocks_built`]) and kept
//! until its text changes. Such a run has no geometry
//! ([`TextRunNode::geometry`](crate::extension::a11y::TextRunNode::geometry)): AccessKit then answers no rectangles for a
//! range over it, and a hit test lands on its first character, which is
//! what text with nowhere on the screen to be can answer. Each line of its
//! paragraph is one line; its rows are never guessed.
//!
//! **A block reads exactly the same characters either way**, at the same
//! indices: the atoms' and tokens' texts, the drawn runs, the hidden text
//! left out and the placeholders read, because both are read from the
//! same text half of the block's layout. That is what keeps a
//! platform that counts positions over the whole text (macOS) at the same
//! place as scrolling lays blocks out. Only the runs' cuts and their
//! node ids change when a block is laid out: its one line becomes rows.
//!
//! An inline container whose view names it (a citation, a mention) is an
//! element of its own over the runs of its characters ([`InlineA11yNode`](crate::extension::a11y::InlineA11yNode)):
//! a row is cut at its edges, and the snapshot a front end builds its tree
//! from ([`crate::extension::a11y::A11ySnapshot`]) says which runs and
//! inlines are whose children.
//!
//! An adapter turns these into the platform's nodes and maps a selection
//! back: `run_position_at` and `selection_runs_at` answer "which run, and
//! which character in it" for a `(block, character offset)` pair. Every
//! block with text is in the view's runs, so an end is always where it
//! is; an end in a block with no run (a block atom, a block hidden with
//! nothing in its place) is reported at the start of the text after it
//! rather than dropped — without that the node's selection flickers
//! between present and absent, and AccessKit only reports a change when
//! the *previous* tree had one too. GPUI's half of the bridge is
//! `crate::gpui::a11y`.
//!
//! # Line and paragraph ends
//!
//! AccessKit's text model (`accesskit_consumer`'s `text` module) reads a
//! text node's text as its runs' values joined with nothing between them:
//! the string for a range, the node's characters, every index a platform
//! counts. A line ends at a run with no `next_on_line`, and a paragraph at
//! a line end whose value ends with `\n`. So, for the runs of the exposed
//! blocks:
//!
//! - **A block's last run ends with `\n`**, except the last block's: one `\n` between two blocks, so the string reads
//!   `…lorem.\nSpeaker B…`, and a block's end is a line end and a
//!   paragraph end. That `\n` ([`TextRunNode::ends_paragraph`](crate::extension::a11y::TextRunNode::ends_paragraph)) is no
//!   character of the block: it has no width, it stands where the row's
//!   text ends, and both its index and the index after it map to the
//!   block's end, so a caret at the end of a paragraph is reported before
//!   it and every position stays exact against the document.
//! - **A soft-wrapped row ends with nothing added**: the next row's run
//!   follows with no separator, so the paragraph's text reads as written,
//!   and a row is still a line of its own (no `next_on_line`).
//! - A row that ends at a hard break ends with that break's `\n`, which
//!   is a character of the block.
//! - An empty paragraph is a line: one run, its `\n` alone (nothing, when
//!   it is the last block), with the row's place and height, where a caret
//!   sits.
//! - A block atom (a rule, an image block) holds no text and has no run:
//!   what it says is its node's own. A selection on it is reported at the
//!   start of the text after it.
//!
//! # The node
//!
//! The editor's accessibility node, decided once for every front end:
//! what the node says about itself (`FrontEnd::a11y_node`), the runs and
//! the selection it exposes each frame (`Bound::a11y_snapshot`), and
//! what assistive technology may ask of it
//! ([`super::View::accessibility_action`]).
//!
//! What is left to a front end is the platform's: building its nodes from
//! these, with node ids of its own, and turning an incoming request's
//! node ids back into run indices ([`RunPosition`]). Back to document
//! positions ([`crate::adapter::front_end::a11y::document_position`]), which requests
//! edit, and whether the view takes an edit at all are here.

#[doc(hidden)]
pub use crate::view::a11y::{A11yStats, stats};
pub use crate::view::a11y::{
    MAX_CHARS_PER_RUN, RunPosition, document_position, text_runs_with_tables,
};
#[cfg(feature = "internals")]
pub use crate::view::a11y::{NamedInline, named_inlines, text_runs};
pub use crate::view::accessible::{A11yNode, A11yRequest};
