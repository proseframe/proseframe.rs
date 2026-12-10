use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::engine::Selection;
use crate::model::inline::{InlineChild, InlineRef, TokenRole};
use crate::model::{AttrValue, Document, InstanceId, Payload, TokenSide};
use crate::view::extension::{AtomInfo, InlineRenderer, MeasureText, Painter};
use crate::view::layout::{BlockLayout, Rect, RowRef, TokenRoom};
use crate::view::theme::Color;
use crate::view::typography::{BlockStyle, Typography};

pub(crate) static NO_ATTRS: BTreeMap<String, AttrValue> = BTreeMap::new();

/// The inline node a [`InlineNodeView`] is asked about: what it is, its
/// attributes and its neighbors, as it stands when its block is laid out
/// (and again, freshly read, when it is painted).
///
/// Nothing in it is view state: there is no caret, selection or hover
/// here, because a token's width may not depend on them. Painting is
/// handed the state beside it ([`InlineState`]).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct InlineNodeInfo<'a> {
    /// What the node is: an inline container, with its tokens, or an
    /// inline atom, with its metadata.
    pub kind: InlineKind<'a>,
    /// The node's type: its instance's family.
    pub family: &'a str,
    /// The instance.
    pub id: &'a InstanceId,
    /// An inline container's attributes, as
    /// [`Contents::inline_attrs`](crate::model::Contents::inline_attrs) reads them; empty for an
    /// atom, whose metadata is [`AtomInfo::meta`].
    pub attrs: &'a BTreeMap<String, AttrValue>,
    /// An inline container's children, in order
    /// ([`Contents::inline_children`](crate::model::Contents::inline_children)); empty for an atom.
    pub children: &'a [InlineChild],
    /// The children of the node holding it, itself among them; empty for a
    /// node standing directly in its block.
    pub siblings: &'a [InlineChild],
    /// Its index in [`Self::siblings`], or `None` directly in its block.
    pub index_in_parent: Option<usize>,
    /// The style of its block.
    pub style: BlockStyle,
    /// The typography the layout sets text in.
    pub typography: &'a Typography,
}

impl<'a> InlineNodeInfo<'a> {
    /// The inline container this is, or `None` for an atom.
    pub fn container(&self) -> Option<&'a InlineRef> {
        match self.kind {
            InlineKind::Container(node) => Some(node),
            InlineKind::Atom(_) => None,
        }
    }

    /// The inline atom this is, or `None` for an inline container.
    pub fn atom(&self) -> Option<&AtomInfo<'a>> {
        match &self.kind {
            InlineKind::Atom(atom) => Some(atom),
            InlineKind::Container(_) => None,
        }
    }
}

/// What an inline node is ([`InlineNodeInfo::kind`]).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum InlineKind<'a> {
    /// An inline container: its instance, tokens, depth, parent and
    /// block.
    Container(&'a InlineRef),
    /// An inline atom: what an [`InlineRenderer`] is told about it. Its
    /// [`AtomInfo::selected`] is false when it is measured, and at paint
    /// time whether the selection covers it.
    Atom(AtomInfo<'a>),
}

/// Where the rest of a token's room goes: the part of the room, under one
/// placeholder wide, beyond the width the token asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Slack {
    /// On the token's outer side: before an open token's chrome, after a
    /// close token's. The chrome then touches the node's content.
    #[default]
    Outer,
    /// On the token's inner side, between the chrome and the content.
    Inner,
    /// Half on each side.
    Split,
}

/// What a named inline node is to assistive technology
/// ([`InlineNodeView::accessible_role`]): the role of the element a front
/// end exposes around the node's characters, which a screen reader says
/// with its name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InlineRole {
    /// A named stretch of text (a mention, a tag): AccessKit's `Group`,
    /// a group to VoiceOver. The default.
    #[default]
    Group,
    /// A reference to an entry in a bibliography: AccessKit's
    /// `DocBiblioRef` (ARIA's `doc-biblioref`). VoiceOver calls it a
    /// group, Windows a hyperlink, which promises a press; a citation that
    /// does nothing when pressed reads better as a [`Self::Group`].
    BibliographyReference,
    /// A reference to a note, a footnote marker: AccessKit's `DocNoteRef`
    /// (ARIA's `doc-noteref`), which VoiceOver and Windows call a link.
    NoteReference,
}

/// A part of an inline node: one of its tokens, or one of its children by
/// index in [`InlineNodeInfo::children`]. An atom has one part, its open
/// token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InlinePart {
    /// The open token (an atom's sentinel).
    Open,
    /// The close token.
    Close,
    /// The child at this index.
    Child(usize),
}

impl InlinePart {
    /// The part a token is.
    pub fn token(role: TokenRole) -> InlinePart {
        match role {
            TokenRole::Open => InlinePart::Open,
            TokenRole::Close => InlinePart::Close,
        }
    }
}

