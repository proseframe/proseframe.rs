//! How nodes look while a host's gesture runs: a node dimmed, a node
//! collapsed out of the flow, room opened between two blocks. View state
//! only, never the document's, as hidden text is: other replicas never
//! see it, the engine never reads it, and the undo history never holds it.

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
