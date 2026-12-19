use std::any::Any;
use std::ops::Range as StdRange;
use std::rc::Rc;
use std::time::Duration;

use crate::engine::{Command, Editor, Outcome, Selection};
use crate::model::{Document, Range};

mod api;
mod canvas;
mod layer;
mod parts;
mod text_colors;

pub(crate) use api::find_mut;
pub use api::{Extension, find};
pub use canvas::{Canvas, MeasuredMark};
pub use layer::{Layer, Slot};
crate::model::pub_for_internals_item! {
    pub use layer::slot_groups;
}
pub use parts::{BlockChange, BlockParts, Part, PartsBlock};
pub use text_colors::{ColoredRange, TextBlock, TextColors};

use crate::view::glyphs::{PositionedGlyph, row_glyphs_at};
use crate::view::layout::{
    Affinity, BlockGeometry, BlockLayout, DocumentLayout, GlyphRect, RangeRow, Rect, RowRef,
};
use crate::view::shaper::{FontFace, FontId, Shaper};
use crate::view::theme::{Color, Theme};
use crate::view::typography::Typography;

/// Who handles the pointer and the keys the extensions pass on.
///
/// Every pointer and key event reaches the installed extensions first,
/// whoever owns input; this decides what happens to one they pass. It is
/// the one switch an extension that takes over the gestures over a
/// document needs (a custom selection model, a placement or drawing tool,
/// a reading view with its own navigation), and it is separate from
/// whether the view is editable: a view that is not editable types
/// nothing whoever owns input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InputOwner {
    /// The view: typing and the keymap while the view is editable, pointer
    /// selection, the caret and the selection drawn, and the I-beam.
    #[default]
    View,
    /// The extensions alone. The view types nothing, runs no keymap and
    /// starts no pointer selection whatever an extension answers, and
    /// draws no caret and no selection; the engine's selection may still
    /// be set (so copy and assistive technology see it) and is simply not
    /// drawn. The pointer is the arrow unless an extension asks for
    /// another.
    Extensions,
}

/// What an extension did with an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handled {
    /// The extension owns it: propagation stops, the view redraws, and
    /// the view's own handling is skipped. This is how an extension
    /// claims a key or a press while the view owns input — so claim one
    /// only when it is yours: an extension that consumed every escape
    /// would take it from the view's own uses of it, and one that
    /// consumed every pointer move would end the view's drag selection.
    Consumed,
    /// Not the extension's: the next extension sees it, and then the view
    /// handles it if it owns input ([`InputOwner::View`]).
    Pass,
}

/// The modifier keys held when an event was delivered. The editor's own,
/// so an extension reads the same five booleans whatever window system
/// delivered them; an adapter fills in what its platform has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Modifiers {
    /// Control.
    pub control: bool,
    /// Option / Alt.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Command on a Mac, the Windows key elsewhere.
    pub platform: bool,
    /// The `fn` key.
    pub function: bool,
}

/// A pointer button, in the three the editor distinguishes. A window
/// system's extra buttons (back, forward) arrive as `None`: nothing here
/// reads them, and inventing names for them would be guessing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerButton {
    /// The primary button.
    Left,
    /// The middle button or wheel press.
    Middle,
    /// The secondary button.
    Right,
}

/// The pointer shapes the editor and its extensions ask for — only the
/// ones actually asked for, so an adapter has a short list to map onto
/// its platform's cursors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CursorIcon {
    /// The ordinary arrow: the default while the extensions own input.
    Arrow,
    /// The text I-beam: the default while the view owns input.
    IBeam,
    /// A hand over something clickable.
    PointingHand,
    /// The crosshair.
    Crosshair,
    /// The horizontal resize cursor, over a table column edge.
    ResizeLeftRight,
    /// An open hand, over something that can be picked up and dragged.
    Grab,
    /// A closed hand, while something is being dragged
    /// ([`Gesture::cursor`]).
    Grabbing,
}

/// A drag of a host's own (a node picked up by its grip, a handle) that
/// the view routes the pointer to while it runs, whatever happens to the
/// element it started on ([`Host::begin_gesture`], a front end's
/// `begin_gesture`).
///
/// While it runs, every move and the release reach its owner, the
/// extension that began it, through [`Extension::gesture`], wherever the
/// pointer is; the view takes no press, makes no selection and shows the
/// gesture's cursor; Escape reaches the owner as [`GestureEvent::Cancel`]
/// before anything else; a wheel scrolls the page and the gesture goes on;
/// and near the page's edges it autoscrolls as [`Gesture::autoscroll`]
/// says, each step delivering a move at the same window point, so a target
/// read from the pointer follows the page as it scrolls.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Gesture {
    /// Whether, and where, the page scrolls by itself while the pointer
    /// is held near its edges.
    pub autoscroll: Autoscroll,
    /// The pointer while the gesture runs; `None` leaves it to the
    /// extensions and the view, as at any time.
    pub cursor: Option<CursorIcon>,
}

impl Gesture {
    /// A gesture that autoscrolls as `autoscroll` says and shows `cursor`.
    pub fn new(autoscroll: Autoscroll, cursor: Option<CursorIcon>) -> Gesture {
        Gesture { autoscroll, cursor }
    }
}

/// When a [`Gesture`] scrolls the page by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Autoscroll {
    /// Never: the page scrolls only when the user scrolls it.
    #[default]
    Off,
    /// While the pointer is above or below the page, as fast as a drag
    /// selection scrolls: faster the further past the edge it is.
    OutsideViewport,
    /// While the pointer is within this many pixels of the page's top or
    /// bottom edge, or beyond it: what dragging something over a page
    /// wants, since its target is on the page. Faster the deeper in it
    /// is, up to a limit.
    NearEdge(f32),
}

/// What the owner of a running [`Gesture`] hears
/// ([`Extension::gesture`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GestureEvent {
    /// The pointer moved, wherever it is, or the page scrolled under it
    /// (by itself, or by a wheel): the event is at the pointer's window
    /// point, resolved against the page as it is now.
    Move(PointerEvent),
    /// The button came up, wherever it is. The gesture has ended.
    End(PointerEvent),
    /// Escape, or the host ended it (GPUI's
    /// `EditorView::cancel_gesture`). The gesture has ended.
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum GestureChange {
    Begin {
        owner: Option<std::any::TypeId>,
        gesture: Gesture,
    },
    End,
}