/// An inline node's state this frame, handed to its view's paint
/// ([`InlineNodeView::paint_below`], [`InlineNodeView::paint_over`]) and
/// read by an extension through
/// [`crate::extension::Host::inline_state`].
///
/// Paint-only: none of it may change a token's room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct InlineState {
    /// A collapsed caret stands inside the node: after its open token, up
    /// to its close token. The caret the view places, in a view that
    /// takes edits and owns input; an unfocused view places it without
    /// drawing it, which [`Self::focused`] tells apart. Never for an atom.
    pub caret_inside: bool,
    /// The child the caret is in or beside, by index: the first child, in
    /// order, whose positions or edges hold the caret (an atom child's
    /// edges are its sentinel's two sides, a nested node's its tokens'
    /// outer sides). `None` while the caret is not inside, and in an empty
    /// node.
    pub caret_child: Option<usize>,
    /// The node is node-selected ([`crate::engine::Selection::Node`] on
    /// its open token, or on an atom's sentinel).
    pub selected: bool,
    /// A selection covers some of the node: a text range over part or all
    /// of it, a selection of everything, or a node selection of it or of
    /// a node around it.
    pub in_selection: bool,
    /// The part of the node the pointer was on at its last move: the
    /// token or the child of this node on the way to the innermost node
    /// under it. `None` when the pointer is not on the node.
    pub hovered: Option<InlinePart>,
    /// The view holds keyboard focus.
    pub focused: bool,
}

/// An inline node on one row it wraps to, in document space
/// ([`InlineGeometry::rows`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct InlineRow {
    /// Which row of which block.
    pub row: RowRef,
    /// The node's extent on the row (its tokens' rooms and its content
    /// there), the row's line height tall.
    pub line: Rect,
    /// The same extent, `ascent + descent` tall and centered in the line
    /// height: the glyph box.
    pub ink: Rect,
    /// Document-space y of the row's baseline.
    pub baseline: f32,
    /// The row holds the node's open token.
    pub opens: bool,
    /// The row holds the node's close token.
    pub closes: bool,
}

/// Where an inline node is this frame, in document space: what its view
/// paints against ([`InlineNodeView::paint_below`]) and what an extension
/// anchors to ([`crate::extension::Host::inline_geometry`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct InlineGeometry {
    /// One per row the node is on, in order. A row on which nothing of the
    /// node shows (hidden text with nothing in its place) is not among
    /// them. An empty node with tokens of no room is one row, zero wide.
    pub rows: Vec<InlineRow>,
    /// The open token's room and the part its chrome takes (an atom's
    /// sentinel's cell). An atom painted in the atoms' own step (through a
    /// renderer, in a node's image, while text moves) has its sentinel's
    /// offset in its block as [`TokenRoom::pos`]: that step has no
    /// document to read the position from.
    pub open: TokenRoom,
    /// The close token's (an atom's sentinel's cell again).
    pub close: TokenRoom,
    /// Each child's part on each row, in the order of
    /// [`InlineNodeInfo::children`], each rectangle a line tall: a stretch
    /// of text's characters, an atom child's cell, a nested node's tokens
    /// and content. Empty for an atom.
    pub children: Vec<Vec<Rect>>,
    /// The block's font size: the size chrome drawn as the text's is
    /// set at.
    pub font_size: f32,
    /// The block font's ascent at that size.
    pub ascent: f32,
    /// The block font's descent at that size.
    pub descent: f32,
}

impl InlineGeometry {
    #[cfg(feature = "reflow")]
    pub(crate) fn translated(&self, dx: f32, dy: f32) -> InlineGeometry {
        let mut moved = self.clone();
        for row in &mut moved.rows {
            row.line = row.line.translated(dx, dy);
            row.ink = row.ink.translated(dx, dy);
            row.baseline += dy;
        }
        for token in [&mut moved.open, &mut moved.close] {
            token.room = token.room.translated(dx, dy);
            token.chrome = token.chrome.translated(dx, dy);
        }
        for child in &mut moved.children {
            for rect in child {
                *rect = rect.translated(dx, dy);
            }
        }
        moved
    }

    /// The rectangle around every row, `None` for a node with none.
    pub fn bounds(&self) -> Option<Rect> {
        let mut rows = self.rows.iter().map(|row| row.line);
        let first = rows.next()?;
        Some(rows.fold(first, |a, b| {
            let left = a.x.min(b.x);
            let top = a.y.min(b.y);
            let right = a.right().max(b.right());
            let bottom = a.bottom().max(b.bottom());
            Rect::new(left, top, right - left, bottom - top)
        }))
    }
}

/// What a pointer event is on ([`crate::extension::PointerEvent::inline`]),
/// as positions in the document at the event: the innermost inline
/// container under the pointer and the part of it, and the inline atom
/// under it, if any. An atom standing in no container is a node of its
/// own: its sentinel, with [`InlinePart::Open`].
///
/// A point is on a node when it is over a character cell of its tokens or
/// content on a row: a token's room, a character, an atom's chip. A token
/// with no room is never under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InlineHit {
    /// The node's open token's position (an atom's sentinel's).
    pub pos: usize,
    /// The part of it under the pointer.
    pub part: InlinePart,
    /// The position of the inline atom under the pointer, if it is on one.
    pub atom: Option<usize>,
}

impl InlineHit {
    /// The inline container the event is on, read from `doc`; `None` for
    /// an atom standing in no container, or when the document has changed
    /// since the event.
    pub fn node(&self, doc: &Document) -> Option<InlineRef> {
        let token = doc.inline_token_at(self.pos)?;
        if token.role != TokenRole::Open || !token.paired {
            return None;
        }
        doc.inline(&token.id)
    }

    /// The atom the event is on, read from `doc`.
    pub fn atom_id(&self, doc: &Document) -> Option<InstanceId> {
        let pos = self.atom?;
        doc.atoms_at(pos).into_iter().next()
    }
}

