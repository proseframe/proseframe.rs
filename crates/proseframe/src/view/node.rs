use std::any::Any;
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use crate::model::{AttrValue, Block};
use crate::view::extension::{MeasureText, Painter};
use crate::view::layout::{RangeRow, Rect};
use crate::view::typography::Typography;

pub(crate) const MAX_INSET: f32 = 100_000.0;

/// Room a node keeps inside its frame for its own furniture, in logical
/// pixels: the layout sets the node's blocks in by `left` and `right`,
/// and leaves `top` above its first block and `bottom` below its last.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    /// Room on the left of every block inside the node.
    pub left: f32,
    /// Room on the right of every block inside the node.
    pub right: f32,
    /// Room above the node's first block.
    pub top: f32,
    /// Room below the node's last block, before the gap to the next one.
    pub bottom: f32,
    /// How much further in than `left` every row after the first of each
    /// paragraph inside the node starts, as CSS's `text-indent: hanging`
    /// sets it: the first row keeps to `left` and stands out, and the rows
    /// under it, the rows after a line break among them, line up at the
    /// hang. A reference list's entries are set this way. A block with a
    /// hang takes no first-line indent
    /// ([`crate::view::typography::Typography::first_line_indent`]). The
    /// layout hangs the rows by at most half the text's width.
    pub hanging: f32,
}

impl Insets {
    /// No room on any side.
    pub const ZERO: Insets = Insets {
        left: 0.0,
        right: 0.0,
        top: 0.0,
        bottom: 0.0,
        hanging: 0.0,
    };

    /// Insets on four sides, with no hang.
    pub const fn new(left: f32, right: f32, top: f32, bottom: f32) -> Insets {
        Insets {
            left,
            right,
            top,
            bottom,
            hanging: 0.0,
        }
    }

    /// These insets with the rows after each paragraph's first hung in by
    /// `hanging` ([`Insets::hanging`]).
    #[must_use]
    pub const fn with_hanging(self, hanging: f32) -> Insets {
        Insets { hanging, ..self }
    }

    /// The same room on every side.
    pub const fn all(inset: f32) -> Insets {
        Insets::new(inset, inset, inset, inset)
    }

    /// These insets as the layout takes them: each side at least zero and
    /// at most `MAX_INSET`, and a NaN side zero.
    #[must_use]
    pub fn sanitized(self) -> Insets {
        let side = |v: f32| {
            if v.is_nan() {
                0.0
            } else {
                v.clamp(0.0, MAX_INSET)
            }
        };
        Insets::new(
            side(self.left),
            side(self.right),
            side(self.top),
            side(self.bottom),
        )
        .with_hanging(side(self.hanging))
    }

    /// Whether every side, and the hang, is zero.
    pub fn is_zero(&self) -> bool {
        *self == Insets::ZERO
    }
}

/// Which node: a container where it stands, or a block.
///
/// Positions are the document's. The nodes a frame reports
/// ([`ExposedNode::node`]) name a container by its first block's marker
/// and a block by its own marker; a query
/// ([`crate::extension::layout::DocumentLayout::node_frame`]) accepts any
/// position inside the node.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NodeRef {
    /// The container at parent-chain level `level` (0 outermost) around
    /// document position `pos`.
    Container {
        /// A position inside the container.
        pos: usize,
        /// The level of the parent chain it stands at.
        level: usize,
    },
    /// The block around document position `pos`.
    Block {
        /// A position inside the block (its marker, or one of its
        /// characters).
        pos: usize,
    },
}

impl NodeRef {
    /// The container at chain level `level` around position `pos`.
    pub fn container(pos: usize, level: usize) -> NodeRef {
        NodeRef::Container { pos, level }
    }

    /// The block around position `pos`.
    pub fn block(pos: usize) -> NodeRef {
        NodeRef::Block { pos }
    }
}