impl Eq for GestureChange {}

/// Which pointer transition an event is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    /// A button went down inside the view.
    Down,
    /// The pointer moved (anywhere in the window; see
    /// [`PointerEvent::inside`]).
    Move,
    /// A button came up (inside or outside).
    Up,
}

/// A pointer event as the window delivers it, before the view resolves
/// it against the layout. The headless entry point
/// `EditorView::pointer_event` takes one.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PointerInput {
    /// Down, move or up.
    pub kind: PointerKind,
    /// Window coordinates, in logical pixels.
    pub window_point: (f32, f32),
    /// The button, for down and up.
    pub button: Option<PointerButton>,
    /// Click count for a down event (1, 2, 3), else 0.
    pub click_count: usize,
    /// Modifier keys.
    pub modifiers: Modifiers,
    /// The pointer is over the view.
    pub inside: bool,
    /// A button is held (a move during a drag).
    pub dragging: bool,
}

impl PointerInput {
    /// A primary-button press at a window point.
    pub fn down(window_point: (f32, f32)) -> PointerInput {
        PointerInput {
            kind: PointerKind::Down,
            window_point,
            button: Some(PointerButton::Left),
            click_count: 1,
            modifiers: Modifiers::default(),
            inside: true,
            dragging: false,
        }
    }

    /// A move to a window point, `dragging` with the primary button held.
    pub fn moved(window_point: (f32, f32), dragging: bool) -> PointerInput {
        PointerInput {
            kind: PointerKind::Move,
            window_point,
            button: None,
            click_count: 0,
            modifiers: Modifiers::default(),
            inside: true,
            dragging,
        }
    }

    /// A primary-button release at a window point.
    pub fn up(window_point: (f32, f32)) -> PointerInput {
        PointerInput {
            kind: PointerKind::Up,
            window_point,
            button: Some(PointerButton::Left),
            click_count: 0,
            modifiers: Modifiers::default(),
            inside: true,
            dragging: false,
        }
    }
}

/// A pointer event resolved against the layout: the raw point, the point
/// in document space, and the document position under it with the
/// affinity a click there implies (what a browser's
/// `caretRangeFromPoint` answers), done by the view so the extension
/// never reads rows itself.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PointerEvent {
    /// Down, move or up.
    pub kind: PointerKind,
    /// Window coordinates, in logical pixels.
    pub window_point: (f32, f32),
    /// Document space (x from the column's left edge, y from the top of
    /// the first block).
    pub point: (f32, f32),
    /// The position under the point (any point maps to one; see
    /// `DocumentLayout::hit_test`).
    pub pos: usize,
    /// The affinity of that position.
    pub affinity: Affinity,
    /// The button, for down and up.
    pub button: Option<PointerButton>,
    /// Click count for a down event.
    pub click_count: usize,
    /// Modifier keys.
    pub modifiers: Modifiers,
    /// The pointer is over the view; a move with this false is the
    /// pointer leaving it.
    pub inside: bool,
    /// A button is held.
    pub dragging: bool,
    /// What the pointer is on among the inline nodes
    /// ([`crate::extension::inline::InlineHit`]): the innermost inline container
    /// under it and the part of it, and the inline atom under it. `None`
    /// off every inline node.
    pub inline: Option<crate::view::inline::InlineHit>,
}

/// Per-frame facts handed to an extension's `prepaint` and carried by
/// every [`Painter`], in document space (the frame's column is fixed
/// after prepaint; `Painter` has the window mapping).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Frame {
    /// Frame counter.
    pub frame: u64,
    /// Time since the previous frame's prepaint; zero on the first frame.
    /// Measured on the front end's clock
    /// ([`crate::view::clock::Clock::now`]): the wall clock, unless the
    /// host or a test gave the view another. Unclamped: an animation that
    /// should not jump after a stall clamps it itself.
    pub dt: Duration,
    /// Who handles the input the extensions pass on.
    pub input: InputOwner,
    /// The colors in effect.
    pub theme: Theme,
    /// The platform asks for reduced motion. The view only carries the flag;
    /// an extension that animates reads [`Host::reduced_motion`] and skips
    /// its transitions.
    pub reduced_motion: bool,
    /// The view holds keyboard focus.
    pub focused: bool,
    /// The scroll offset (document-space y at the top of the page).
    pub scroll_y: f32,
    /// The visible region in document space, this frame's.
    pub viewport: Rect,
}

impl Frame {
    /// The first frame over `viewport`: no time elapsed, the view owning
    /// input, the light theme, focused, unscrolled, motion not reduced.
    /// For an extension's own tests; the view builds the real ones.
    pub fn new(viewport: Rect) -> Frame {
        Frame {
            frame: 0,
            dt: Duration::ZERO,
            input: InputOwner::View,
            theme: Theme::light(),
            reduced_motion: false,
            focused: true,
            scroll_y: 0.0,
            viewport,
        }
    }
}

/// Side effects an extension asked the view for during a callback,
/// applied by the view once the callback returns (the extension has no
/// window or app context of its own).
///
/// The fields are private and the accessors below are the whole of the
/// reading interface: applying them in the right order is
/// the view's, not an adapter's, so nothing outside this crate
/// needs to take them apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Effects {
    pub(crate) notify: bool,
    pub(crate) animate: bool,
    pub(crate) clipboard: Option<String>,
    pub(crate) focus: bool,
    pub(crate) reveal: Option<Range>,
    pub(crate) edited: bool,
    pub(crate) selected: bool,
    pub(crate) gesture: Option<GestureChange>,
}

impl Effects {
    /// A redraw was requested.
    pub fn notify(&self) -> bool {
        self.notify
    }

    /// Another animation frame was requested.
    pub fn animate(&self) -> bool {
        self.animate
    }

    /// Text to put on the system clipboard.
    pub fn clipboard(&self) -> Option<&str> {
        self.clipboard.as_deref()
    }