/// What the pointer was on at its last move, by identity
/// ([`crate::adapter::front_end::FrameState::inline_hover`]): what each node's
/// [`InlineState::hovered`] is read from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct InlineHover {
    /// The inline nodes under the pointer, innermost first, each with the
    /// part of it the pointer is on: the innermost container's own part,
    /// then for each node around it the child it is in. An atom standing
    /// in no container is the only one, with [`InlinePart::Open`].
    pub nodes: Vec<(InstanceId, InlinePart)>,
    /// The inline atom under the pointer, if it is on one.
    pub atom: Option<InstanceId>,
}

impl InlineHover {
    /// The part of node `id` under the pointer, if it is on that node; for
    /// an atom, its open token.
    pub fn part_of(&self, id: &InstanceId) -> Option<InlinePart> {
        if self.atom.as_ref() == Some(id) {
            return Some(InlinePart::Open);
        }
        self.nodes
            .iter()
            .find(|(node, _)| node == id)
            .map(|(_, part)| *part)
    }
}

/// An application's view of one **type** of inline node, registered by
/// the type's name
/// ([`crate::extension::layout::DocumentLayout::set_inline_view`],
/// [`crate::document::Feature::inline_view`]): an inline container
/// type, or an inline atom family ([module docs](crate::extension::inline), "Atoms").
///
/// Every method has a default, so a view says only what it needs. A
/// container type with no view gets no room for its tokens and paints
/// nothing; an atom family with none is drawn as the view's default chip.
pub trait InlineNodeView {
    /// The room a token asks for, in logical pixels: what its chrome
    /// needs. Asked once per layout of its block, from the node and its
    /// neighbors, never from view state. Rounded **up** to whole
    /// placeholders of the token's run font (an atom's, to the nearest,
    /// at least one); never wider than a row. A negative or NaN answer
    /// asks nothing.
    ///
    /// An atom is asked for [`TokenRole::Open`] only, and asks its
    /// [`AtomInfo::default_width`] by default; a container token asks
    /// nothing by default.
    fn token_width(
        &self,
        node: &InlineNodeInfo<'_>,
        token: TokenRole,
        text: &dyn MeasureText,
    ) -> f32 {
        let _ = (token, text);
        node.atom().map_or(0.0, |atom| atom.default_width)
    }

    /// Where a token's slack goes ([`Slack`]). On the outer side by
    /// default.
    fn slack(&self, _node: &InlineNodeInfo<'_>, _token: TokenRole) -> Slack {
        Slack::Outer
    }

    /// Whether the node's rows may break inside it. When false, the whole
    /// node, tokens and content, is kept on one row (a hard break inside
    /// still breaks it), and a node wider than the column runs over it.
    /// True by default.
    fn wrap_inside(&self, _node: &InlineNodeInfo<'_>) -> bool {
        true
    }

    /// Whether a row may break just after a token's room, as it may
    /// after a space: for chrome that ends in one, such as a `; ` between
    /// two references, so the text after it can start the next row as a
    /// word after `; ` would. False by default: a room is glue on both
    /// sides, and the row breaks before the node or not at all.
    ///
    /// The room's last placeholder is then shaped as a space, which every
    /// line breaker breaks after; the room's width and its place stay as
    /// they were. A close token stays kept with its content's last
    /// character (it never starts a row); an open token that breaks
    /// after is no longer kept with its content's first. Asked once per
    /// layout, as the room is; a token with no room never breaks.
    fn break_after(&self, _node: &InlineNodeInfo<'_>, _token: TokenRole) -> bool {
        false
    }

    /// Whether the view draws a visible change while a collapsed caret is
    /// inside the node ([`InlineState::caret_inside`]), which makes a
    /// token with no room a press the reader can still see ([module
    /// docs](crate::extension::inline), "Invisible stops"). False by default. A view that
    /// answers true is held to it.
    fn shows_caret_inside(&self, _node: &InlineNodeInfo<'_>) -> bool {
        false
    }

    /// What assistive technology should call the node, for a node that
    /// reads as one thing rather than as its characters (a citation, a
    /// mention): `Citation: Desmond 2016:45`. `None`, the default, for a
    /// node that is just its text. Asked of `doc` as it stands (the name
    /// may read the node's text), never of view state:
    /// [`crate::extension::layout::DocumentLayout::inline_accessible_name`] asks
    /// it for one node, `crate::adapter::front_end::a11y::named_inlines` for every
    /// container a frame exposes, with where it is drawn.
    fn accessible_name(&self, _node: &InlineNodeInfo<'_>, _doc: &Document) -> Option<String> {
        None
    }

    /// What the node is to assistive technology, for a node its view
    /// names ([`Self::accessible_name`]); asked only of those.
    /// [`InlineRole::Group`] by default. A front end exposes the node as
    /// an element of this role and that name around the node's characters
    /// ([`crate::extension::a11y::InlineA11yNode`]).
    fn accessible_role(&self, _node: &InlineNodeInfo<'_>, _doc: &Document) -> InlineRole {
        InlineRole::Group
    }

    /// Paint under the node's text: under the selection and the text, over
    /// the block's own box. `geometry` is in document space; draw through
    /// `painter` only. Outer nodes are painted before the nodes inside
    /// them. Nothing by default.
    fn paint_below(
        &self,
        _node: &InlineNodeInfo<'_>,
        _state: &InlineState,
        _geometry: &InlineGeometry,
        _painter: &mut dyn Painter,
    ) {
    }