/// The node a [`NodeView`] is asked about: what it is, and on screen
/// where its frame is, whether it is selected and where its first and
/// last rows are.
///
/// Built by the view. At [`NodeView::insets`] time only what the node is
/// is filled in (see the [module documentation](crate::extension::node)); the frame is
/// empty, the node is not selected, its opacity is 1 and it has no rows.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct NodeInfo<'a> {
    /// The type name the view was registered under: the container's type
    /// or the block's.
    pub type_name: &'a str,
    /// Which node it is.
    pub node: NodeRef,
    /// A container's parent-chain entry, which names the instance once a
    /// container carries an id; `None` for a block node.
    pub entry: Option<&'a str>,
    /// An instanced container's attributes
    /// ([`Contents::container_attrs`](crate::model::Contents::container_attrs)); `None` for an
    /// anonymous container and a block node. Insets may depend on them:
    /// the view is asked again when they change.
    pub attrs: Option<&'a BTreeMap<String, AttrValue>>,
    /// The parent-chain level the node stands at: a container's own, and
    /// for a block node the number of containers it is inside.
    pub level: usize,
    /// For a block node, the block: its type, parent chain and
    /// attributes. `None` for a container.
    pub block: Option<&'a Block>,
    /// The blocks the node covers, by index.
    pub blocks: Range<usize>,
    /// Whether the node is selected as a node (a node selection of a
    /// block atom or a selectable container). Always false at `insets`
    /// time. See [`NodeView::draws_selection`] for a view that draws the
    /// selected look itself.
    pub selected: bool,
    /// How opaque the node is drawn, 0..1: its presentation's opacity
    /// ([`crate::view::presentation::NodeLook::opacity`], and that of the
    /// nodes around it), times the fade of a motion of hiding and showing
    /// (the `reflow` feature). What a view draws through the painter is
    /// faded for it; a hosted element or a drawing through the painter's
    /// backend multiplies its own ink by this.
    pub opacity: f32,
    /// The host has collapsed the node
    /// ([`crate::view::presentation::NodeLook::collapsed`]): it takes no
    /// room in the flow. A collapsed node is never exposed, so a view sees
    /// this only when the node is painted somewhere else
    /// ([`crate::extension::layout::DocumentLayout::node_image`]).
    pub collapsed: bool,
    /// The node's whole frame, insets included, in document space: from
    /// the edge of what contains it to the edge on the other side, and
    /// from the top of its top inset to the bottom of its bottom inset.
    pub frame: Rect,
    /// The frame less the node's insets: where its blocks' text column
    /// is, and its first block's top to its last block's bottom.
    pub text_frame: Rect,
    /// The insets the node's view answered.
    pub insets: Insets,
    /// The first row of the node's first block, when it is laid out: its
    /// line box, glyph box, baseline and font metrics, for furniture that
    /// aligns to a line. A descender is `baseline + descent`.
    pub first_row: Option<RangeRow>,
    /// The last row of the node's last block, when it is laid out.
    pub last_row: Option<RangeRow>,
    /// The typography in force.
    pub typography: &'a Typography,
}

impl<'a> NodeInfo<'a> {
    /// The instance's id, for a container its blocks' chains name with
    /// one (`<type>:<id>`, an instanced container); `None` for an
    /// anonymous container (a quotation) and for a block node. What a
    /// host keys its per-node state on, beside [`NodeInfo::node`].
    pub fn id(&self) -> Option<&'a str> {
        self.entry
            .and_then(|entry| entry.split_once(':'))
            .map(|(_, id)| id)
            .filter(|id| !id.is_empty())
    }

    /// A node of `type_name` with nothing else known: block node at
    /// position 0, level 0, no blocks, an empty frame. For a view's own
    /// tests; the view builds the real ones.
    pub fn new(type_name: &'a str, typography: &'a Typography) -> NodeInfo<'a> {
        NodeInfo {
            type_name,
            node: NodeRef::block(0),
            entry: None,
            attrs: None,
            level: 0,
            block: None,
            blocks: 0..0,
            selected: false,
            opacity: 1.0,
            collapsed: false,
            frame: Rect::default(),
            text_frame: Rect::default(),
            insets: Insets::ZERO,
            first_row: None,
            last_row: None,
            typography,
        }
    }
}

/// A host's view of one **type** of node, registered by the type's
/// *name* for containers and blocks alike
/// ([`crate::extension::layout::DocumentLayout::set_node_view`]).
///
/// Every method has a default that adds nothing, so a view implements
/// what it uses. The front ends add a method each for their live
/// elements (`GpuiNodeView::element`, `EguiNodeView::ui`).
pub trait NodeView: Any {
    /// The room the node keeps inside its frame. A pure function of what
    /// the node is and of what `text` measures (the text system that will
    /// draw); see the [module documentation](crate::extension::node) for when it is asked.
    /// The answer is [`Insets::sanitized`].
    fn insets(&self, node: &NodeInfo<'_>, text: &dyn MeasureText) -> Insets {
        let _ = (node, text);
        Insets::ZERO
    }

    /// Draw the node under its blocks: under their text, the selection,
    /// the code panels and every extension layer. `frame` is the node's
    /// whole frame in document space ([`NodeInfo::frame`]). Called once
    /// per node on screen per frame, outer nodes before the nodes inside
    /// them, inside the view's content mask.
    fn paint(&self, node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        let _ = (node, frame, painter);
    }

    /// Draw the node over its blocks' text and inline atoms, under the
    /// extensions' layers above the text and the caret.
    fn paint_over(&self, node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        let _ = (node, frame, painter);
    }