    /// Keyboard focus was requested.
    pub fn focus(&self) -> bool {
        self.focus
    }

    /// A range the next prepaint should scroll into view.
    pub fn reveal(&self) -> Option<Range> {
        self.reveal
    }

    /// Fold another callback's effects into these, so an adapter that
    /// dispatches to several extensions applies one set at the end.
    /// Booleans are ORed; the last clipboard payload and the last reveal
    /// range win.
    pub fn merge(&mut self, other: Effects) {
        self.notify |= other.notify;
        self.animate |= other.animate;
        self.focus |= other.focus;
        self.edited |= other.edited;
        self.selected |= other.selected;
        if other.clipboard.is_some() {
            self.clipboard = other.clipboard;
        }
        if other.reveal.is_some() {
            self.reveal = other.reveal;
        }
        if other.gesture.is_some() {
            self.gesture = other.gesture;
        }
    }
}

/// What a headless dispatch returned: the extension's verdict and the
/// effects it asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Dispatch {
    /// Consumed or passed.
    pub handled: Handled,
    /// Requested side effects.
    pub effects: Effects,
}

impl Dispatch {
    pub(crate) fn pass() -> Dispatch {
        Dispatch {
            handled: Handled::Pass,
            effects: Effects::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct HostInfo {
    pub(crate) input: InputOwner,
    pub(crate) theme: Theme,
    pub(crate) reduced_motion: bool,
    pub(crate) focused: bool,
    pub(crate) scroll_y: f32,
    pub(crate) viewport: Option<Rect>,
    pub(crate) accepts_input: bool,
    pub(crate) inline_hover: Option<crate::view::inline::InlineHover>,
}

/// The editor as an extension sees it during a callback: the engine and
/// the layout for queries and the selection mirror, plus a place to ask
/// for effects. Borrowed for the duration of one callback.
#[derive(Debug)]
pub struct Host<'a> {
    editor: &'a mut Editor,
    layout: &'a mut DocumentLayout,
    shaper: &'a dyn Shaper,
    info: HostInfo,
    effects: Effects,
}

impl<'a> Host<'a> {
    pub(crate) fn new(
        editor: &'a mut Editor,
        layout: &'a mut DocumentLayout,
        shaper: &'a dyn Shaper,
        info: HostInfo,
    ) -> Host<'a> {
        Host {
            editor,
            layout,
            shaper,
            info,
            effects: Effects::default(),
        }
    }

    pub(crate) fn into_effects(self) -> Effects {
        self.effects
    }

    /// The document.
    pub fn document(&self) -> &Document {
        self.editor.document()
    }

    pub(crate) fn editor(&self) -> &Editor {
        self.editor
    }

    /// The layout cache.
    pub fn layout(&self) -> &DocumentLayout {
        self.layout
    }

    /// The layout cache, mutably (`ensure_block` and friends).
    pub fn layout_mut(&mut self) -> &mut DocumentLayout {
        self.layout
    }

    /// Lay out again only the blocks whose colors registered under `name`
    /// changed ([`DocumentLayout::recolor_changed`]), asked of the document
    /// as it is now. Answers how many blocks lost their layout.
    pub fn recolor_changed(&mut self, name: &str) -> usize {
        self.layout.recolor_changed(name, self.editor.document())
    }

    /// The shaper of this callback (the window's, or a test's).
    pub fn shaper(&self) -> &dyn Shaper {
        self.shaper
    }

    /// Who handles the input the extensions pass on.
    pub fn input_owner(&self) -> InputOwner {
        self.info.input
    }

    /// The editor's colors in effect; `Theme::background` is the page
    /// color, for a fill that has to match it.
    pub fn theme(&self) -> Theme {
        self.info.theme
    }

    /// The platform asks for reduced motion. The view only carries the flag;
    /// an extension that animates reads this and skips its transitions.
    pub fn reduced_motion(&self) -> bool {
        self.info.reduced_motion
    }

    /// The view holds keyboard focus.
    pub fn focused(&self) -> bool {
        self.info.focused
    }

    /// The scroll offset.
    pub fn scroll_y(&self) -> f32 {
        self.info.scroll_y
    }

    /// The visible region in document space as of the **previous**
    /// frame, whose column is the last one fixed; `None` before the first
    /// frame. In `prepaint`, [`Frame::viewport`] is this frame's.
    pub fn viewport(&self) -> Option<Rect> {
        self.info.viewport
    }

    /// The position under a document-space point and the affinity a
    /// click there implies. Every point
    /// resolves: outside a row the nearest position on the nearest row,
    /// which is what a drag wants. Use [`Host::row_at_point`] to tell a
    /// point over the text from one in the margins.
    pub fn hit_test(&mut self, x: f32, y: f32) -> (usize, Affinity) {
        self.layout
            .hit_test(self.editor.document(), x, y, self.shaper)
    }

    /// The row a document-space point is over, or `None` when the point
    /// is not over the text (`DocumentLayout::row_at_point`, which
    /// documents the region): the query an extension needs to tell a
    /// hover over a word from one in the margin beside it, since
    /// [`Host::hit_test`] answers every point.
    pub fn row_at_point(&mut self, x: f32, y: f32, tolerance: f32) -> Option<RowRef> {
        self.layout
            .row_at_point(self.editor.document(), x, y, tolerance, self.shaper)
    }

    /// The place between blocks nearest a document-space point and where
    /// its line is drawn (`DocumentLayout::boundary_at`): what a drag
    /// handle shows while a node is dragged, and moves it to on the drop
    /// ([`crate::engine::Command::MoveNode`]).
    pub fn boundary_at(&mut self, x: f32, y: f32) -> Option<crate::view::layout::BoundaryLine> {
        self.layout.boundary_at(self.editor.document(), x, y)
    }

    /// The gaps the presentation opens, where they are placed: each one's
    /// index in the presentation's gaps and its frame in document space
    /// ([`DocumentLayout::gap_frames`]). What a drag's indicator is drawn
    /// in.
    pub fn gap_frames(&mut self) -> Vec<(usize, Rect)> {
        self.layout.gap_frames()
    }

    /// Glyph-box-tall rectangles of a range with block metadata, laying
    /// out off-screen blocks on demand (`DocumentLayout::glyph_rects_for_range`).
    pub fn glyph_rects(&mut self, range: Range) -> Vec<GlyphRect> {
        self.layout
            .glyph_rects_for_range(self.editor.document(), range, self.shaper)
    }

    /// A range's rows with their baselines and metrics, one per visual
    /// row, laying out off-screen blocks on demand
    /// (`DocumentLayout::range_rows`): what an underline or a bracket is
    /// placed against.
    pub fn range_rows(&mut self, range: Range) -> Vec<RangeRow> {
        self.layout
            .range_rows(self.editor.document(), range, self.shaper)
    }

    /// Where a caret at `end` stands, in document space: zero wide at the
    /// caret's x, as tall as its row's line, on the side of a line break
    /// `affinity` names. The rectangle the view's own caret is centered on
    /// (`Typography::caret` gives its width), for a caret of the host's own
    /// at any position: another person's caret in a shared document, a
    /// bookmark, a drop point. Lays out the block on demand.
    pub fn caret_rect(&mut self, end: crate::engine::drawn::TextEnd, affinity: Affinity) -> Rect {
        self.layout
            .bounds_for_caret_at(self.editor.document(), end, affinity, self.shaper)
    }

    /// Where inline node `id` is, in document space: its rows, its tokens'
    /// rooms and its children's parts ([`crate::extension::inline::InlineGeometry`]),
    /// for an inline container or an atom. Laid out on demand. `None` for
    /// no node: a broken or missing instance, or one in a block hidden
    /// whole. Add the painter's origin for the window, or an egui widget's
    /// `origin()`, to anchor a popover ([`crate::extension::inline`],
    /// "Anchoring a popover").
    pub fn inline_geometry(
        &mut self,
        id: &crate::model::InstanceId,
    ) -> Option<crate::view::inline::InlineGeometry> {
        self.layout
            .inline_geometry(self.editor.document(), id, self.shaper)
    }

    /// Inline node `id`'s state now ([`crate::extension::inline::InlineState`]):
    /// the engine's selection as the view draws it, focus, and where the
    /// pointer was at its last move. `None` for no node.
    pub fn inline_state(
        &self,
        id: &crate::model::InstanceId,
    ) -> Option<crate::view::inline::InlineState> {
        crate::view::inline::state_now(
            self.editor,
            (self.info.input, self.info.accepts_input, self.info.focused),
            self.info.inline_hover.as_ref(),
            id,
        )
    }

    /// The advance width of `text` set as one line in `family` at `size`
    /// pixels, by the text system the view draws with.
    pub fn label_width(&self, text: &str, family: &str, size: f32) -> f32 {
        ShaperText(self.shaper).label_width(text, family, size)
    }

    /// The rows a range touches.
    pub fn rows_for_range(&mut self, range: Range) -> Vec<RowRef> {
        self.layout
            .rows_for_range(self.editor.document(), range, self.shaper)
    }

    /// The row a caret on `row` moves to going up or down, the caret's
    /// own step (`DocumentLayout::adjacent_row`): wrapped rows count,
    /// blocks hidden whole are passed over, a table is entered and left
    /// in the column under `goal_x` (document space). `None` at the top
    /// or bottom of the document. For an extension that moves a target of
    /// its own a line at a time; off-screen blocks are laid out on demand,
    /// so the rows are the real ones wherever they are.
    pub fn adjacent_row(&mut self, row: RowRef, up: bool, goal_x: f32) -> Option<RowRef> {
        self.layout
            .adjacent_row(self.editor.document(), row, up, goal_x, self.shaper)
    }

    /// The positions a row holds, its first to the last one hit testing
    /// returns for it (`DocumentLayout::row_range`).
    pub fn row_range(&mut self, row: RowRef) -> Range {
        self.layout
            .row_range(self.editor.document(), row, self.shaper)
    }

    /// The placeholders held in place of hidden text
    /// ([`crate::engine::hidden::Placeholder`]) over `region`, document
    /// space, among the blocks already laid out (nothing is measured):
    /// what an extension paints a fold marker or a toggle into and takes
    /// clicks on. In `prepaint`, pass [`Frame::viewport`]; at a pointer
    /// event, [`Host::viewport`]. The frame hands the same list to the
    /// adapter ([`crate::extension::frame::Prepared::placeholders`]).
    pub fn placeholders(&mut self, region: Rect) -> Vec<crate::view::layout::PlaceholderBox> {
        self.layout
            .placeholders_in(region.y..region.y + region.height)
    }

    /// The header rooms of the parts of blocks ([`BlockParts`]) over
    /// `region`, document space, among the blocks already laid out (nothing
    /// is measured): what an extension paints a part's header into and
    /// takes clicks on. In `prepaint`, pass [`Frame::viewport`]; at a
    /// pointer event, [`Host::viewport`].
    ///
    /// The room reads nothing to assistive technology, which reads the
    /// block as one paragraph of its stored text. An extension that paints
    /// a header here exposes it to assistive technology itself.
    pub fn headers(&mut self, region: Rect) -> Vec<crate::view::layout::HeaderBox> {
        self.layout.headers_in(region.y..region.y + region.height)
    }

    /// A block's edges, rows and font metrics (laid out on demand).
    pub fn block_geometry(&mut self, index: usize) -> Option<BlockGeometry> {
        self.layout
            .block_geometry(self.editor.document(), index, self.shaper)
    }

    /// Lay out a block if needed and return it.
    pub fn ensure_block(&mut self, index: usize) -> Option<Rc<BlockLayout>> {
        if index >= self.layout.block_count() {
            return None;
        }
        Some(
            self.layout
                .ensure_block(self.editor.document(), index, self.shaper),
        )
    }

    /// The positioned glyphs of a row, from the cached shaping: for a
    /// text effect that works from glyph outlines. Empty for a shaper
    /// that keeps no glyphs (see `Shaper::glyph_detail`).
    pub fn row_glyphs(&mut self, row: RowRef) -> Vec<PositionedGlyph> {
        let Some(layout) = self.ensure_block(row.block) else {
            return Vec::new();
        };
        let place = self.layout.block_place(row.block);
        row_glyphs_at(&layout, place.x, place.y, row.row).collect()
    }

    /// The face a glyph's font id refers to, for
    /// [`crate::view::fonts::FontRegistry::find`].
    pub fn font_face(&self, id: FontId) -> Option<FontFace> {
        self.layout.font_face(id).cloned()
    }

    /// Select a range in the engine, so copy, the accessibility tree and
    /// the next command see it. It is drawn like any selection while the
    /// view owns input, and not drawn while the extensions do.
    pub fn set_selection(&mut self, range: Range) {
        let before = self.editor.selection();
        let _ = self
            .editor
            .set_selection(Selection::new(range.start, range.end));
        self.effects.selected |= self.editor.selection() != before;
    }

    /// The image of `node` as the layout has it now
    /// ([`DocumentLayout::node_image`]): its size and its frame where it
    /// stands, for an extension that lifts a node and keeps where each
    /// part of it was. `None` when the node is not found.
    pub fn node_image(
        &mut self,
        node: crate::engine::NodeRef,
    ) -> Option<crate::view::layout::NodeImage> {
        self.layout
            .node_image(self.editor.document(), node, self.shaper)
    }

    /// Run an engine command, bringing the layout up to date with it as
    /// the view does, and after the callback, as after a command of its
    /// own, the caret is revealed, its blink restarts and a change drops
    /// the goal column. The engine's configuration decides what is
    /// allowed, whoever owns input.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]); a refused command is
    /// `Ok(Outcome::Rejected(..))`.
    pub fn execute(&mut self, command: Command) -> crate::model::Result<Outcome> {
        let outcome = self.editor.execute(command);
        self.layout.sync(self.editor.document());
        if let Ok(outcome) = &outcome {
            self.effects.edited |= outcome.document_changed();
            self.effects.selected |= outcome.selection_changed();
        }
        outcome
    }

    /// Show the document as `presentation` says from the next frame on
    /// ([`crate::view::presentation`]): the nodes a gesture moves dimmed or
    /// collapsed, gaps open where they would land. The view redraws.
    pub fn set_presentation(&mut self, presentation: crate::view::presentation::Presentation) {
        self.layout
            .set_presentation(self.editor.document(), presentation);
        self.notify();
    }

    /// The presentation as last set.
    pub fn presentation(&self) -> &crate::view::presentation::Presentation {
        self.layout.presentation()
    }

    /// Redraw after this callback.
    pub fn notify(&mut self) {
        self.effects.notify = true;
    }

    /// Take in the next change of what is hidden without the motion
    /// ([`crate::extension::layout::DocumentLayout::snap_next_change`]): call it before
    /// [`Host::rehide`] when the change is not hiding or showing text.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn snap_next_change(&mut self) {
        self.layout.snap_next_change();
    }

