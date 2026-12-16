//! What one frame draws that the view owns, in document space, in
//! order.
//!
//! The view's *own* decoration — the code panel, the quads behind inline
//! code, a table's washes and hairlines, the selection, the quote bar,
//! the list marker, the caret, the composition underline, the default
//! atom chip — is arithmetic, ordering decisions and color choices,
//! none of them a backend's. Kept here, every backend draws the same
//! thing.
//!
//! [`steps`] is that decoration as one list. Every rectangle is in
//! **document space** (x from the content column's left edge, y from
//! the top of the first block, unscrolled), which is the space
//! [`crate::extension::Painter`] already draws in; the adapter adds its
//! origin.
//!
//! The adapter does not walk the list: [`run`] does, and it is the same
//! walk for every backend. A quad and the caret go through the
//! [`crate::extension::Painter`] the extensions already paint through —
//! one painting vocabulary, not two — and only what genuinely needs the
//! backend (a shaped line, a list marker, an atom's label, a renderer, a
//! decorator, an extension's layer) comes back out through [`Hooks`].
//!
//! # The order, and why it is this one
//!
//! 1. **Each block's own box**, in a compositing layer of its own
//!    ([`Step::BeginLayer`]): a code block's panel and the padded quads
//!    behind inline code, or, for a block an application claimed, its
//!    [`crate::extension::BlockRenderer`]. Below everything.
//! 2. **A table's box**: the header wash first, then the hairlines over
//!    it, then the outer frame. Below the text *and* below the
//!    selection, so a selected header still reads.
//!    Then **the inline nodes' drawing under the text**
//!    ([`Step::Inline`], [`crate::extension::inline::InlineNodeView::paint_below`]),
//!    in a compositing layer of its own, outer nodes first: over the
//!    block's box and the table, under the planes and the selection, so a
//!    node's tint never hides a highlight or a selected word in it.
//! 3. **`Layer::BelowSelection`**, below the selection, so a selection
//!    still reads over a highlight.
//! 4. **The selection**, under the text; a selected **block atom**'s box
//!    (a rule, an image: `prosemirror-view`'s `selectednode`), over the
//!    renderer that drew the atom in step 1, since an atom has no text
//!    for the selection to sit under; then the **cell selection**, which
//!    is one rectangle because a cell selection is always a grid
//!    rectangle.
//! 5. **`Layer::BelowText`.**
//! 6. **Per block: the quote bar, the list marker, the glyphs**, and
//!    over the glyphs the underline and strikethrough rules — but only
//!    for a shaper that does not draw its own
//!    ([`crate::extension::shaper::Shaper::draws_decorations`]); a text system that
//!    bakes them into the line it shaped has already drawn them by the
//!    time the glyphs are on the page. A block an application claimed
//!    gets none of the first two, and gets the third only if its
//!    renderer says so.
//! 7. **The inline atoms**, over the text they stand in: the selection
//!    quad is under the text and a chip goes over it, so a selected chip
//!    has to blend the selection in rather than hide it. Then **the
//!    inline nodes' drawing over the text** ([`Step::Inline`] with `over`,
//!    [`crate::extension::inline::InlineNodeView::paint_over`]), in a
//!    compositing layer of its own, outer nodes first: chrome in the
//!    tokens' rooms. An atom whose family has an inline node view is drawn
//!    there by its view instead.
//! 8. **`Layer::AboveText`**, above the text and the atoms and below
//!    the caret, which must never be hidden.
//! 9. **The composition underline**, then a column resize's preview
//!    hairline, then **the caret**, then **`Layer::AboveCaret`**.
//!
//! The four layer positions are [`Step::Layer`] in the list; [`run`]
//! paints each through [`Hooks::paint_layer`].
//!
//! **A line clamp** ([`crate::view::fit::LineClamp`], [`ClampCut`])
//! changes no order. What a block, a table, an atom or an inline node draws
//! in steps 1, 2, 6 and 7 is drawn in up to four [`Step::Clip`]s: above the last line
//! shown; that line up to its cut; past the cut, at the clamp's tail
//! opacity; below the line, at its after opacity (nothing at 0). The
//! ellipsis ([`Step::Ellipsis`]) follows the atoms, over the text. A
//! front end that cannot clip ([`Hooks::clip`]) draws each region whole.
//!
//! **Node views** ([`crate::extension::node`]) add two steps of their own,
//! [`Step::Node`]: each exposed node's [`NodeView::paint`] before step 1,
//! so a card's surface is under everything its blocks draw (their boxes,
//! the selection, every extension layer and the text), and its
//! [`NodeView::paint_over`] after step 7, over its blocks' text and atoms
//! and under the extensions' planes above the text and the caret. Each
//! group is a compositing layer of its own, outer nodes before the nodes
//! inside them. The built-in quotation's view paints nothing there: its
//! bar is its blocks' own, in step 6.
//!
//! [`NodeView::paint`]: crate::extension::node::NodeView::paint
//! [`NodeView::paint_over`]: crate::extension::node::NodeView::paint_over
//!
//! # What the adapter still decides
//!
//! - **Whether the caret is drawn at all** ([`Step::Caret`] rather than
//!   a plain quad): whether its window holds the platform's focus is the
//!   adapter's to say, and
//!   [`crate::adapter::front_end::FrontEnd::caret_visible`] is the rule.
//! - **How to draw a glyph run, a marker and a chip's label**, which is
//!   its text system's ([`Step::Text`], [`Step::Marker`],
//!   [`chip`] and [`chip_label_origin`] give the boxes and the sizes).
//! - **Blending a selected chip's background in a color space of its
//!   own**, if it has one ([`Chip::blend_with_selection`]): the default
//!   [`Hooks::chip`] blends in the editor's ([`over`]), and GPUI's
//!   overrides it to blend in its own.

pub use crate::view::paint::{
    Chip, ClampCut, Decorations, Ellipsis, ExposedBlock, Faded, Hooks, ImageRefusal,
    ImageTransform, PaintParts, Part, Quad, Step, Table, TextShadow, chip, chip_label_origin, over,
    parts, run, run_image, run_part, steps,
};
#[cfg(feature = "internals")]
pub use crate::view::paint::{atom_cell, marker_gap, quote_bar};
pub use crate::view::seam::{Scene, draw, draw_image, draw_part};