    /// Whether the view draws the node's selected look itself, when the
    /// node is selected **as a node** ([`NodeInfo::selected`]: a node
    /// selection of a selectable container or a block atom). Answering
    /// true takes the editor's own drawing of it away: no selection fill
    /// over the node's box. The view still hears `selected`, and draws
    /// its look from that (a ring, a raised surface) in
    /// [`NodeView::paint`], [`NodeView::paint_over`] or a front end's
    /// live element. A text selection inside the node's blocks, or one
    /// that runs through them, is drawn by the editor as always.
    ///
    /// Asked of the selected node each frame, with its frame filled in;
    /// it may depend on what the node is (an instance's attributes), so
    /// one type can draw some of its nodes' selection and leave the rest
    /// to the editor. Defaults to false: the editor fills the box.
    ///
    /// This is ProseMirror's `NodeView.selectNode()` /
    /// `deselectNode()`, which replace the editor's
    /// `ProseMirror-selectednode` class for a node view that styles its
    /// own selection.
    fn draws_selection(&self, node: &NodeInfo<'_>) -> bool {
        let _ = node;
        false
    }

    /// The fill the editor draws a selection in over the node's blocks,
    /// in place of the theme's ([`crate::view::theme::Theme::selection`]):
    /// a card in a color of its own whose selected text should read in
    /// that color. `None`, the default, leaves the theme's.
    ///
    /// It covers every selection fill the editor draws over the node's
    /// blocks: the rows of a text selection inside the node (a range
    /// running through it is drawn in this fill over the node's blocks
    /// and in the theme's elsewhere), a selected inline atom's cell, a
    /// covered block atom's box, and the box of a node selection of the
    /// node or of a node inside it (unless a view draws that itself,
    /// [`NodeView::draws_selection`]). Where nodes nest, the innermost
    /// node that answers a fill decides it. Three things keep their own
    /// colors: a cell selection
    /// ([`crate::view::theme::Theme::table_cell_selection`]), the chip of
    /// a selected inline atom, which blends with the theme's selection,
    /// and a nested editor in the node's element, which has its own theme.
    ///
    /// The fill is drawn under the text, as the theme's is, and never
    /// recolors the glyphs, so it should keep the node's text legible.
    /// Asked of each node on screen in every frame that draws a
    /// selection, with its frame filled in; it may depend on what the node
    /// is (its attributes).
    ///
    /// The DOM editors leave this to CSS: a node view's `::selection`
    /// rule colors what is selected inside it.
    fn selection_color(&self, node: &NodeInfo<'_>) -> Option<crate::view::theme::Color> {
        let _ = node;
        None
    }
}

impl std::fmt::Debug for dyn NodeView + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn NodeView").finish_non_exhaustive()
    }
}

/// The built-in quotation's view: the bar's room on the left,
/// [`Typography::quote_inset`] wide. The bar itself is the view's own
/// per-block decoration (see the [module documentation](crate::extension::node)), drawn
/// for every block inside a container this view is registered for.
#[derive(Clone, Copy, Debug, Default)]
pub struct QuoteView;

impl NodeView for QuoteView {
    fn insets(&self, node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets {
            left: node.typography.quote_inset,
            ..Insets::ZERO
        }
    }
}

pub(crate) fn is_quote(view: &dyn NodeView) -> bool {
    let any: &dyn Any = view;
    any.is::<QuoteView>()
}

/// One node with a view, on screen this frame: what a front end paints
/// through ([`crate::adapter::front_end::paint::Hooks::node`]) and hosts its live
/// element at, in document space.
///
/// The owned twin of [`NodeInfo`], which [`ExposedNode::info`] lends.
#[derive(Clone)]
#[non_exhaustive]
pub struct ExposedNode {
    /// The node's view.
    pub view: Rc<dyn NodeView>,
    /// The type name the view was registered under.
    pub type_name: String,
    /// Which node it is.
    pub node: NodeRef,
    /// A container's parent-chain entry; `None` for a block node.
    pub entry: Option<String>,
    /// An instanced container's attributes ([`NodeInfo::attrs`]).
    pub attrs: Option<Rc<BTreeMap<String, AttrValue>>>,
    /// The parent-chain level it stands at ([`NodeInfo::level`]).
    pub level: usize,
    /// For a block node, the block.
    pub block: Option<Block>,
    /// The blocks it covers, by index.
    pub blocks: Range<usize>,
    /// A number that stays with the node across frames and across edits
    /// around it, while its first block stays: what a front end keys the
    /// node's live element on.
    pub key: u64,
    /// Whether it is selected as a node.
    pub selected: bool,
    /// How opaque it is drawn ([`NodeInfo::opacity`]).
    pub opacity: f32,
    /// Whether the host collapsed it ([`NodeInfo::collapsed`]).
    pub collapsed: bool,
    /// Its whole frame, document space.
    pub frame: Rect,
    /// Its frame less its insets, document space.
    pub text_frame: Rect,
    /// Its insets.
    pub insets: Insets,
    /// Its first row, when laid out.
    pub first_row: Option<RangeRow>,
    /// Its last row, when laid out.
    pub last_row: Option<RangeRow>,
    #[cfg_attr(not(feature = "reflow"), allow(dead_code))]
    pub(crate) shown: (usize, usize),
}