    /// What the application's hidden text answers changed (as
    /// [`crate::document::Edit::redraw`] says from code): what an extension calls after
    /// its click on a placeholder folded or unfolded what a provider
    /// reads. The layout takes the new answer in now, and the view
    /// redraws.
    pub fn rehide(&mut self) {
        self.editor.rehide();
        self.layout.sync(self.editor.document());
        self.effects.selected = true;
        self.notify();
    }

    /// Begin a gesture this extension owns ([`Gesture`]): from now until
    /// the release, Escape or [`Host::end_gesture`], the pointer's moves
    /// and its release reach this extension's [`Extension::gesture`]
    /// wherever they are, and the view stands aside. Call it from an input
    /// callback (`mouse_down`, `mouse_move`, `key_down`); the view takes
    /// focus, so Escape arrives. A gesture already running is replaced.
    pub fn begin_gesture(&mut self, gesture: Gesture) {
        self.effects.gesture = Some(GestureChange::Begin {
            owner: None,
            gesture,
        });
        self.effects.focus = true;
        self.effects.notify = true;
    }

    /// End the gesture this extension began, before its release (a drag
    /// that never passed its threshold, a drop decided elsewhere). Its
    /// owner hears nothing more of it.
    pub fn end_gesture(&mut self) {
        self.effects.gesture = Some(GestureChange::End);
        self.effects.notify = true;
    }