    /// Paint over the node's text and atoms, under the extensions' planes
    /// above the text and the caret: chrome in the tokens' rooms
    /// ([`TokenRoom::chrome`]). For an atom, the atom itself, into its
    /// cell ([`InlineGeometry::open`]). Nothing by default.
    fn paint_over(
        &self,
        _node: &InlineNodeInfo<'_>,
        _state: &InlineState,
        _geometry: &InlineGeometry,
        _painter: &mut dyn Painter,
    ) {
    }

    /// Which side of a token a press inside its room lands on, `x` in
    /// document space and `room` the token's room
    /// ([`crate::extension::layout::TokenRoom::room`]): inside the node or
    /// outside it. By default the nearer edge, as a press on any
    /// character: the left half of an open token's room is outside, the
    /// right half inside, and the reverse for a close token. Asked of
    /// container tokens with room only.
    fn boundary_hit(
        &self,
        _node: &InlineNodeInfo<'_>,
        token: TokenRole,
        x: f32,
        room: Rect,
    ) -> TokenSide {
        let left = x < room.x + room.width / 2.0;
        match (token, left) {
            (TokenRole::Open, true) | (TokenRole::Close, false) => TokenSide::Outside,
            (TokenRole::Open, false) | (TokenRole::Close, true) => TokenSide::Inside,
        }
    }

    /// What a container token reads as in the accessibility runs: `(`, a
    /// speaker's `Name:`. Asked once per layout, as its room is. `None`
    /// (the default) reads as nothing. An atom reads as its fallback text
    /// and is not asked.
    fn token_text(&self, _node: &InlineNodeInfo<'_>, _token: TokenRole) -> Option<String> {
        None
    }

    /// Whether what the view paints depends on [`InlineState`]. A view that
    /// answers false is not redrawn when only the pointer moves over its
    /// nodes. True by default.
    fn paints_state(&self) -> bool {
        true
    }
}

impl std::fmt::Debug for dyn InlineNodeView + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn InlineNodeView").finish_non_exhaustive()
    }
}

pub(crate) struct RendererView(pub(crate) Rc<dyn InlineRenderer>);

impl InlineNodeView for RendererView {
    fn token_width(
        &self,
        node: &InlineNodeInfo<'_>,
        _token: TokenRole,
        text: &dyn MeasureText,
    ) -> f32 {
        match node.atom() {
            Some(atom) => self.0.measure(atom, text),
            None => 0.0,
        }
    }

    fn paint_over(
        &self,
        node: &InlineNodeInfo<'_>,
        _state: &InlineState,
        geometry: &InlineGeometry,
        painter: &mut dyn Painter,
    ) {
        if let Some(atom) = node.atom() {
            self.0.paint(atom, geometry.open.room, painter);
        }
    }

    fn paints_state(&self) -> bool {
        false
    }
}

/// An inline node on screen this frame whose type has a view
/// ([`crate::extension::frame::Prepared::inline`]): the node read freshly from
/// the document, its state, its geometry and its view. What
/// [`crate::adapter::front_end::paint::Step::Inline`] paints.
#[derive(Clone)]
#[non_exhaustive]
pub struct ExposedInline {
    /// The instance.
    pub id: InstanceId,
    /// The block it stands in.
    pub block: usize,
    /// The inline container, or `None` for an atom.
    pub node: Option<InlineRef>,
    /// The atom's facts, or `None` for an inline container.
    pub atom: Option<ExposedAtom>,
    /// The container's attributes; empty for an atom.
    pub attrs: BTreeMap<String, AttrValue>,
    /// The container's children; empty for an atom.
    pub children: Vec<InlineChild>,
    /// The children of the node holding it.
    pub siblings: Vec<InlineChild>,
    /// Its index among them.
    pub index_in_parent: Option<usize>,
    /// The style of its block.
    pub style: BlockStyle,
    /// Its state this frame.
    pub state: InlineState,
    /// Where it is this frame.
    pub geometry: InlineGeometry,
    /// Its type's view.
    pub view: Rc<dyn InlineNodeView>,
    pub(crate) watched: bool,
    pub(crate) digest: Cell<Option<u64>>,
    pub(crate) reached: Cell<bool>,
}

/// An atom's facts in an [`ExposedInline`]: what its [`AtomInfo`] is
/// made of.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ExposedAtom {
    /// The sentinel's character offset in its block.
    pub offset: usize,
    /// Its metadata.
    pub meta: Payload,
    /// Its fallback text.
    pub text: String,
    /// The default chip's width.
    pub default_width: f32,
    /// The width its view asked for.
    pub requested_width: f32,
}

impl ExposedInline {
    /// The node as its view is told it, with `typography` (the one fact
    /// the frame has and the node does not).
    pub fn info<'a>(&'a self, typography: &'a Typography) -> InlineNodeInfo<'a> {
        let kind = match (&self.node, &self.atom) {
            (Some(node), _) => InlineKind::Container(node),
            (None, Some(atom)) => InlineKind::Atom(AtomInfo {
                block: self.block,
                offset: atom.offset,
                family: self.id.family(),
                id: &self.id,
                meta: &atom.meta,
                text: &atom.text,
                style: self.style,
                default_width: atom.default_width,
                requested_width: atom.requested_width,
                selected: self.state.selected || self.state.in_selection,
                typography,
            }),
            (None, None) => unreachable!("an exposed inline node is a container or an atom"),
        };
        InlineNodeInfo {
            kind,
            family: self.id.family(),
            id: &self.id,
            attrs: &self.attrs,
            children: &self.children,
            siblings: &self.siblings,
            index_in_parent: self.index_in_parent,
            style: self.style,
            typography,
        }
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn translated(&self, dx: f32, dy: f32) -> ExposedInline {
        ExposedInline {
            geometry: self.geometry.translated(dx, dy),
            watched: false,
            digest: Cell::new(None),
            reached: Cell::new(false),
            ..self.clone()
        }
    }

    pub(crate) fn paint(&self, typography: &Typography, over: bool, painter: &mut dyn Painter) {
        let info = self.info(typography);
        if !self.watched {
            self.paint_into(&info, over, painter);
            return;
        }
        let mut digest = Digest::new(painter);
        self.paint_into(&info, over, &mut digest);
        let (hash, reached) = digest.finish();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.digest.get(), over, hash).hash(&mut h);
        self.digest.set(Some(h.finish()));
        self.reached.set(self.reached.get() || reached);
    }

