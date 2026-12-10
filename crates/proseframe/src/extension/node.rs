//! Node views: a host's frame around a node, its drawing under and over
//! the node's text, and the live elements a front end hosts in it.
//!
//! A node is a **container** (the run of blocks whose parent chains name
//! it at one level, a quotation, a callout) or a single **block**. A
//! [`NodeView`] registered for the node's type name
//! ([`crate::extension::layout::DocumentLayout::set_node_view`], a front end's
//! `set_node_view`) gives it three things, in this order:
//!
//! 1. **Insets** ([`NodeView::insets`]): room inside the node's frame for
//!    its furniture, as CSS padding. The layout sets every block inside the
//!    node in from the left and the right (its box stands in the node's
//!    text frame, so its wrap width narrows) and leaves room above the
//!    node's first block and below its last. Nested nodes add up. Hit
//!    testing, rows, the caret, the gap cursor and the accessibility tree
//!    follow from the layout, as they do for any indent.
//! 2. **Painting** ([`NodeView::paint`] under the node's text and the
//!    selection, [`NodeView::paint_over`] above the text), once per node
//!    on screen, with the node's whole frame in document space.
//! 3. **Live elements**, per front end: a GPUI element
//!    (`proseframe::extension::GpuiNodeView`), an egui `Ui`
//!    (`proseframe::egui::EguiNodeView`). The front end lays each one out
//!    at its node's frame in the frame the text moved, and an element that
//!    takes the pointer hides the text under it from the pointer.
//!
//! This is the view half of what ProseMirror calls a node view, TipTap a
//! node view renderer and Lexical a decorator node. The editor draws its
//! own text, so it gives the frame its room and routes the pointer
//! itself, which a browser does for a DOM editor.
//!
//! # The built-in quote
//!
//! The built-in `blockquote` container is drawn by [`QuoteView`], which
//! the layout registers for it: its inset is
//! [`Typography::quote_inset`](crate::view::typography::Typography::quote_inset)
//! on the left. Its bar is the view's own per-block decoration, drawn
//! where it always was in the paint order (beside each block's rows,
//! above the selection: [`crate::adapter::front_end::paint`] step 6). A host that
//! registers its own view for `blockquote` replaces both the inset and
//! the bar; one that registers [`QuoteView`] for a container of its own
//! gets both.
//!
//! # Insets are padding
//!
//! Inside a node drawn by a view of a host's own, a block's **box** stands
//! in the node's text frame ([`NodeInfo::text_frame`]): what the box
//! holds, a code block's panel, a block atom, a
//! [`crate::extension::BlockRenderer`]'s box, does not span the
//! node's side insets, as a child of a padded CSS box does not. The list
//! indents and the insets of the nodes around it count toward the box too,
//! through the innermost such node; only what is inside that node indents
//! the text. The text itself is where it would be with the insets an
//! indent. A quotation inside the node draws its bar in the text frame,
//! beside its own blocks; a quotation outside it draws no bar beside the
//! node's blocks, which are the node's box.
//!
//! The built-in quotation's inset stays an indent, as it always was: its
//! blocks' boxes span it, so a code block's panel in a quotation stays under
//! its bar. A host that registers [`QuoteView`] for a container of its own
//! gets that too.
//!
//! # What a node's insets may depend on
//!
//! Insets are asked once per node and kept: they may depend on what the
//! node **is** (its type, its parent-chain entry, an instance's attributes,
//! its level, a block node's block and the typography), never on where it
//! is, what it holds or what is selected. The layout asks again when the
//! typography, the registered views or the shaper's generation change,
//! when a block node's block changes, when an instance's attributes change,
//! and for a container whose entry it has not met.
//! A frame's facts ([`NodeInfo::frame`], the rows, the selection) are
//! empty at that point.
//!
//! # Asking one node again
//!
//! Furniture whose size is the host's own business (a field in a footer
//! that wraps when its text grows, controls that arrive) changes the room
//! its node needs for a reason the layout cannot see. The host keeps the
//! measured size where its view reads it and asks for that one node again
//! ([`crate::extension::layout::DocumentLayout::invalidate_node_insets`], or
//! from anywhere, the editor borrowed or not, through an
//! [`InsetsInvalidator`]): its view is asked at the next layout, every
//! other node keeps what it answered, and only the node's own blocks are
//! shaped again, and only if its side insets moved. A new top or bottom
//! inset moves what follows the node without shaping anything.
//!
//! A front end takes a request made while it hosts the nodes' live
//! elements into the frame being drawn: the GPUI front end lays the frame
//! out again before it paints, and the egui front end asks egui for
//! another pass. So a host that measures its furniture as its element is
//! laid out, and asks again when the size changed, never draws a frame
//! with the old room. (GPUI's accessibility tree cannot be rolled back
//! within a frame: while assistive technology is connected, the GPUI front
//! end takes the request in the next frame instead.)

pub use crate::view::node::{
    ExposedNode, HostedFocus, Insets, InsetsInvalidator, NodeInfo, NodeRef, NodeView, QuoteView,
};