    /// Redraw, and keep frames coming while an animation runs; ask again
    /// from each `prepaint` until settled. Honor
    /// [`Host::reduced_motion`] first.
    pub fn request_animation_frame(&mut self) {
        self.effects.notify = true;
        self.effects.animate = true;
    }

    /// Put text on the system clipboard, after the callback returns and
    /// before anything the view itself copies for the same event.
    pub fn write_clipboard(&mut self, text: impl Into<String>) {
        self.effects.clipboard = Some(text.into());
    }

    /// Give the view keyboard focus (the view already takes it on a
    /// press).
    pub fn request_focus(&mut self) {
        self.effects.focus = true;
    }

    /// Ask the next prepaint to scroll a range into view — the same
    /// reveal, with the same margin, that the view runs for its own caret
    /// after a command (`layout::scroll_to_reveal`). The range is revealed as one
    /// rectangle (the union of its glyph boxes), so pass the part that
    /// moved rather than a whole grown selection if only its edge should
    /// come on screen.
    ///
    /// For an extension that owns its own moving target — a selection of
    /// its own, a search match, a bookmark — this is the only way to
    /// scroll: the view keeps scrolling to itself. Ask on a *keyboard*
    /// move; a hover that scrolled the page under the pointer would be a
    /// trap.
    pub fn reveal_range(&mut self, range: Range) {
        self.effects.reveal = Some(range);
        self.effects.notify = true;
    }
}

/// What everything is painted onto: the frame's facts, the blocks
/// exposed this frame, and the drawing an adapter's surface can do.
///
/// A renderer and an extension both draw through this and
/// nothing else, so none of them names a window system. Rectangles are
/// in **document space** (x from the content column's left edge, y from
/// the top of the first block); the implementation puts them on screen.
///
/// An extension that needs more than the vocabulary below — a path, a
/// shader, its own shaped text — reaches its backend through
/// [`Painter::backend`] and is then a GPUI (or whatever) extension. On a
/// GPUI view that is `GpuiPainter::from(painter)`.
pub trait Painter {
    /// The frame being painted.
    fn frame(&self) -> &Frame;