impl ExposedNode {
    /// The node as its view is asked about it.
    pub fn info<'a>(&'a self, typography: &'a Typography) -> NodeInfo<'a> {
        NodeInfo {
            type_name: &self.type_name,
            node: self.node.clone(),
            entry: self.entry.as_deref(),
            attrs: self.attrs.as_deref(),
            level: self.level,
            block: self.block.as_ref(),
            blocks: self.blocks.clone(),
            selected: self.selected,
            opacity: self.opacity,
            collapsed: self.collapsed,
            frame: self.frame,
            text_frame: self.text_frame,
            insets: self.insets,
            first_row: self.first_row,
            last_row: self.last_row,
            typography,
        }
    }

    pub(crate) fn translate(&mut self, dx: f32, dy: f32) {
        self.frame = self.frame.translated(dx, dy);
        self.text_frame = self.text_frame.translated(dx, dy);
        for row in [&mut self.first_row, &mut self.last_row]
            .into_iter()
            .flatten()
        {
            row.line = row.line.translated(dx, dy);
            row.ink = row.ink.translated(dx, dy);
            row.baseline += dy;
        }
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn translate_y(&mut self, dy_top: f32, dy_bottom: f32) {
        let top = self.frame.y + dy_top;
        let bottom = self.frame.bottom() + dy_bottom;
        let inner_top = self.text_frame.y + dy_top;
        let inner_bottom = self.text_frame.bottom() + dy_bottom;
        self.frame.y = top;
        self.frame.height = (bottom - top).max(0.0);
        self.text_frame.y = inner_top;
        self.text_frame.height = (inner_bottom - inner_top).max(0.0);
        for row in [&mut self.first_row, &mut self.last_row]
            .into_iter()
            .flatten()
        {
            let dy = if row.row.block == self.shown.0 {
                dy_top
            } else {
                dy_bottom
            };
            row.line.y += dy;
            row.ink.y += dy;
            row.baseline += dy;
        }
    }
}

impl std::fmt::Debug for ExposedNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExposedNode")
            .field("type_name", &self.type_name)
            .field("node", &self.node)
            .field("entry", &self.entry)
            .field("level", &self.level)
            .field("blocks", &self.blocks)
            .field("key", &self.key)
            .field("selected", &self.selected)
            .field("opacity", &self.opacity)
            .field("collapsed", &self.collapsed)
            .field("frame", &self.frame)
            .field("text_frame", &self.text_frame)
            .field("insets", &self.insets)
            .finish_non_exhaustive()
    }
}

/// A handle that asks a layout for nodes' insets again
/// ([`crate::extension::layout::DocumentLayout::insets_invalidator`]): cheap to
/// clone and usable while the editor that owns the layout is borrowed,
/// which is where a host learns its furniture's size (laying out or
/// painting a node's live element, inside the editor's own frame).
///
/// A request waits for the layout's next layout pass, which asks each
/// node it names again (see the [module documentation](crate::extension::node), "Asking one
/// node again"); a front end that sees requests while it hosts the
/// nodes' elements takes them in the same frame.
#[derive(Clone, Default)]
pub struct InsetsInvalidator(Rc<std::cell::RefCell<Vec<NodeRef>>>);

impl InsetsInvalidator {
    /// Ask for the insets of `node` again: a node the last frame exposed
    /// ([`ExposedNode::node`], [`NodeInfo::node`]), or any position inside
    /// it, in the document as the layout's next pass finds it.
    pub fn invalidate(&self, node: NodeRef) {
        self.0.borrow_mut().push(node);
    }

    /// Whether a request is waiting for the next layout pass.
    pub fn is_pending(&self) -> bool {
        !self.0.borrow().is_empty()
    }

    pub(crate) fn take(&self) -> Vec<NodeRef> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

impl std::fmt::Debug for InsetsInvalidator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("InsetsInvalidator")
            .field(&self.0.borrow().len())
            .finish()
    }
}

/// The keyboard moved between a view and an element hosted in one of its
/// nodes (a field in a card's footer, a menu): what a front end
/// announces (GPUI's `EditorEvent::FocusLeft` / `FocusReturned`) so a
/// host knows the caret's view lost the keyboard to its own element, and
/// got it back. The view's selection is kept meanwhile, as a blur keeps
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostedFocus {
    /// The view had the keyboard, and an element hosted in one of its
    /// nodes took it.
    Left,
    /// An element hosted in one of its nodes had the keyboard, and the
    /// view took it back.
    Returned,
}