    fn paint_into(&self, info: &InlineNodeInfo<'_>, over: bool, painter: &mut dyn Painter) {
        if over {
            self.view
                .paint_over(info, &self.state, &self.geometry, painter);
        } else {
            self.view
                .paint_below(info, &self.state, &self.geometry, painter);
        }
    }
}

impl std::fmt::Debug for ExposedInline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExposedInline")
            .field("id", &self.id)
            .field("block", &self.block)
            .field("node", &self.node)
            .field("atom", &self.atom)
            .field("state", &self.state)
            .field("geometry", &self.geometry)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ExposedInline {
    fn eq(&self, other: &ExposedInline) -> bool {
        self.id == other.id
            && self.block == other.block
            && self.node == other.node
            && self.atom == other.atom
            && self.attrs == other.attrs
            && self.children == other.children
            && self.siblings == other.siblings
            && self.index_in_parent == other.index_in_parent
            && self.style == other.style
            && self.state == other.state
            && self.geometry == other.geometry
            && std::ptr::addr_eq(Rc::as_ptr(&self.view), Rc::as_ptr(&other.view))
    }
}

struct Digest<'p> {
    inner: &'p mut dyn Painter,
    hasher: std::collections::hash_map::DefaultHasher,
    reached: bool,
}

impl<'p> Digest<'p> {
    fn new(inner: &'p mut dyn Painter) -> Digest<'p> {
        Digest {
            inner,
            hasher: std::collections::hash_map::DefaultHasher::new(),
            reached: false,
        }
    }

    fn finish(self) -> (u64, bool) {
        (self.hasher.finish(), self.reached)
    }

    fn floats(&mut self, values: &[f32]) {
        for value in values {
            value.to_bits().hash(&mut self.hasher);
        }
    }

    fn color(&mut self, color: Color) {
        self.floats(&[color.r, color.g, color.b, color.a]);
    }

    fn rect(&mut self, rect: Rect) {
        self.floats(&[rect.x, rect.y, rect.width, rect.height]);
    }
}

impl Painter for Digest<'_> {
    fn frame(&self) -> &crate::view::extension::Frame {
        self.inner.frame()
    }

    fn origin(&self) -> (f32, f32) {
        self.inner.origin()
    }

    fn exposed_blocks(&self) -> &[(usize, (f32, f32), Rc<crate::view::layout::BlockLayout>)] {
        self.inner.exposed_blocks()
    }

    fn request_animation_frame(&mut self) {
        self.inner.request_animation_frame();
    }

    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        1u8.hash(&mut self.hasher);
        self.rect(rect);
        self.floats(&[radius]);
        self.color(color);
        self.inner.fill_rect(rect, radius, color);
    }

    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    ) {
        2u8.hash(&mut self.hasher);
        self.rect(rect);
        self.floats(&[radius, border_width]);
        self.color(fill);
        self.color(border);
        self.inner
            .fill_bordered_rect(rect, radius, fill, border_width, border);
    }

    fn draw_label(&mut self, rect: Rect, text: &str, family: &str, size: f32, color: Color) {
        3u8.hash(&mut self.hasher);
        self.rect(rect);
        (text, family).hash(&mut self.hasher);
        self.floats(&[size]);
        self.color(color);
        self.inner.draw_label(rect, text, family, size, color);
    }

    fn measure_label(&self, text: &str, family: &str, size: f32) -> f32 {
        self.inner.measure_label(text, family, size)
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        4u8.hash(&mut self.hasher);
        for (x, y) in points {
            self.floats(&[*x, *y]);
        }
        self.floats(&[width]);
        self.color(color);
        self.inner.stroke_polyline(points, width, color);
    }

    fn backend(&mut self) -> &mut dyn std::any::Any {
        self.reached = true;
        self.inner.backend()
    }

    fn opacity(&self) -> f32 {
        self.inner.opacity()
    }

    #[cfg(feature = "reflow")]
    fn reflow(&self) -> Option<&crate::view::reflow::Moment> {
        self.inner.reflow()
    }
}

fn pieces(layout: &BlockLayout, origin: (f32, f32), a: usize, b: usize) -> Vec<(usize, Rect)> {
    let mut out = Vec::new();
    for (i, frag) in layout.fragments.iter().enumerate() {
        let fa = a.max(frag.char_range.start);
        let fb = b.min(frag.char_range.end);
        if fa >= fb || !layout.shows_any(fa, fb) {
            continue;
        }
        let top = origin.1 + layout.text_y + layout.row_top(frag.row);
        for (x0, x1) in crate::view::layout::bidi::spans(frag, layout.visual.row(i), fa..fb) {
            out.push((
                i,
                Rect::new(
                    origin.0 + layout.text_x + x0,
                    top,
                    (x1 - x0).max(0.0),
                    layout.style.line_height,
                ),
            ));
        }
    }
    out
}