    /// Window coordinates of document-space `(0, 0)` this frame.
    fn origin(&self) -> (f32, f32);

    /// The blocks exposed this frame (viewport plus overscan): index,
    /// **document-space** origin, layout. Painting is culled to these.
    ///
    /// Document space, like every other rectangle here: add
    /// [`Painter::origin`] for the window.
    fn exposed_blocks(&self) -> &[(usize, (f32, f32), Rc<BlockLayout>)];

    /// Keep animating: the view schedules another frame after this one.
    fn request_animation_frame(&mut self);

    /// Fill a document-space rectangle, with `radius` on every corner.
    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color);

    /// Fill a document-space rectangle and draw a solid border of
    /// `border_width` inside its edge, with `radius` on every corner.
    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    );

    /// Draw one line of text centered in a document-space rectangle, both
    /// horizontally and vertically, in `family` at `size` pixels. The
    /// label is a single run with no marks: this is for a placeholder or
    /// a chip, not for the document's text, which the view shapes.
    fn draw_label(&mut self, rect: Rect, text: &str, family: &str, size: f32, color: Color);

    /// The advance width [`Painter::draw_label`] would give `text` in
    /// `family` at `size` pixels, measured by the same text system that
    /// draws it: what a renderer or an extension asks before it decides
    /// how wide a box around a label is, or where a right-aligned label
    /// starts.
    ///
    /// An adapter implements this beside `draw_label`, which already
    /// shapes the text it is given; a recording double in a test answers
    /// with whatever stand-in width its assertions expect.
    fn measure_label(&self, text: &str, family: &str, size: f32) -> f32;

    /// Stroke the open polyline through `points`, `width` pixels thick,
    /// in `color`.
    ///
    /// The points are **document space and logical pixels**, the same
    /// space and the same units as [`Painter::fill_rect`]'s rectangle;
    /// the implementation puts them on screen, and nothing here is
    /// snapped to the pixel grid, because the rectangle verbs are not
    /// snapped either. `width` is the full thickness, centered on the
    /// line, so a `width` of 1 straddles a coordinate rather than
    /// filling the pixel below it.
    ///
    /// **Caps are butt** (the stroke stops at the first and last point)
    /// and **joins are miter, clamped**: past a miter length of
    /// [`MITER_LIMIT`] stroke widths the corner is cut off instead of
    /// spiking. Every back end in this repository does this natively,
    /// within a fraction of a pixel of the others — epaint's threshold
    /// is a right angle rather than a number it is told, so a corner
    /// sharper than 90° may be cut there and mitered by lyon and
    /// tiny-skia for a few more degrees. At the hairline widths a
    /// decoration is drawn in the difference is under a pixel; a thick
    /// line with a very sharp corner is the case where it shows.
    ///
    /// Nothing is drawn for fewer than two points, a non-positive or
    /// non-finite `width`, a fully transparent `color`, or a point that
    /// is not finite — see [`polyline_is_drawable`], which is the rule
    /// itself and what every implementation asks. Repeated points are
    /// allowed and draw nothing extra.
    ///
    /// There is deliberately **no `fill_path`** beside this. A filled
    /// path is one call in lyon (GPUI) and in tiny-skia, but epaint
    /// tessellates a filled path as a *convex* polygon and draws a
    /// concave one wrongly rather than refusing it — a silent,
    /// per-back-end difference in what an extension gets, which is the
    /// failure this trait is trying not to have. When a back end that
    /// fills concave paths honestly is wanted, it can be added then.
    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color);

    /// A handle on the adapter's own painting context: the escape hatch
    /// for an extension that draws what the vocabulary above has no word
    /// for. What comes back is the adapter's to interpret, and an
    /// extension reaches it through whatever the adapter offers — on a
    /// GPUI view, `GpuiPainter::from(painter)`, never a downcast of its
    /// own. An adapter whose painter borrows its window (GPUI's does)
    /// cannot put that painter behind `dyn Any`, which is `'static`,
    /// without erasing the borrow's lifetime; it should hand out a
    /// private type instead, so that its own accessor is the only
    /// downcast there is.
    fn backend(&mut self) -> &mut dyn Any;

    #[doc(hidden)]
    fn surface(&mut self) -> Option<&mut dyn crate::view::seam::Surface> {
        None
    }

    /// The document-space viewport rectangle.
    fn viewport(&self) -> Rect {
        self.frame().viewport
    }

    /// Document-space y range that is visible.
    fn visible_y(&self) -> StdRange<f32> {
        self.frame().viewport.y..self.frame().viewport.bottom()
    }

    /// How opaque what is drawn through this painter ends up, 0..1: 1 but
    /// while a node the presentation dims is painted
    /// ([`crate::view::presentation`]), or a block that fades during a
    /// motion of hiding and showing (both through
    /// [`crate::adapter::front_end::paint::Faded`]). What goes through the verbs above is
    /// faded for you; a hook or a renderer that draws with its own backend
    /// ([`Painter::backend`]) multiplies its own ink by this to fade with
    /// the block.
    fn opacity(&self) -> f32 {
        1.0
    }

    /// The motion of hiding and showing this frame paints, while text
    /// moves ([`crate::view::reflow`]): where every glyph, block and
    /// place of either page is at this moment. `None` while nothing
    /// moves. An extension reads it from its [`Canvas`]
    /// ([`Canvas::reflow`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    fn reflow(&self) -> Option<&crate::view::reflow::Moment> {
        None
    }

    /// The visible rows this frame, as the a11y tree and the text painter
    /// see them.
    fn exposed_rows(&self) -> Vec<RowRef> {
        self.exposed_blocks()
            .iter()
            .flat_map(|(index, _, layout)| {
                (0..layout.rows()).map(move |row| RowRef { block: *index, row })
            })
            .collect()
    }
}

impl std::fmt::Debug for dyn Painter + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn Painter").finish_non_exhaustive()
    }
}

