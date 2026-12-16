//! How nodes look while a host's gesture runs: a node dimmed, a node
//! collapsed out of the flow, room opened between two blocks. View state
//! only, never the document's, as hidden text is: other replicas never
//! see it, the engine never reads it, and the undo history never holds it.
//!
//! A host sets one [`Presentation`] at a time
//! ([`crate::extension::layout::DocumentLayout::set_presentation`], or a front
//! end's `set_presentation`) and replaces it whenever it changes, frame by
//! frame if it likes. It names nodes as a move does
//! ([`crate::engine::NodeRef`], [`crate::engine::Command::MoveNode`]) and
//! places as a move does ([`crate::engine::Boundary`],
//! [`crate::extension::layout::DocumentLayout::boundary_at`]), read when it is
//! set and followed through edits until the next one.
//!
//! # What each part does
//!
//! - **Opacity** ([`NodeLook::opacity`]) is paint only: the node's blocks,
//!   its tables and its node view's drawing are painted faded
//!   ([`crate::adapter::front_end::paint::Step::Fade`]), and a hosted element reads it from
//!   [`crate::extension::node::NodeInfo::opacity`]. At 0 the node keeps its room
//!   and draws nothing. It changes no layout and starts no motion; a host
//!   that wants a dim to animate sets the opacity frame by frame.
//! - **Collapse** ([`NodeLook::collapsed`]) is placement only: the node's
//!   blocks, its insets and the gap after it take no room, and everything
//!   after it moves up by that much. Its layouts are kept, so painting it
//!   elsewhere ([`crate::extension::layout::DocumentLayout::node_image`]) and
//!   expanding it again lay nothing out. It is still in the document, still
//!   selected if it was, and nothing can be hit in it.
//! - **A gap** ([`Gap`]) opens room at a place between blocks: a height of
//!   the host's ([`GapHeight::Px`]), or the room a node would take moved
//!   there ([`GapHeight::Node`]), laid out at that place's width and indent
//!   with the spacing it would get there. The layout reports where each gap
//!   is ([`crate::extension::layout::DocumentLayout::gap_frames`]) for the host
//!   to draw an indicator in.
//!
//! # The landing is exact
//!
//! With a node collapsed where it stands and a node-sized gap open at a
//! place, the page as presented is, to the pixel, the page after
//! [`crate::engine::Command::MoveNode`] moves the node to that place, but
//! for the node itself, which the gap holds room for: its frame on that
//! page is the gap's frame. So a host that commits the move and clears the
//! presentation in the same update changes nothing visible, and an image of
//! the node painted on the gap's frame lands where the node is drawn next.
//! (Moved into a container of another width, the node is laid out there at
//! that width; an image painted at its old width is not rewrapped.)
//!
//! # Motion
//!
//! A change of what is collapsed or of the gaps is a **presentation
//! change**. With the motion of hiding and showing on (the `reflow`
//! feature, [`crate::view::reflow`]) the flow closes and opens through it:
//! a collapsed node fades out while what is below it slides up, an expanded
//! one fades in, a gap opens as the blocks after it slide down, and a new
//! change takes the motion running over. A presentation change in the same
//! frame as a document change snaps, so a move committed together with the
//! presentation cleared never animates. One switch turns on both kinds of
//! motion, hiding and presentation; tuning them apart is not offered.

use crate::engine::{Boundary, NodeRef};

/// How nodes look while a host's gesture runs ([module docs](self)): a
/// look per node and the gaps open. The default shows the document as it
/// is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presentation {
    /// How each node named looks. A node named twice takes the last look;
    /// a node inside another collapsed node is collapsed with it, and
    /// opacities of nested nodes multiply.
    pub nodes: Vec<(NodeRef, NodeLook)>,
    /// The gaps open, in the order given.
    pub gaps: Vec<Gap>,
}

impl Presentation {
    /// A presentation that changes nothing.
    pub fn new() -> Presentation {
        Presentation::default()
    }

    /// Whether it changes nothing: no node collapsed or dimmed and no gap.
    pub fn is_empty(&self) -> bool {
        self.gaps.is_empty() && self.nodes.iter().all(|(_, look)| look.is_plain())
    }

    /// This presentation with `node` looking like `look`.
    #[must_use]
    pub fn with_node(mut self, node: NodeRef, look: NodeLook) -> Presentation {
        self.nodes.push((node, look));
        self
    }

    /// This presentation with `gap` open.
    #[must_use]
    pub fn with_gap(mut self, gap: Gap) -> Presentation {
        self.gaps.push(gap);
        self
    }
}

/// How one node looks ([`Presentation::nodes`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeLook {
    /// How opaque the node is painted, 0..1: 1 is as it is, 0 keeps its
    /// room and paints nothing. Paint only.
    pub opacity: f32,
    /// The node takes no room in the flow. Placement only.
    pub collapsed: bool,
}

impl NodeLook {
    /// As it is: opaque, in the flow.
    pub const PLAIN: NodeLook = NodeLook {
        opacity: 1.0,
        collapsed: false,
    };

    /// In the flow at `opacity`.
    pub fn faded(opacity: f32) -> NodeLook {
        NodeLook {
            opacity,
            collapsed: false,
        }
    }

    /// Out of the flow.
    pub fn collapsed() -> NodeLook {
        NodeLook {
            opacity: 1.0,
            collapsed: true,
        }
    }

    /// The opacity as the view takes it: clamped to 0..1, a NaN 1.
    pub fn sanitized_opacity(&self) -> f32 {
        if self.opacity.is_nan() {
            1.0
        } else {
            self.opacity.clamp(0.0, 1.0)
        }
    }

    /// Whether it changes nothing.
    pub fn is_plain(&self) -> bool {
        !self.collapsed && self.sanitized_opacity() >= 1.0
    }
}

impl Default for NodeLook {
    fn default() -> NodeLook {
        NodeLook::PLAIN
    }
}

/// Room opened at a place between blocks ([module docs](self)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    /// Where: the place a node moved there would land
    /// ([`crate::engine::Command::MoveNode`]'s `to`). A place inside a
    /// table, or past the last boundary, opens nothing.
    pub at: Boundary,
    /// How tall.
    pub height: GapHeight,
}

impl Gap {
    /// A gap of `height` at `at`.
    pub fn new(at: Boundary, height: GapHeight) -> Gap {
        Gap { at, height }
    }
}

/// How tall a [`Gap`] is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GapHeight {
    /// This many pixels (a NaN or a negative one is none).
    Px(f32),
    /// The room `node` would take moved to the gap's place: its blocks laid
    /// out at that place's width and indent, its insets, and the gap it
    /// would leave after itself there. A node that cannot be found opens
    /// nothing.
    Node(NodeRef),
}