fn token_room(
    layout: &BlockLayout,
    block: usize,
    origin: (f32, f32),
    text_start: usize,
    id: &InstanceId,
    role: TokenRole,
    pos: usize,
) -> TokenRoom {
    let offset = layout.laid_char(pos - text_start);
    let line = layout.style.line_height;
    let left = origin.0 + layout.text_x;
    let (row, x0, x1, chrome, asked) = match (layout.token(offset), layout.atom_box(offset)) {
        (Some(token), Some((row, x0, x1))) => {
            let (c0, c1) = token.chrome_in(x0, x1);
            (row, x0, x1, (c0, c1), token.asked)
        }
        _ => {
            let (row, x) = layout.caret(offset);
            (row, x, x, (x, x), 0.0)
        }
    };
    let top = origin.1 + layout.text_y + layout.row_top(row);
    TokenRoom {
        pos,
        id: id.clone(),
        role,
        block,
        room: Rect::new(left + x0, top, x1 - x0, line),
        chrome: Rect::new(left + chrome.0, top, chrome.1 - chrome.0, line),
        asked,
    }
}

pub(crate) fn container_geometry(
    layout: &BlockLayout,
    block: usize,
    origin: (f32, f32),
    text_start: usize,
    node: &InlineRef,
    children: &[InlineChild],
) -> InlineGeometry {
    let open = layout.laid_char(node.open - text_start);
    let close = layout.laid_char(node.close - text_start);
    let rows = pieces(layout, origin, open, close + 1)
        .into_iter()
        .map(|(i, line)| {
            let frag = &layout.fragments[i];
            let held = |offset: usize| frag.char_range.contains(&offset);
            InlineRow {
                row: RowRef {
                    block,
                    row: frag.row,
                },
                line,
                ink: Rect::new(
                    line.x,
                    line.y + layout.glyph_box_top(),
                    line.width,
                    layout.glyph_box_height(),
                ),
                baseline: layout.baseline_from_text_top(origin.1 + layout.text_y, frag.row),
                opens: held(open),
                closes: held(close),
            }
        })
        .collect();
    let child_pieces = children
        .iter()
        .map(|child| {
            let (a, b) = match child {
                InlineChild::Text(range) => (range.start, range.end),
                InlineChild::Atom { pos, .. } => (*pos, *pos + 1),
                InlineChild::Inline(inner) => (inner.open, inner.close + 1),
            };
            let a = layout.laid_char(a - text_start);
            let b = layout.layout_offset(b - text_start, 0);
            pieces(layout, origin, a, b)
                .into_iter()
                .map(|(_, rect)| rect)
                .collect()
        })
        .collect();
    InlineGeometry {
        rows,
        open: token_room(
            layout,
            block,
            origin,
            text_start,
            &node.id,
            TokenRole::Open,
            node.open,
        ),
        close: token_room(
            layout,
            block,
            origin,
            text_start,
            &node.id,
            TokenRole::Close,
            node.close,
        ),
        children: child_pieces,
        font_size: layout.style.font_size,
        ascent: layout.ascent,
        descent: layout.descent,
    }
}

pub(crate) fn atom_geometry(
    layout: &BlockLayout,
    block: usize,
    (cell, row): (Rect, usize),
    (id, pos): (&InstanceId, usize),
    asked: f32,
) -> InlineGeometry {
    let room = TokenRoom {
        pos,
        id: id.clone(),
        role: TokenRole::Open,
        block,
        room: cell,
        chrome: cell,
        asked,
    };
    let baseline = cell.y + layout.baseline_from_text_top(0.0, 0);
    InlineGeometry {
        rows: vec![InlineRow {
            row: RowRef { block, row },
            line: cell,
            ink: Rect::new(
                cell.x,
                cell.y + layout.glyph_box_top(),
                cell.width,
                layout.glyph_box_height(),
            ),
            baseline,
            opens: true,
            closes: true,
        }],
        open: room.clone(),
        close: room,
        children: Vec::new(),
        font_size: layout.style.font_size,
        ascent: layout.ascent,
        descent: layout.descent,
    }
}

pub(crate) struct StateInputs<'a> {
    pub(crate) selection: &'a Selection,
    pub(crate) selection_drawn: bool,
    pub(crate) caret_drawn: bool,
    pub(crate) focused: bool,
    pub(crate) hover: Option<&'a InlineHover>,
}

impl StateInputs<'_> {
    pub(crate) fn state_of(
        &self,
        id: &InstanceId,
        (open, close): (usize, usize),
        children: &[InlineChild],
        atom: bool,
    ) -> InlineState {
        let selection = self.selection;
        let end = close + 1;
        let head = selection.head();
        let caret_inside = !atom
            && self.caret_drawn
            && matches!(selection, Selection::Text { .. })
            && selection.is_collapsed()
            && open < head
            && head <= close;
        let caret_child = caret_inside
            .then(|| {
                children.iter().position(|child| {
                    let (a, b) = match child {
                        InlineChild::Text(range) => (range.start, range.end),
                        InlineChild::Atom { pos, .. } => (*pos, *pos + 1),
                        InlineChild::Inline(inner) => (inner.open, inner.close + 1),
                    };
                    a <= head && head <= b
                })
            })
            .flatten();
        let selected = self.selection_drawn
            && matches!(selection, Selection::Node { pos, level: None, end: e }
                if *pos == open && *e == end);
        let in_selection = self.selection_drawn
            && !selection.is_collapsed()
            && !matches!(selection, Selection::Cells(_) | Selection::Gap { .. })
            && {
                let range = selection.range();
                range.start < end && range.end > open
            };
        InlineState {
            caret_inside,
            caret_child,
            selected,
            in_selection,
            hovered: self.hover.and_then(|hover| hover.part_of(id)),
            focused: self.focused,
        }
    }
}