/// How long a miter may get before [`Painter::stroke_polyline`] cuts the
/// corner off, as a multiple of the stroke's width — the SVG sense of
/// the word, so 1 is a corner no longer than the line is thick.
///
/// 1.5 is a little past the miter of a right angle (√2 ≈ 1.414), which
/// is where epaint switches to a cut of its own and the only threshold
/// this repository's three back ends can be brought near to agreeing on.
/// An adapter passes this to its stroker rather than taking the
/// stroker's default, which is 4 in both lyon and tiny-skia.
pub const MITER_LIMIT: f32 = 1.5;

/// Whether [`Painter::stroke_polyline`] draws anything at all: the rule
/// for the degenerate cases, in one place, so that three back ends
/// cannot disagree about which of them draw nothing.
///
/// A polyline is drawn when it has two or more points, all of them
/// finite, a finite positive width and a color that is not fully
/// transparent. Anything else draws nothing — never half a line, and
/// never a panic.
pub fn polyline_is_drawable(points: &[(f32, f32)], width: f32, color: Color) -> bool {
    points.len() >= 2
        && width.is_finite()
        && width > 0.0
        && color.a > 0.0
        && points.iter().all(|(x, y)| x.is_finite() && y.is_finite())
}

/// The block a [`BlockRenderer`] is being asked about: everything the
/// view knows after shaping it, so a renderer can decide a height and
/// draw a box without reading the document again.
#[derive(Clone, Copy, Debug)]
pub struct BlockInfo<'a> {
    /// Block index in the document.
    pub index: usize,
    /// The block type's **name**, which is what the renderer was
    /// registered under.
    pub type_name: &'a str,
    /// The block's type, parent chain and attributes. A renderer for
    /// quoted text looks at `block.parent()`: a quotation is a paragraph
    /// inside a `blockquote` container, so the type name alone does not
    /// say it is quoted.
    pub block: &'a crate::model::Block,
    /// The block's text, the concatenation of its runs.
    pub text: &'a str,
    /// The runs and their marks, covering `text` exactly.
    pub runs: &'a [crate::view::shaper::StyledRun],
    /// The content column's width, which is the block's box width.
    pub width: f32,
    /// The style the view resolved for the block: font size, row height,
    /// indent and gaps.
    pub style: crate::view::typography::BlockStyle,
    /// Rows the block's text wrapped to (at least 1).
    pub rows: usize,
    /// The height the view would use: `gap_before + rows × line_height +
    /// gap_after`. The default [`BlockRenderer::measure`] returns it.
    pub default_height: f32,
    /// The typography in force.
    pub typography: &'a crate::view::typography::Typography,
}

/// The inline atom a [`InlineRenderer`] is being asked about
/// ([`crate::model::atoms`]): its identity, its metadata and where it
/// sits, so a renderer can decide a width and draw a chip without
/// reading the document again.
#[derive(Clone, Copy, Debug)]
pub struct AtomInfo<'a> {
    /// The block the atom is in.
    pub block: usize,
    /// The atom's character offset within the block's text: the sentinel
    /// occupies exactly this one position.
    pub offset: usize,
    /// The atom's family, which is what the renderer was registered
    /// under.
    pub family: &'a str,
    /// The atom's id, so a renderer can key its own cache on it.
    pub id: &'a crate::model::InstanceId,
    /// Its metadata, straight from its side object.
    pub meta: &'a crate::model::Payload,
    /// Its fallback text: the `text` metadata key, else the family name.
    /// What the default chip shows.
    pub text: &'a str,
    /// The style of the block the atom sits in: font size, row height,
    /// indent and gaps.
    pub style: crate::view::typography::BlockStyle,
    /// What the view's **own chip** measures to: the fallback text at the
    /// chip's text size plus its padding, so a renderer can ask for
    /// "that plus a margin" without measuring text itself.
    /// [`InlineRenderer::measure`] returns it.
    pub default_width: f32,
    /// The width that was **asked for**: what [`InlineRenderer::measure`]
    /// answered, before it was rounded to a whole number of no-break
    /// spaces. At measure time — where nothing has been asked yet — it is
    /// [`Self::default_width`]. The box a renderer is given at paint
    /// time is the rounded width, not this one.
    pub requested_width: f32,
    /// Whether the selection covers the atom's one position. Always
    /// false at [`InlineRenderer::measure`] time, where there is no
    /// selection to speak of and a width must not depend on one; true at
    /// [`InlineRenderer::paint`] time when the atom is selected, so a
    /// renderer can show it. The default chip blends the selection
    /// color into itself, because the selection quad is painted *under*
    /// the text and an opaque chip would hide it.
    pub selected: bool,
    /// The typography in force, at measure time and at paint time alike:
    /// the family a renderer sets its label in is `typography.family`,
    /// read here rather than kept from when the renderer was made, so a
    /// host that changes its typography changes the label too.
    pub typography: &'a Typography,
}

/// Measures one line of text the way [`Painter::draw_label`] sets it:
/// what a renderer asks before it answers how wide or how tall it is.
///
/// Handed to [`InlineRenderer::measure`] and [`BlockRenderer::measure`]
/// by the layout, which measures with the same text system that will
/// draw. At paint time the same question is
/// [`Painter::measure_label`].
///
/// Every [`Shaper`] is one, so a test can hand a renderer the
/// monospace shaper directly.
pub trait MeasureText {
    /// The advance width of `text` set as one line in `family` at `size`
    /// pixels.
    fn label_width(&self, text: &str, family: &str, size: f32) -> f32;
}

impl<S: Shaper> MeasureText for S {
    fn label_width(&self, text: &str, family: &str, size: f32) -> f32 {
        ShaperText(self).label_width(text, family, size)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ShaperText<'a>(pub(crate) &'a dyn Shaper);

impl MeasureText for ShaperText<'_> {
    fn label_width(&self, text: &str, family: &str, size: f32) -> f32 {
        self.0
            .shape_label(text, Some(family), size, Color::TRANSPARENT)
            .width
    }
}

