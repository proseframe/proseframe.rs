//! The view of **inline nodes**: inline containers ([`crate::model::inline`]:
//! a footnote whose text is inline, a mention with an editable qualifier,
//! a group of references) and inline atoms ([`crate::model::atoms`]). One
//! trait, [`InlineNodeView`], registered per node type
//! ([`crate::extension::layout::DocumentLayout::set_inline_view`], or
//! [`crate::document::Feature::inline_view`] on any front end), says
//! how much room a node's boundary tokens take on the line, what it paints
//! under and over the text across the rows it wraps to, and what its
//! tokens read as to assistive technology.
//!
//! # Room for chrome
//!
//! Each token is one character of the text, as an atom's sentinel is, and
//! the view shapes it the way it shapes an atom: as a run of no-break
//! spaces of the run's own font, the *placeholder*. The room a token asks
//! for comes from its node's view ([`InlineNodeView::token_width`]):
//!
//! - **Rounded up.** A token's room is the smallest whole number of
//!   placeholders at least as wide as it asked, so the chrome drawn in it
//!   always fits. A token that asks nothing (and every token of a family
//!   with no view) gets no room at all. An atom keeps its nearest whole
//!   number, at least one, as before.
//! - **Slack.** The room is wider than asked by less than one placeholder.
//!   [`InlineNodeView::slack`] says where that rest goes; by default on
//!   the token's outer side, where a node's padding absorbs it.
//! - **Kept with its content.** An open token stays on the row of its
//!   content's first character and a close token on the row of its last,
//!   through [`crate::adapter::front_end::shaper::ShapeRequest::no_break`], so a bracket
//!   never ends or starts a row alone. [`InlineNodeView::wrap_inside`]
//!   keeps a whole node on one row; [`InlineNodeView::break_after`] lets a
//!   row end just after a room that ends in a space, such as a `; `.
//! - **Fixed by the node, never by state.** A token's width is asked once
//!   per layout of its block, from the node's type, attributes and
//!   neighbors ([`InlineNodeInfo`]). Nothing it is told depends on the
//!   caret, the selection or the pointer, so moving the caret never lays a
//!   line out again.
//! - **Broken tokens** ([`crate::model::inline`], "Broken tokens") get no
//!   room; nor does a hidden one.
//!
//! What a token was given is in the layout:
//! [`crate::extension::layout::BlockLayout::tokens`] per block, and
//! [`crate::extension::layout::DocumentLayout::token_room`] in document space.
//!
//! # Painting
//!
//! A node's view paints through the `Painter` vocabulary, so it draws on
//! every front end with nothing written for any of them. Each frame, every
//! node on screen whose type has a view is painted twice
//! ([`crate::adapter::front_end::paint`]):
//!
//! - [`InlineNodeView::paint_below`] under the text and under the
//!   selection, over the block's own box (a code panel, the quads behind
//!   inline code) and a table's washes, outer nodes first: a tinted fill
//!   behind a node's words;
//! - [`InlineNodeView::paint_over`] over the text and the inline atoms,
//!   under the extensions' planes above the text and the caret, outer
//!   nodes first: chrome such as a bracket or a separator in its token's
//!   room.
//!
//! Each call is handed the node ([`InlineNodeInfo`]), its state this frame
//! ([`InlineState`]) and where it is ([`InlineGeometry`]), all in document
//! space. State is **paint-only**: the caret, the selection and the
//! pointer change what a view draws, never a token's room.
//!
//! **Painting across rows.** [`InlineGeometry::rows`] is the node's tokens
//! and content on each row it wraps to, in order, each a line tall
//! ([`InlineRow::line`]) with the glyph box and the baseline; `opens` and
//! `closes` say which row holds which token, so a view rounds only the
//! outer corners of a fill that crosses rows (CSS's
//! `box-decoration-break: clone`). [`InlineGeometry::children`] is each
//! child's part on each row.
//!
//! **Chrome text.** `Painter::draw_label` centers one line in its
//! rectangle. A token's chrome rectangle is a row tall
//! ([`crate::extension::layout::TokenRoom::chrome`]), so a label drawn in it in
//! the text's family and size ([`InlineGeometry::font_size`]) is centered
//! on the row the way the row's own text is.
//!
//! # Atoms
//!
//! An atom is an inline node with no content and one token, its sentinel:
//! its "open" token. A view registered for an atom family measures the
//! atom with [`InlineNodeView::token_width`] for [`TokenRole::Open`](crate::model::TokenRole::Open)
//! (rounded to the nearest whole placeholder, at least one, as atoms
//! always were), and paints it through the same two calls, with the
//! atom's facts in [`InlineKind::Atom`] and a geometry whose one row, open
//! and close are the sentinel's cell.
//!
//! [`crate::extension::InlineRenderer`] is a compatibility shim over
//! this trait for one release: a renderer registered for a family
//! ([`crate::extension::layout::DocumentLayout::set_inline_renderer`]) is
//! measured and painted through an [`InlineNodeView`] that calls it, in the
//! atom's own paint step, exactly as before. A family with both keeps its
//! view.
//!
//! # State and the pointer
//!
//! - **The caret, the selection and focus** come from the engine's
//!   selection as the frame draws it ([`InlineState`]): a node holds the
//!   caret while the view places a collapsed caret inside it, and says
//!   which of its children the caret is in or beside.
//! - **Hover** comes from the last pointer move, resolved against the page
//!   as it was then, as every hit test is. The view tracks it whether or
//!   not an extension is installed, and only while some type has a view
//!   ([`crate::adapter::front_end::FrameState::inline_hover`]); a move that
//!   changes it redraws when a view on its path paints state
//!   ([`InlineNodeView::paints_state`]).
//! - **Pointer events** say what they are on
//!   ([`crate::extension::PointerEvent::inline`], an [`InlineHit`]),
//!   so an extension needs no geometry of its own to open a popover on a
//!   chip or to take a click on a bracket.
//! - **Clicks.** A press inside a token's room lands on the side
//!   [`InlineNodeView::boundary_hit`] says, by default the nearer edge, as
//!   a press on any character does. A press on the content of a node whose
//!   type is an [`atom`](crate::model::InlineSpec::atom) node-selects it,
//!   as one on an inline atom does.
//!
//! An extension reads all of it through its host:
//! [`crate::extension::Host::inline_geometry`] and
//! [`crate::extension::Host::inline_state`].
//!
//! # Anchoring a popover
//!
//! No front end has an inline-specific anchor; the existing range queries
//! are the recipe. Take the node's range from the document,
//! [`crate::model::InlineRef::range`] (`open..close + 1`) from
//! [`Contents::inline_at`](crate::model::Contents::inline_at) or `inline`, or one child's from
//! [`Contents::inline_children`](crate::model::Contents::inline_children) (an atom child is
//! `pos..pos + 1`), and:
//!
//! - **GPUI**: [`crate::gpui::EditorView::rects_for`] answers its rows'
//!   rectangles in window coordinates;
//! - **egui**: [`crate::egui::EditorWidget::rects_for`] answers them in
//!   screen coordinates;
//! - **any front end**: the geometry in document space plus the painter's
//!   `Painter::origin`.
//!
//! # Accessibility
//!
//! A node's content stays text in the accessibility runs
//! ([`crate::adapter::front_end::a11y`]). Each token reads as what
//! [`InlineNodeView::token_text`] answers (asked once per layout, as the
//! room is), as an atom reads its fallback text; a token with no text
//! reads as the object character, which assistive technology skips. No
//! role or action is added per node.
//!
//! # Invisible stops
//!
//! A token whose two sides are both caret stops costs one press to cross
//! ([`crate::engine::stops`]): its type's boundary there is
//! [`crate::model::TokenBoundary::Distinct`], and a caret may stand on
//! each side (with
//! [`caret_where_text_allowed`](crate::model::InlineSpec::caret_where_text_allowed),
//! where the content takes text). So the press must show: the token
//! needs room, or its view must draw a change while the caret is inside
//! the node ([`InlineNodeView::shows_caret_inside`]). A token that has
//! neither is an *invisible stop*, counted in
//! [`crate::extension::layout::DocumentLayout::invisible_stops`] and, in a
//! debug build, reported once per family and role on standard error. A
//! [`crate::model::TokenBoundary::Merge`] token never is one: its two
//! sides are one stop, and nothing is crossed.
//!
//! A view that says it shows the caret inside is held to it: once a frame
//! has painted the node with the caret outside and a later one with the
//! caret inside, at the same place, through the painting vocabulary, a
//! view that drew the same both times has shown nothing, and its
//! zero-room tokens are counted and reported the same way. A view that
//! reaches its backend (`Painter::backend`) is not checked.

pub use crate::view::inline::{
    ExposedAtom, ExposedInline, InlineGeometry, InlineHit, InlineHover, InlineKind, InlineNodeInfo,
    InlineNodeView, InlinePart, InlineRole, InlineRow, InlineState, Slack,
};