pub(crate) struct NodeFacts {
    attrs: BTreeMap<String, AttrValue>,
    children: Vec<InlineChild>,
    siblings: Vec<InlineChild>,
    index_in_parent: Option<usize>,
}

impl NodeFacts {
    pub(crate) fn of(doc: &Document, node: &InlineRef) -> NodeFacts {
        NodeFacts::with_attrs(doc, node, doc.inline_attrs(&node.id))
    }

    fn with_attrs(
        doc: &Document,
        node: &InlineRef,
        attrs: BTreeMap<String, AttrValue>,
    ) -> NodeFacts {
        let (siblings, index_in_parent) = match node.parent.as_ref().and_then(|p| doc.inline(p)) {
            Some(parent) => {
                let siblings = doc.inline_children(&parent);
                let at = siblings
                    .iter()
                    .position(|child| matches!(child, InlineChild::Inline(r) if r.id == node.id));
                (siblings, at)
            }
            None => (Vec::new(), None),
        };
        NodeFacts {
            attrs,
            children: doc.inline_children(node),
            siblings,
            index_in_parent,
        }
    }

    pub(crate) fn info<'a>(
        &'a self,
        node: &'a InlineRef,
        style: BlockStyle,
        typography: &'a Typography,
    ) -> InlineNodeInfo<'a> {
        InlineNodeInfo {
            kind: InlineKind::Container(node),
            family: node.family(),
            id: &node.id,
            attrs: &self.attrs,
            children: &self.children,
            siblings: &self.siblings,
            index_in_parent: self.index_in_parent,
            style,
            typography,
        }
    }
}

pub(crate) fn state_now(
    editor: &crate::engine::Editor,
    (input, accepts_input, focused): (crate::view::extension::InputOwner, bool, bool),
    hover: Option<&InlineHover>,
    id: &InstanceId,
) -> Option<InlineState> {
    let doc = editor.document();
    let selection = editor.selection();
    let drawn = input == crate::view::extension::InputOwner::View;
    let inputs = StateInputs {
        selection: &selection,
        selection_drawn: drawn,
        caret_drawn: drawn
            && accepts_input
            && matches!(selection, Selection::Text { .. })
            && selection.is_collapsed(),
        focused,
        hover,
    };
    if let Some(node) = doc.inline(id) {
        let children = doc.inline_children(&node);
        return Some(inputs.state_of(id, (node.open, node.close), &children, false));
    }
    let pos = doc.atom(id)?.range?.start;
    Some(inputs.state_of(id, (pos, pos), &[], true))
}

pub(crate) fn exposed(
    doc: &Document,
    layouts: &crate::view::layout::DocumentLayout,
    blocks: &[(usize, (f32, f32), Rc<BlockLayout>)],
    inputs: &StateInputs<'_>,
) -> Vec<Rc<ExposedInline>> {
    let mut out = Vec::new();
    if !layouts.has_inline_views() {
        return out;
    }
    for (index, origin, layout) in blocks {
        if layout.hiding.whole || (layout.tokens.is_empty() && layout.atoms.is_empty()) {
            continue;
        }
        let Some(block) = doc.block(*index) else {
            continue;
        };
        let text_start = block.range.start + 1;
        let mut nodes: Vec<(usize, Rc<ExposedInline>)> = Vec::new();
        let mut seen: HashSet<&InstanceId> = HashSet::new();
        let watched: HashSet<&InstanceId> = layout
            .tokens
            .iter()
            .filter(|token| token.needs_caret_look)
            .map(|token| &token.id)
            .collect();
        for token in layout.tokens.iter().filter(|token| token.paired()) {
            if !seen.insert(&token.id) {
                continue;
            }
            let Some(view) = layouts.inline_view(token.id.family()) else {
                continue;
            };
            let Some(node) = doc.inline(&token.id) else {
                continue;
            };
            let attrs = match &token.attrs {
                Some(attrs) => BTreeMap::clone(attrs),
                None => doc.inline_attrs(&node.id),
            };
            let NodeFacts {
                attrs,
                children,
                siblings,
                index_in_parent,
            } = NodeFacts::with_attrs(doc, &node, attrs);
            let geometry =
                container_geometry(layout, *index, *origin, text_start, &node, &children);
            let state = inputs.state_of(&node.id, (node.open, node.close), &children, false);
            let watched = watched.contains(&node.id);
            nodes.push((
                node.open,
                Rc::new(ExposedInline {
                    id: node.id.clone(),
                    block: *index,
                    attrs,
                    node: Some(node),
                    atom: None,
                    children,
                    siblings,
                    index_in_parent,
                    style: layout.style,
                    state,
                    geometry,
                    view: view.clone(),
                    watched,
                    digest: Cell::new(None),
                    reached: Cell::new(false),
                }),
            ));
        }
        for atom in &layout.atoms {
            let Some(view) = layouts.inline_view(atom.id.family()) else {
                continue;
            };
            let Some((row, x0, x1)) = layout.atom_box(atom.offset) else {
                continue;
            };
            let pos = text_start + layout.block_offset(atom.offset).0;
            let cell = Rect::new(
                origin.0 + layout.text_x + x0,
                origin.1 + layout.text_y + layout.row_top(row),
                (x1 - x0).max(0.0),
                layout.style.line_height,
            );
            let (siblings, index_in_parent) = match doc.inline_at(pos).into_iter().next() {
                Some(parent) => {
                    let siblings = doc.inline_children(&parent);
                    let at = siblings.iter().position(
                        |child| matches!(child, InlineChild::Atom { pos: p, .. } if *p == pos),
                    );
                    (siblings, at)
                }
                None => (Vec::new(), None),
            };
            nodes.push((
                pos,
                Rc::new(ExposedInline {
                    id: atom.id.clone(),
                    block: *index,
                    node: None,
                    atom: Some(ExposedAtom {
                        offset: layout.block_offset(atom.offset).0,
                        meta: atom.meta.clone(),
                        text: atom.text.clone(),
                        default_width: atom.default_width,
                        requested_width: atom.requested_width,
                    }),
                    attrs: BTreeMap::new(),
                    children: Vec::new(),
                    siblings,
                    index_in_parent,
                    style: layout.style,
                    state: inputs.state_of(&atom.id, (pos, pos), &[], true),
                    geometry: atom_geometry(
                        layout,
                        *index,
                        (cell, row),
                        (&atom.id, pos),
                        atom.requested_width,
                    ),
                    view: view.clone(),
                    watched: false,
                    digest: Cell::new(None),
                    reached: Cell::new(false),
                }),
            ));
        }
        nodes.sort_by_key(|(pos, _)| *pos);
        out.extend(nodes.into_iter().map(|(_, node)| node));
    }
    out
}