/// An application's drawing for one **family** of inline atoms, the
/// inline twin of [`BlockRenderer`], registered by the family's *name*
/// ([`crate::document::Feature::inline_renderer`],
/// [`DocumentLayout::set_inline_renderer`]).
///
/// # How the sentinel gets its width
///
/// An atom is one character in the text — [`crate::model::atoms::SENTINEL`],
/// U+FFFC — and the per-character x positions the whole view is built on
/// are one entry per code point. So the atom has to be *that character*
/// wide, and it is: before shaping, the layout replaces each sentinel
/// with a run of U+00A0 NO-BREAK SPACEs whose shaped width comes nearest
/// the measured one, shapes once, and maps the placeholder's glyphs back
/// onto the single sentinel position. Wrapping stays the shaper's, `xs`
/// stays one entry per code point, and hit testing, selection rectangles,
/// the caret and the accessibility tree are unchanged.
///
/// What that costs is stated where it happens
/// ([`crate::extension::layout::DocumentLayout`]): the box is a whole number of
/// no-break spaces wide, so it can be up to half one out from what
/// [`Self::measure`] asked for. A no-break space is UAX #14 **glue**, so a
/// row never ends *inside* the run and the atom always keeps its whole
/// box — but SP GL does permit a break, so a wrap does fall beside an
/// atom that follows a space, which is where it should fall. An atom
/// with no break opportunity in front of it that cannot fit the column
/// runs over the end of the row rather than being cut in half.
///
/// # Painting
///
/// The renderer paints into the box `xs[i]..xs[i + 1]` on the row the
/// sentinel is drawn on — exactly the space its placeholder took, so
/// nothing it draws moves a glyph. With no renderer registered the view
/// draws a rounded chip with the atom's fallback text in it, clipped to
/// the box.
///
/// [`crate::extension::inline::InlineNodeView`] is the general form of this
/// trait, for inline containers and atoms alike: room for a token, drawing
/// under and over the text with the node's state and geometry, what the
/// pointer is on. A renderer is a compatibility shim over it for this
/// release, to be deprecated in the next: the view measures and paints a
/// registered renderer through an inline node view that calls it, with the
/// same facts in the same box. A family with both keeps its view.
///
/// [`DocumentLayout::set_inline_renderer`]: crate::extension::layout::DocumentLayout::set_inline_renderer
pub trait InlineRenderer {
    /// The width to reserve for the atom, in document pixels. Called
    /// once per layout of the block it is in, and must be a pure
    /// function of `atom` and of what `text` measures. `text` measures
    /// a label with the text system that will draw it, so a width can
    /// come from the label rather than from a guess. The default keeps
    /// the view's own chip width.
    fn measure(&self, atom: &AtomInfo<'_>, _text: &dyn MeasureText) -> f32 {
        atom.default_width
    }

    /// Draw the atom. `bounds` is its box in **document space**: the
    /// sentinel's cell on its row, `x` the left edge of the character,
    /// `height` the row's line height, which is what the painter's own
    /// shapes take. Called once per exposed atom per frame, over the
    /// block's text. A label is measured with
    /// [`Painter::measure_label`] and set in `atom.typography`'s family.
    fn paint(&self, atom: &AtomInfo<'_>, bounds: Rect, painter: &mut dyn Painter);
}

impl std::fmt::Debug for dyn InlineRenderer + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn InlineRenderer").finish_non_exhaustive()
    }
}

/// An application's drawing for one **kind** of block, registered by the
/// block type's *name* ([`crate::document::Feature::block_renderer`],
/// [`DocumentLayout::set_block_renderer`]) — not by the enum, so a host
/// can claim a block type this crate has never heard of.
///
/// The view still shapes the block's text (hit testing, selection,
/// scrolling and the accessibility tree keep working exactly as for any
/// other block) and still paints it, unless [`paints_text`] says the
/// renderer does. What the renderer replaces is the view's own block
/// decoration: a claimed block gets no quote bar, no list marker and no
/// code panel. The text stays at the top of the box (`style.gap_before`
/// below it), so extra height asked for in [`measure`] is space below it.
///
/// [`crate::extension::node::NodeView`] is the general form of this trait, for
/// containers and blocks alike: room on every side of a node's text,
/// drawing under and over it, and a front end's live elements in it. A
/// renderer's extra height is a block node's bottom inset there, and its
/// drawing the node view's `paint`. `BlockRenderer` is kept beside it for
/// this release and is to be deprecated in the next. A block type may
/// have both: the renderer draws the block's box, the node view the frame
/// around it.
///
/// [`paints_text`]: BlockRenderer::paints_text
/// [`measure`]: BlockRenderer::measure
/// [`DocumentLayout::set_block_renderer`]: crate::extension::layout::DocumentLayout::set_block_renderer
pub trait BlockRenderer {
    /// The height to reserve for the block in document pixels, gaps
    /// included, so the layout can place the blocks after it without
    /// measuring anything else. Called once per layout of the block —
    /// on a width change, a typography change or an edit inside it — and
    /// must be a pure function of `block` and of what `text` measures,
    /// which is the text system that will draw. The default keeps the
    /// view's own height.
    ///
    /// An answer above 100,000 px is taken as 100,000 px, and a negative
    /// or NaN one as zero: the attributes it is computed from may be a
    /// peer's or a paste's, and positions below a taller block lose
    /// their precision.
    fn measure(&self, block: &BlockInfo<'_>, _text: &dyn MeasureText) -> f32 {
        block.default_height
    }

    /// Draw the block. `bounds` is its whole box in **document space**
    /// (x from the content column's left edge, `width` the column width,
    /// `height` what [`measure`](BlockRenderer::measure) returned),
    /// which is what the painter's own shapes take. Called under the
    /// text, under the selection and under every extension layer, once
    /// per exposed block per frame, inside the view's content mask. A
    /// label is measured with [`Painter::measure_label`].
    fn paint(&self, block: &BlockInfo<'_>, bounds: Rect, painter: &mut dyn Painter);

    /// Whether the view still paints the block's glyphs over the
    /// renderer's drawing. `false` means the renderer draws the text
    /// itself (or draws none): the block is shaped either way, so every
    /// geometry query and the accessibility tree are unaffected.
    fn paints_text(&self) -> bool {
        true
    }
}

impl std::fmt::Debug for dyn BlockRenderer + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn BlockRenderer").finish_non_exhaustive()
    }
}