fn holds_character(child: &InlineChild, pos: usize) -> bool {
    match child {
        InlineChild::Text(range) => range.start <= pos && pos < range.end,
        InlineChild::Atom { pos: at, .. } => *at == pos,
        InlineChild::Inline(inner) => inner.open <= pos && pos <= inner.close,
    }
}

pub(crate) fn hit_at(
    doc: &Document,
    layout: &BlockLayout,
    offset: usize,
    pos: usize,
) -> Option<InlineHit> {
    let atom = layout
        .atoms
        .iter()
        .any(|atom| atom.offset == offset)
        .then_some(pos);
    let around = || {
        if doc.schema().has_inlines() {
            doc.inline_at(pos).into_iter().next()
        } else {
            None
        }
    };
    let (node, part) = match layout.token(offset).filter(|token| token.paired()) {
        Some(token) => (doc.inline(&token.id)?, InlinePart::token(token.role)),
        None => match around() {
            Some(node) => {
                let children = doc.inline_children(&node);
                let at = children
                    .iter()
                    .position(|child| holds_character(child, pos))?;
                (node, InlinePart::Child(at))
            }
            None => {
                return atom.map(|pos| InlineHit {
                    pos,
                    part: InlinePart::Open,
                    atom: Some(pos),
                });
            }
        },
    };
    Some(InlineHit {
        pos: node.open,
        part,
        atom,
    })
}

pub(crate) fn hover_of(doc: &Document, hit: &InlineHit) -> InlineHover {
    let atom = hit.atom_id(doc);
    let mut nodes = Vec::new();
    match hit.node(doc) {
        None => {
            if let Some(id) = &atom {
                nodes.push((id.clone(), InlinePart::Open));
            }
        }
        Some(node) => {
            nodes.push((node.id.clone(), hit.part));
            let mut inner = node;
            while let Some(parent) = inner.parent.as_ref().and_then(|id| doc.inline(id)) {
                let at = doc
                    .inline_children(&parent)
                    .iter()
                    .position(|child| matches!(child, InlineChild::Inline(r) if r.id == inner.id));
                if let Some(at) = at {
                    nodes.push((parent.id.clone(), InlinePart::Child(at)));
                }
                inner = parent;
            }
        }
    }
    InlineHover { nodes, atom }
}

pub(crate) fn token_costs_a_press(doc: &crate::model::Document, pos: usize) -> bool {
    crate::engine::stops::Stops::new(doc, None).token_costs_a_press(pos)
}

pub(crate) fn placeholders_for(asked: f32, unit: f32, max: usize) -> usize {
    if asked.is_nan() || asked <= 0.0 || unit.is_nan() || unit <= 0.0 {
        return 0;
    }
    #[expect(
        clippy::cast_sign_loss,
        reason = "a float cast saturates; the operand is positive"
    )]
    let n = (asked / unit - 1e-5).ceil().max(0.0) as usize;
    n.min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_rounds_up_to_whole_placeholders() {
        assert_eq!(placeholders_for(13.37, 10.0, 100), 2);
        assert_eq!(placeholders_for(20.0, 10.0, 100), 2);
        assert_eq!(placeholders_for(20.001, 10.0, 100), 3);
        assert_eq!(placeholders_for(0.3, 10.0, 100), 1);
        assert_eq!(placeholders_for(3.0 * 3.3, 3.3, 100), 3);
        assert_eq!(placeholders_for(0.0, 10.0, 100), 0);
        assert_eq!(placeholders_for(-5.0, 10.0, 100), 0);
        assert_eq!(placeholders_for(f32::NAN, 10.0, 100), 0);
        assert_eq!(placeholders_for(500.0, 10.0, 7), 7);
    }
}
