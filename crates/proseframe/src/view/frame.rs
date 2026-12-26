use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::engine::drawn::TextEnd;
use crate::engine::{Editor, Selection};
use crate::model::{BlockContent, InstanceId, Range};

use crate::view::a11y::A11yStats;
use crate::view::editing::EditState;
use crate::view::extension::{
    Dispatch, Effects, Extension, Frame, Handled, Host, HostInfo, InputOwner,
};
use crate::view::fit::{self, Fitted, Sizing};
use crate::view::inline::{ExposedInline, InlineHover};
use crate::view::layout::{Anchor, BlockLayout, DocumentLayout, LayoutPass, RangeRow, Rect};
use crate::view::paint::{self, merge_rects};
use crate::view::reveal::Reveal;
use crate::view::shaper::Shaper;
use crate::view::theme::{Color, Theme};

const REVEAL_ROUNDS: usize = 8;
const SCROLL_SETTLE_ROUNDS: usize = 8;
const BLOCKS_ASKED_A_FRAME: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
#[doc(hidden)]
pub struct FrameStats {
    pub frame: u64,
    pub layout: Duration,
    pub paint: Duration,
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub reflow: Duration,
    pub blocks_laid_out: usize,
    pub no_break_violations: usize,
    pub blocks_painted: usize,
    pub rows_painted: usize,
    pub a11y: Option<A11yStats>,
}

/// The column the document is laid out in, in document space: the width
/// the layout was given and the height of the element it is shown in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// The content width the layout was given: the element's width less
    /// two paddings, capped at the typography's maximum.
    pub content_width: f32,
    /// The height of the element.
    pub height: f32,
}

/// One range annotation on screen this frame: what it is and the rows it
/// covers, measured, for the extensions that draw its kind
/// ([`crate::extension::Canvas::annotations`]).
#[derive(Clone, Debug, PartialEq)]
pub struct MeasuredAnnotation {
    /// The annotation's id.
    pub id: crate::model::InstanceId,
    /// Its kind.
    pub kind: String,
    /// Its payload.
    pub payload: crate::model::Payload,
    /// The text it covers, in document positions.
    pub range: crate::model::Range,
    /// One per visual row it covers, in document order, with the row's
    /// baseline and metrics.
    pub rows: Vec<RangeRow>,
}

impl MeasuredAnnotation {
    /// The line box of every row: what a highlight fills.
    pub fn lines(&self) -> Vec<Rect> {
        self.rows.iter().map(|row| row.line).collect()
    }
}

/// The state the frame pipeline carries from one frame to the next: where
/// the document is scrolled to, how far ahead it lays out, what the last
/// column was, and the counters.
#[derive(Clone, Debug, Default)]
pub struct FrameState {
    scroll_y: f32,
    max_scroll: f32,
    opened: bool,
    opens_at: Option<Anchor>,
    overscan: f32,
    viewport: Option<Viewport>,
    frames: u64,
    last_frame_at: Option<Instant>,
    last_focused: bool,
    first_layout: Option<Duration>,
    pending_layout_all: bool,
    blocks_to_ask: bool,
    layout_all: Option<(Duration, usize)>,
    stats: FrameStats,
    inline_hover: Option<InlineHover>,
    watched_inline: Vec<Rc<ExposedInline>>,
    caret_looks: HashMap<InstanceId, CaretLooks>,
}

#[derive(Clone, Copy, Debug, Default)]
struct CaretLooks {
    outside: Option<u64>,
    inside: Option<u64>,
    reported: bool,
}

impl FrameState {
    /// Current scroll offset (document-space y at the top of the viewport,
    /// with the top padding folded in: 0 shows the top of the page). Before
    /// the first frame, the offset that frame was asked to open at, and 0
    /// when it was asked to open at a block
    /// ([`crate::adapter::front_end::View::set_scroll_anchor`]).
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    /// The largest scroll offset as of the last frame.
    pub fn max_scroll(&self) -> f32 {
        self.max_scroll
    }

    pub(crate) fn scroll_room(&self) -> (f32, f32) {
        (
            (-self.scroll_y).min(0.0),
            (self.max_scroll - self.scroll_y).max(0.0),
        )
    }

    /// Set the scroll offset, clamped to the last known range.
    ///
    /// Before the first frame there is no range yet: the offset is kept as
    /// it is (a negative one is 0), and the first frame opens there, or at
    /// the end of a document that ends before it. A frame with no width or
    /// no height keeps it for the next one. A reveal asked for before that
    /// frame ([`crate::adapter::front_end::FrontEnd::reveal_caret`]) starts
    /// from the offset and scrolls as far as it needs to.
    pub fn set_scroll_y(&mut self, y: f32) {
        let end = if self.opened {
            self.max_scroll.max(0.0)
        } else {
            f32::MAX
        };
        self.scroll_y = y.clamp(0.0, end);
        self.opens_at = None;
    }

    /// Scroll by `dy` pixels (positive scrolls down), clamped as
    /// [`FrameState::set_scroll_y`] clamps.
    pub fn scroll_by(&mut self, dy: f32) {
        match &mut self.opens_at {
            Some(anchor) => anchor.offset += dy,
            None => self.set_scroll_y(self.scroll_y + dy),
        }
    }

    pub(crate) fn scroll_anchor(&self, layout: &mut DocumentLayout) -> Anchor {
        match self.opens_at {
            Some(anchor) => anchor,
            None => layout.anchor_for(self.scroll_y),
        }
    }

    pub(crate) fn set_scroll_anchor(&mut self, anchor: Anchor, layout: &mut DocumentLayout) {
        if self.opened {
            self.set_scroll_y(layout.scroll_for(anchor));
        } else {
            self.scroll_y = 0.0;
            self.opens_at = Some(anchor);
        }
    }

    /// Blocks beyond the viewport, in pixels, that are laid out ahead.
    pub fn set_overscan(&mut self, overscan: f32) {
        self.overscan = overscan.max(0.0);
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn overscan(&self) -> f32 {
        self.overscan
    }

    /// The column of the last frame, `None` before the first one.
    pub fn viewport(&self) -> Option<Viewport> {
        self.viewport
    }

    /// Whether the view held focus as of the last frame.
    pub fn focused(&self) -> bool {
        self.last_focused
    }

    #[doc(hidden)]
    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    #[doc(hidden)]
    pub fn stats_mut(&mut self) -> &mut FrameStats {
        &mut self.stats
    }

    #[doc(hidden)]
    pub fn first_layout_time(&self) -> Option<Duration> {
        self.first_layout
    }

    #[doc(hidden)]
    pub fn request_layout_all(&mut self) {
        self.pending_layout_all = true;
    }

    #[doc(hidden)]
    pub fn layout_all_result(&self) -> Option<(Duration, usize)> {
        self.layout_all
    }

    /// What the pointer was over at its last move among the inline nodes
    /// ([`crate::extension::inline`], "State and the pointer"): what each
    /// node's [`crate::extension::inline::InlineState::hovered`] is read from.
    pub fn inline_hover(&self) -> Option<&InlineHover> {
        self.inline_hover.as_ref()
    }

    pub(crate) fn set_inline_hover(&mut self, hover: Option<InlineHover>) -> bool {
        if self.inline_hover == hover {
            return false;
        }
        self.inline_hover = hover;
        true
    }

    fn open(
        &mut self,
        layout: &mut DocumentLayout,
        height: f32,
        lay_out_at: impl Fn(&mut DocumentLayout, f32) -> LayoutPass,
    ) -> LayoutPass {
        let offset = std::mem::take(&mut self.scroll_y);
        let anchor = self.opens_at;
        let wanted_in = |layout: &mut DocumentLayout| match anchor {
            Some(anchor) => layout.scroll_for(anchor).max(0.0),
            None => offset,
        };
        if anchor.is_some() {
            self.max_scroll = furthest_scroll(layout, height);
            self.scroll_y = wanted_in(layout).min(self.max_scroll);
        }
        let mut pass = LayoutPass::default();
        for _ in 0..SCROLL_SETTLE_ROUNDS {
            let laid_at = self.scroll_y;
            pass.count(&lay_out_at(layout, laid_at));
            self.max_scroll = furthest_scroll(layout, height);
            let wanted = wanted_in(layout);
            self.scroll_y = wanted.min(self.max_scroll);
            if wanted <= self.max_scroll || (self.scroll_y - laid_at).abs() < 0.01 {
                break;
            }
        }
        pass
    }

    fn observe_caret_looks(&mut self, layout: &mut DocumentLayout) {
        for node in std::mem::take(&mut self.watched_inline) {
            let Some(digest) = node.digest.get() else {
                continue;
            };
            if node.reached.get() {
                continue;
            }
            let looks = self.caret_looks.entry(node.id.clone()).or_default();
            if looks.reported {
                continue;
            }
            if node.state.caret_inside {
                looks.inside = Some(digest);
            } else {
                looks.outside = Some(digest);
            }
            if looks.inside.is_some() && looks.inside == looks.outside {
                looks.reported = true;
                layout.report_unseen_caret_look(node.block, &node.id);
            }
        }
    }
}

fn furthest_scroll(layout: &mut DocumentLayout, height: f32) -> f32 {
    (layout.total_height() + 2.0 * layout.typography().padding - height).max(0.0)
}

/// The parts of a view one frame borrows. They are separate fields
/// because [`prepare`] holds several of them mutably at once.
#[cfg_attr(
    not(feature = "internals"),
    allow(
        unreachable_pub,
        reason = "the internals feature reaches it as extension::frame::Inputs"
    )
)]
#[derive(Debug)]
pub struct Inputs<'a> {
    /// The engine.
    pub editor: &'a mut Editor,
    /// The layout cache.
    pub layout: &'a mut DocumentLayout,
    /// The interaction state (the caret rectangle and a column resize in
    /// progress are read from it).
    pub edit: &'a mut EditState,
    /// The extensions, in the order they were added.
    pub extensions: &'a mut [Box<dyn Extension>],
    /// What the next frame scrolls into view.
    pub reveal: &'a mut Reveal,
    /// The text system.
    pub shaper: &'a dyn Shaper,
}

/// What the view is this frame, beside the state it carries between them.
#[cfg_attr(
    not(feature = "internals"),
    allow(
        unreachable_pub,
        reason = "the internals feature reaches it as extension::frame::Conditions"
    )
)]
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Conditions {
    /// The element's size, in pixels.
    pub size: (f32, f32),
    /// The colors in effect. They are baked into the shaped runs, so the
    /// layout drops every layout when they change.
    pub theme: Theme,
    /// Device pixels per logical pixel: the window's scale factor, the
    /// display's backing scale, `pixels_per_point`.
    pub scale: f32,
    /// Who handles the input the extensions pass on.
    pub input: InputOwner,
    /// Whether the view holds keyboard focus.
    pub focused: bool,
    /// The platform asks for reduced motion. The view only carries the flag;
    /// an extension that animates reads
    /// [`Host::reduced_motion`](crate::extension::Host::reduced_motion) and
    /// skips its transitions.
    pub reduced_motion: bool,
    /// Whether typing, the caret and the selection are live — false
    /// while the extensions own input or the view is not editable, where
    /// the engine's selection may be set but none of it is drawn.
    pub accepts_input: bool,
    /// How the view takes its height ([`crate::view::fit`]).
    pub sizing: Sizing,
}

impl Conditions {
    /// A frame of `size` pixels in the light theme at scale 1, focused,
    /// with the view owning input and accepting it and motion not reduced.
    #[cfg(feature = "internals")]
    pub fn new(size: (f32, f32)) -> Conditions {
        Conditions {
            size,
            theme: Theme::light(),
            scale: 1.0,
            input: InputOwner::View,
            focused: true,
            reduced_motion: false,
            accepts_input: true,
            sizing: Sizing::Fill,
        }
    }
}

/// One frame's results, all in document space.
#[non_exhaustive]
#[derive(Debug)]
pub struct Prepared {
    /// The exposed blocks: index, document-space origin, layout. In paint
    /// order, and what [`Prepared::steps`]'s `exposed` indices name.
    ///
    /// [`Prepared::steps`]: Prepared#structfield.steps
    pub blocks: Vec<(usize, (f32, f32), Rc<BlockLayout>)>,
    /// Everything the view draws that is not a block's box or a hook: the
    /// selection, a cell selection's hull, the tables, the composition
    /// underlines, the caret and the selected atoms.
    pub decorations: paint::Decorations,
    /// The whole frame as one ordered list ([`crate::adapter::front_end::paint::steps`]).
    pub steps: Vec<paint::Step>,
    /// The range annotations on screen of every kind an extension draws,
    /// in document order, measured. Empty unless some kind is drawn.
    pub annotations: Vec<MeasuredAnnotation>,
    /// The nodes on screen that a view is registered for
    /// ([`crate::extension::node`]), in document order, a node before the nodes
    /// inside it: each with its frame, its text frame, its insets, its
    /// first and last rows, and whether it is selected as a node.
    pub nodes: Vec<crate::view::node::ExposedNode>,
    /// The inline nodes on screen that a view is registered for
    /// ([`crate::extension::inline`]), in block order and in each block outer
    /// nodes first: each read freshly from the document, with its state
    /// and geometry this frame.
    pub inline: Vec<Rc<ExposedInline>>,
    /// The gaps the presentation opens ([`crate::view::presentation`]),
    /// as placed this frame: each one's index in the presentation's gaps
    /// and its frame in document space
    /// ([`crate::extension::layout::DocumentLayout::gap_frames`]).
    pub gaps: Vec<(usize, Rect)>,
    /// The placeholders on screen ([`crate::engine::hidden::Placeholder`]):
    /// the room the layout held in place of hidden text, for an extension
    /// to paint and take clicks on. Empty unless something hidden asked
    /// for one.
    pub placeholders: Vec<crate::view::layout::PlaceholderBox>,
    /// The frame as an extension saw it, with the scroll and the viewport
    /// as they ended up after the reveal.
    pub frame: Frame,
    /// What the extensions asked for during `focus_changed` and
    /// `prepaint`, merged. The adapter applies them.
    pub effects: Effects,
    /// The column this frame fixed.
    pub viewport: Viewport,
    /// Whether the content has stopped moving: the scroll this frame
    /// ended on is the one it started from, and no reveal forced the
    /// visible region to be laid out again.
    pub scroll_settled: bool,
    /// The height the view takes fitted to its content
    /// ([`crate::adapter::front_end::FrontEnd::set_sizing`]), measured this
    /// frame with every block laid out; `None` for a view that fills its
    /// host.
    pub fitted: Option<Fitted>,
    /// What the host's scroller should bring into view, in the **view's**
    /// coordinates (`(0, 0)` its top-left corner, unscrolled by anything
    /// around it): the caret or a revealed range
    /// ([`crate::extension::Host::reveal_range`]), grown by the
    /// reveal margin, after the view's own scroll.
    pub host_reveal: Option<Rect>,
    /// While text moves after a change of what is hidden
    /// ([`crate::view::reflow`]): the motion at this frame, which the
    /// front end paints with [`crate::adapter::front_end::reflow::paint`] instead of
    /// [`Prepared::steps`] (which are the page the motion ends on).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub reflow: Option<crate::view::reflow::ReflowFrame>,
}

pub(crate) fn host_info(
    state: &FrameState,
    padding: f32,
    input: InputOwner,
    theme: Theme,
    (reduced_motion, accepts_input): (bool, bool),
) -> HostInfo {
    HostInfo {
        input,
        theme,
        reduced_motion,
        focused: state.last_focused,
        scroll_y: state.scroll_y,
        viewport: state
            .viewport
            .map(|v| Rect::new(0.0, state.scroll_y - padding, v.content_width, v.height)),
        accepts_input,
        inline_hover: state.inline_hover.clone(),
    }
}

pub(crate) fn deliver(
    extensions: &mut [Box<dyn Extension>],
    editor: &mut Editor,
    layout: &mut DocumentLayout,
    shaper: &dyn Shaper,
    reveal: &mut Reveal,
    info: HostInfo,
    mut f: impl FnMut(&mut dyn Extension, &mut Host<'_>) -> Handled,
) -> Dispatch {
    let mut effects = Effects::default();
    let mut handled = Handled::Pass;
    for ext in extensions.iter_mut() {
        let mut host = Host::new(editor, layout, shaper, info.clone());
        let verdict = f(ext.as_mut(), &mut host);
        let mut asked = host.into_effects();
        if let Some(crate::view::extension::GestureChange::Begin { owner, .. }) = &mut asked.gesture
            && owner.is_none()
        {
            *owner = Some((ext.as_ref() as &dyn std::any::Any).type_id());
        }
        effects.merge(asked);
        if verdict == Handled::Consumed {
            handled = Handled::Consumed;
            break;
        }
    }
    if let Some(range) = effects.reveal {
        reveal.range(range);
    }
    Dispatch { handled, effects }
}

/// One frame, from the scroll anchor to the list of things to draw.
#[cfg(feature = "internals")]
pub fn prepare(state: &mut FrameState, inputs: Inputs<'_>, conditions: Conditions) -> Prepared {
    prepare_on(state, inputs, conditions, Instant::now)
}

pub(crate) fn prepare_on(
    state: &mut FrameState,
    inputs: Inputs<'_>,
    conditions: Conditions,
    now: impl FnOnce() -> Instant,
) -> Prepared {
    let Inputs {
        editor,
        layout,
        edit,
        extensions,
        reveal,
        shaper,
    } = inputs;
    let Conditions {
        size: (width, height),
        theme,
        scale,
        input,
        focused,
        reduced_motion,
        accepts_input,
        sizing,
    } = conditions;

    let width = if width >= 0.0 { width } else { 0.0 };
    let height = if height >= 0.0 { height } else { 0.0 };

    let started = Instant::now();
    let content_width = fit::settle(
        editor,
        layout,
        shaper,
        fit::Settings {
            width,
            theme,
            scale,
        },
    );
    let padding = layout.typography().padding;

    let overscan = state.overscan;
    let viewport_at = move |y: f32| (y - padding)..(y - padding + height);
    let lay_out_at = |layout: &mut DocumentLayout, doc: &crate::model::Document, y: f32| {
        layout.layout_visible(doc, viewport_at(y), overscan, shaper)
    };
    let has_room = width > 0.0 && height > 0.0;
    let kept = (!state.opened && !has_room).then(|| std::mem::take(&mut state.scroll_y));
    let mut opening = LayoutPass::default();
    if !state.opened && has_room && (state.scroll_y > 0.0 || state.opens_at.is_some()) {
        if accepts_input {
            edit.caret_rect(editor, layout, shaper);
        }
        let doc = editor.document();
        opening = state.open(layout, height, |layout, y| lay_out_at(layout, doc, y));
    }

    let scroll_before = state.scroll_y;
    let anchor = layout.anchor_for(state.scroll_y);
    let doc = editor.document();
    if state.blocks_to_ask {
        layout.ask_more(doc, BLOCKS_ASKED_A_FRAME);
    }
    let viewport = viewport_at(state.scroll_y);
    let mut pass = lay_out_at(layout, doc, state.scroll_y);
    pass.count(&opening);
    if state.pending_layout_all {
        state.pending_layout_all = false;
        layout.invalidate_all();
        let t = Instant::now();
        let n = layout.layout_all(doc, shaper);
        state.layout_all = Some((t.elapsed(), n));
    }

    let now = now();
    let dt = state
        .last_frame_at
        .map(|t| now.saturating_duration_since(t))
        .unwrap_or(Duration::ZERO);
    state.last_frame_at = Some(now);
    let frame = Frame {
        frame: state.frames + 1,
        dt,
        input,
        theme,
        reduced_motion,
        focused,
        scroll_y: state.scroll_y,
        viewport: Rect::new(0.0, viewport.start, content_width, height),
    };
    let mut effects = Effects::default();
    let invalidations = layout.invalidations();
    if !extensions.is_empty() {
        let info = |state: &FrameState| {
            host_info(
                state,
                padding,
                input,
                theme,
                (reduced_motion, accepts_input),
            )
        };
        if focused != state.last_focused {
            state.last_focused = focused;
            let dispatch = deliver(
                extensions,
                editor,
                layout,
                shaper,
                reveal,
                info(state),
                |ext, host| {
                    ext.focus_changed(focused, host);
                    Handled::Pass
                },
            );
            effects.merge(dispatch.effects);
        }
        let dispatch = deliver(
            extensions,
            editor,
            layout,
            shaper,
            reveal,
            info(state),
            |ext, host| {
                ext.prepaint(&frame, host);
                Handled::Pass
            },
        );
        effects.merge(dispatch.effects);
    } else {
        state.last_focused = focused;
    }
    if layout.invalidations() != invalidations {
        let again = lay_out_at(layout, editor.document(), frame.scroll_y);
        pass.count(&again);
    }

    let caret_rect = accepts_input.then(|| edit.caret_rect(editor, layout, shaper));

    let mut fitted_laid_out = 0;
    let mut clamp = None;
    let fitted = sizing.fit().map(|fit| {
        let column = fit::Column {
            width,
            content_width,
        };
        let fit = fit::fitted(editor, layout, shaper, fit, column);
        fitted_laid_out = fit.laid_out;
        clamp = fit.cut;
        fit.fitted
    });
    state.scroll_y = layout.scroll_for(anchor);
    let total = match fitted {
        Some(fitted) => fitted.shown_height() - 2.0 * padding,
        None => layout.total_height(),
    };
    state.max_scroll = (total + 2.0 * padding - height).max(0.0);
    state.scroll_y = state.scroll_y.clamp(0.0, state.max_scroll);
    if fitted.is_none() {
        let mut laid_at = scroll_before;
        for _ in 0..SCROLL_SETTLE_ROUNDS {
            if (state.scroll_y - laid_at).abs() < 0.01 {
                break;
            }
            laid_at = state.scroll_y;
            let again = lay_out_at(layout, editor.document(), laid_at);
            pass.count(&again);
            if again.blocks_laid_out == 0 {
                break;
            }
            state.max_scroll = furthest_scroll(layout, height);
            state.scroll_y = layout.scroll_for(anchor).clamp(0.0, state.max_scroll);
        }
    }

    let caret_rect = caret_rect.map(|_| edit.caret_rect(editor, layout, shaper));
    let scroll = crate::view::reveal::Scroll {
        y: state.scroll_y,
        max: state.max_scroll,
        padding,
        height,
    };
    let revealed = reveal.apply(editor, layout, shaper, caret_rect, scroll);
    let scroll_settled = !revealed.relayout
        && (state.scroll_y - revealed.scroll_y).abs() < 0.01
        && (revealed.scroll_y - scroll_before).abs() < 0.01;
    state.scroll_y = revealed.scroll_y;
    state.opened |= has_room || revealed.target.is_some();
    if state.opened {
        state.opens_at = None;
    }
    let host_reveal = fitted
        .and(revealed.target)
        .map(|r| r.translated((width - content_width) / 2.0, padding - state.scroll_y));
    if revealed.relayout {
        lay_out_at(layout, editor.document(), state.scroll_y);
        if fitted.is_none() {
            for _ in 0..REVEAL_ROUNDS {
                state.max_scroll = furthest_scroll(layout, height);
                let caret = caret_rect.map(|_| edit.caret_rect(editor, layout, shaper));
                let scroll = crate::view::reveal::Scroll {
                    y: state.scroll_y,
                    max: state.max_scroll,
                    padding,
                    height,
                };
                let Some(y) = reveal.settle(editor, layout, shaper, caret, scroll) else {
                    break;
                };
                state.scroll_y = y;
                lay_out_at(layout, editor.document(), y);
            }
        }
    }

    let column = Viewport {
        content_width,
        height,
    };
    state.viewport = Some(column);
    let visible = (state.scroll_y - padding - state.overscan)
        ..(state.scroll_y - padding + height + state.overscan);
    if layout.ask_in_band(editor.document(), visible.clone()) {
        lay_out_at(layout, editor.document(), state.scroll_y);
    }
    let blocks: Vec<(usize, (f32, f32), Rc<BlockLayout>)> = layout
        .laid_out_places_in(visible.clone())
        .into_iter()
        .map(|(i, place, layout)| (i, (place.x, place.y), layout))
        .collect();

    let mut nodes = layout.nodes_in(visible.clone());

    let selection = editor.selection();
    let mut selected_atoms: Vec<(usize, usize)> = Vec::new();
    let mut node_selection: Option<Rect> = None;
    let mut node_selection_tint: Option<Color> = None;
    let mut selection_rects: Vec<Rect> = Vec::new();
    let mut selection_tints: Vec<(usize, Color)> = Vec::new();
    let mut caret: Option<Rect> = None;
    let mut gap_cursor: Option<Rect> = None;
    let mut composition: Vec<Rect> = Vec::new();
    let block_box = |index: usize| {
        blocks
            .iter()
            .find(|(i, _, _)| *i == index)
            .map(|(_, (bx, by), l)| Rect::new(*bx, *by, l.width, l.height))
    };
    if input == InputOwner::View {
        match &selection {
            Selection::Text { .. } if selection.is_collapsed() => {
                let head_block = editor.document().block_at(selection.head()).index;
                if accepts_input && !layout.is_collapsed(head_block) {
                    let rect = edit.caret_rect(editor, layout, shaper);
                    let width = layout.typography().caret.width;
                    caret = Some(Rect::new(rect.x - width * 0.5, rect.y, width, rect.height));
                }
            }
            Selection::Text { .. } | Selection::All { .. } => {
                let range = selection.range();
                let ends = match &selection {
                    Selection::Text { .. } => editor.selection_ends(),
                    _ => (TextEnd::at(range.start), TextEnd::at(range.end)),
                };
                let tints = SelectionTints::of(&nodes, layout.typography());
                tints.range_rects(
                    editor,
                    layout,
                    &blocks,
                    ends,
                    shaper,
                    &mut selection_rects,
                    &mut selection_tints,
                );
                for (index, _, block_layout) in &blocks {
                    let Some(block) = editor.document().block(*index) else {
                        continue;
                    };
                    let text_start = block.range.start + 1;
                    for atom in &block_layout.atoms {
                        if range.contains(text_start + block_layout.block_offset(atom.offset).0) {
                            selected_atoms.push((*index, atom.offset));
                        }
                    }
                    if range.contains(block.range.start)
                        && editor
                            .document()
                            .schema()
                            .block(&block.block.type_name)
                            .is_some_and(|spec| spec.content == BlockContent::Atom)
                        && !block_layout.hiding.whole
                        && let Some(rect) = block_box(*index)
                    {
                        tints.push(
                            *index..*index + 1,
                            rect,
                            &mut selection_rects,
                            &mut selection_tints,
                        );
                    }
                    if block_layout
                        .hiding
                        .band
                        .as_ref()
                        .is_some_and(|band| !band.draws_own_selection)
                        && let Some(run) = editor.hidden().span_at(block.range.start)
                        && range.start <= run.start.max(1)
                        && run.end <= range.end
                        && let Some(rect) = block_box(*index)
                    {
                        tints.push(
                            *index..*index + 1,
                            rect,
                            &mut selection_rects,
                            &mut selection_tints,
                        );
                    }
                }
            }
            Selection::Node { pos, level, end } => {
                if let Some(run) = editor.node_selection_blocks() {
                    node_selection =
                        crate::view::reveal::union_rect(run.clone().filter_map(block_box));
                    for node in &mut nodes {
                        node.selected |= match (&node.entry, level) {
                            (None, None) => node.blocks.start == run.start,
                            (Some(_), Some(level)) => node.level == *level && node.blocks == run,
                            _ => false,
                        };
                    }
                    let typography = layout.typography();
                    if nodes.iter().any(|node| {
                        node.selected && node.view.draws_selection(&node.info(typography))
                    }) {
                        node_selection = None;
                    }
                    node_selection_tint = SelectionTints::of(&nodes, typography).color(run.clone());
                } else {
                    let range = Range::new(*pos, *end);
                    SelectionTints::of(&nodes, layout.typography()).range_rects(
                        editor,
                        layout,
                        &blocks,
                        (TextEnd::at(range.start), TextEnd::at(range.end)),
                        shaper,
                        &mut selection_rects,
                        &mut selection_tints,
                    );
                    let block = editor.document().block_at(*pos);
                    let offset = *pos - (block.range.start + 1);
                    if editor.document().is_atom_at(*pos)
                        && let Some((_, _, laid)) =
                            blocks.iter().find(|(i, _, _)| *i == block.index)
                    {
                        selected_atoms.push((block.index, laid.laid_char(offset)));
                    }
                }
            }
            Selection::Cells(_) => {}
            Selection::Gap { .. } => {
                if accepts_input {
                    gap_cursor = edit.gap_cursor_rect(editor, layout);
                }
            }
        }
        if let Some(range) = editor.composition_range() {
            let (a, b) = (range.start.min(range.end), range.start.max(range.end));
            let ends = (TextEnd::new(a, usize::MAX), TextEnd::at(b));
            let rects = exposed_rects(editor, layout, &blocks, ends, shaper);
            let line = layout.typography().composition;
            composition = merge_rects(rects)
                .into_iter()
                .map(|r| Rect::new(r.x, r.bottom() - line.rise, r.width, line.thickness))
                .collect();
        }
    }

    let mut tables: Vec<paint::Table> = Vec::new();
    let mut faded_tables: Vec<(usize, f32)> = Vec::new();
    let mut cell_selection: Option<Rect> = None;
    if !layout.tables().is_empty() {
        let top = state.scroll_y - padding - state.overscan;
        let bottom = state.scroll_y - padding + height + state.overscan;
        let resizing = edit.resize().map(|r| (r.table.clone(), r.column));
        let selected = editor.cell_selection().cloned();
        let collapsed: Vec<bool> = (0..layout.tables().len())
            .map(|t| layout.table_is_collapsed(t))
            .collect();
        let opacities: Vec<f32> = (0..layout.tables().len())
            .map(|t| {
                let first = layout.tables()[t].first_block();
                first.map_or(1.0, |first| layout.block_opacity(first))
            })
            .collect();
        for (t, table) in layout.tables().iter().enumerate() {
            if table.hidden || collapsed[t] || table.y + table.height() < top || table.y >= bottom {
                continue;
            }
            let painting = table.painting();
            if let Some(cells) = &selected
                && cells.table == table.id
                && let Some(rect) = cells.rect(&table.map)
                && let Some(bounds) = table.rect_bounds(rect)
            {
                cell_selection = Some(bounds);
            }
            if opacities[t] < 1.0 {
                faded_tables.push((tables.len(), opacities[t]));
            }
            tables.push(paint::Table {
                frame: painting.frame,
                headers: painting.headers,
                rules: painting.rules,
                resize_handle: resizing
                    .as_ref()
                    .filter(|(id, _)| *id == table.id)
                    .and_then(|(_, col)| table.column_edge_bounds(*col)),
            });
        }
    }

    let mut annotations: Vec<MeasuredAnnotation> = Vec::new();
    if layout.has_drawn_annotations()
        && let Some(exposed) = exposed_positions(editor, &blocks)
    {
        for annotated in layout.annotations(editor.document()).iter() {
            let Some(range) = annotated.range else {
                continue;
            };
            if range.intersection(exposed).is_none() || !layout.draws_annotations(annotated.kind())
            {
                continue;
            }
            let rows = layout.laid_out_range_rows(editor.document(), range, shaper);
            if rows.is_empty() {
                continue;
            }
            annotations.push(MeasuredAnnotation {
                id: annotated.id.clone(),
                kind: annotated.annotation.kind.clone(),
                payload: annotated.annotation.payload.clone(),
                range,
                rows,
            });
        }
    }

    let strokes = annotation_strokes(editor.document(), layout, &annotations, (&blocks, shaper));
    let shadows = annotation_shadows(editor.document(), layout, &annotations, &blocks);
    state.observe_caret_looks(layout);
    let inline = crate::view::inline::exposed(
        editor.document(),
        layout,
        &blocks,
        &crate::view::inline::StateInputs {
            selection: &selection,
            selection_drawn: input == InputOwner::View,
            caret_drawn: caret.is_some(),
            focused,
            hover: state.inline_hover.as_ref(),
        },
    );
    state.watched_inline = inline.iter().filter(|node| node.watched).cloned().collect();

    let decorations = paint::Decorations {
        strokes,
        shadows,
        selection: selection_rects,
        selection_tints,
        node_selection,
        node_selection_tint,
        cell_selection,
        tables,
        composition,
        caret,
        gap_cursor,
        selected_atoms,
        nodes: painted_nodes(&nodes),
        faded: blocks
            .iter()
            .map(|(index, _, _)| (*index, layout.block_opacity(*index)))
            .filter(|(_, opacity)| *opacity < 1.0)
            .collect(),
        faded_nodes: nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.opacity < 1.0)
            .map(|(index, node)| (index, node.opacity))
            .collect(),
        faded_tables,
        clamp,
    };
    let exposed_blocks: Vec<paint::ExposedBlock<'_>> = blocks
        .iter()
        .map(|(index, origin, block_layout)| paint::ExposedBlock {
            index: *index,
            origin: *origin,
            layout: block_layout.as_ref(),
        })
        .collect();
    let steps = paint::steps_with_inline(
        (0, &exposed_blocks),
        &decorations,
        &inline,
        &theme,
        layout.typography(),
    );
    drop(exposed_blocks);
    let placeholders = layout.placeholders_in(visible_y(state, padding, height));
    let gaps = layout.gap_frames();

    state.blocks_to_ask = layout.has_blocks_to_ask();
    effects.animate |= state.blocks_to_ask;
    state.frames += 1;
    if let Some(kept) = kept.filter(|_| !state.opened) {
        state.scroll_y = kept;
    }
    let layout_time = started.elapsed();
    if state.first_layout.is_none() {
        state.first_layout = Some(layout_time);
    }
    state.stats = FrameStats {
        frame: state.frames,
        layout: layout_time,
        paint: Duration::ZERO,
        #[cfg(feature = "reflow")]
        reflow: Duration::ZERO,
        blocks_laid_out: pass.blocks_laid_out + fitted_laid_out,
        no_break_violations: pass.no_break_violations,
        blocks_painted: blocks.len(),
        rows_painted: blocks.iter().map(|(_, _, l)| l.rows()).sum(),
        a11y: None,
    };
    Prepared {
        blocks,
        decorations,
        steps,
        annotations,
        nodes,
        inline,
        gaps,
        placeholders,
        frame: Frame {
            scroll_y: state.scroll_y,
            viewport: Rect::new(0.0, state.scroll_y - padding, content_width, height),
            ..frame
        },
        effects,
        viewport: column,
        scroll_settled,
        fitted,
        host_reveal,
        #[cfg(feature = "reflow")]
        reflow: None,
    }
}

pub(crate) fn painted_nodes(nodes: &[crate::view::node::ExposedNode]) -> Vec<(usize, Rect)> {
    nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| !crate::view::node::is_quote(node.view.as_ref()))
        .map(|(index, node)| (index, node.frame))
        .collect()
}

fn visible_y(state: &FrameState, padding: f32, height: f32) -> std::ops::Range<f32> {
    (state.scroll_y - padding - state.overscan)
        ..(state.scroll_y - padding + height + state.overscan)
}

fn exposed_rects(
    editor: &Editor,
    layout: &mut DocumentLayout,
    blocks: &[(usize, (f32, f32), Rc<BlockLayout>)],
    (from, to): (TextEnd, TextEnd),
    shaper: &dyn Shaper,
) -> Vec<Rect> {
    let Some(exposed) = exposed_positions(editor, blocks) else {
        return Vec::new();
    };
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    let from = if from.pos < exposed.start {
        TextEnd::at(exposed.start)
    } else {
        from
    };
    let to = if to.pos > exposed.end {
        TextEnd::new(exposed.end, usize::MAX)
    } else {
        to
    };
    if from >= to {
        return Vec::new();
    }
    layout.laid_out_rects_for_ends(editor.document(), from, to, shaper)
}

struct SelectionTints(Vec<(std::ops::Range<usize>, Color)>);

impl SelectionTints {
    fn of(
        nodes: &[crate::view::node::ExposedNode],
        typography: &crate::view::typography::Typography,
    ) -> SelectionTints {
        SelectionTints(
            nodes
                .iter()
                .filter_map(|node| {
                    let color = node.view.selection_color(&node.info(typography))?;
                    Some((node.blocks.clone(), color))
                })
                .collect(),
        )
    }

    fn color(&self, run: std::ops::Range<usize>) -> Option<Color> {
        self.0
            .iter()
            .rev()
            .find(|(blocks, _)| blocks.start <= run.start && run.end <= blocks.end)
            .map(|(_, color)| *color)
    }

    fn push(
        &self,
        run: std::ops::Range<usize>,
        rect: Rect,
        rects: &mut Vec<Rect>,
        tints: &mut Vec<(usize, Color)>,
    ) {
        if let Some(color) = self.color(run) {
            tints.push((rects.len(), color));
        }
        rects.push(rect);
    }

    #[allow(clippy::too_many_arguments)]
    fn range_rects(
        &self,
        editor: &Editor,
        layout: &mut DocumentLayout,
        blocks: &[(usize, (f32, f32), Rc<BlockLayout>)],
        ends: (TextEnd, TextEnd),
        shaper: &dyn Shaper,
        rects: &mut Vec<Rect>,
        tints: &mut Vec<(usize, Color)>,
    ) {
        if self.0.is_empty() {
            rects.extend(merge_rects(exposed_rects(
                editor, layout, blocks, ends, shaper,
            )));
            return;
        }
        let doc = editor.document();
        let (first_end, last_end) = if ends.0 <= ends.1 {
            ends
        } else {
            (ends.1, ends.0)
        };
        let (from, to) = (first_end.pos, last_end.pos);
        let mut cuts = vec![from, to];
        for (run, _) in &self.0 {
            let (Some(first), Some(last)) = (doc.block(run.start), doc.block(run.end - 1)) else {
                continue;
            };
            for at in [first.range.start + 1, last.range.end + 1] {
                if from < at && at < to {
                    cuts.push(at);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let last_pair = cuts.len().saturating_sub(2);
        for (k, pair) in cuts.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let ending_at = |pos: usize| {
                let block = doc.block_at(pos);
                if pos > 0 && pos == block.range.start {
                    block.index.saturating_sub(1)
                } else {
                    block.index
                }
            };
            let first = ending_at(a);
            let last = ending_at(b.saturating_sub(1)).max(first);
            let color = self.color(first..last + 1);
            let a = if k == 0 { first_end } else { TextEnd::at(a) };
            let b = if k == last_pair {
                last_end
            } else {
                TextEnd::at(b)
            };
            for rect in merge_rects(exposed_rects(editor, layout, blocks, (a, b), shaper)) {
                if let Some(color) = color {
                    tints.push((rects.len(), color));
                }
                rects.push(rect);
            }
        }
    }
}

fn exposed_positions(
    editor: &Editor,
    blocks: &[(usize, (f32, f32), Rc<BlockLayout>)],
) -> Option<crate::model::Range> {
    let doc = editor.document();
    let mut lo = usize::MAX;
    let mut hi = 0usize;
    for (index, _, _) in blocks {
        lo = lo.min(*index);
        hi = hi.max(*index);
    }
    let first = doc.block(lo)?;
    let last = doc.block(hi)?;
    Some(crate::model::Range::new(first.range.start, last.range.end))
}

type ExposedLayouts = [(usize, (f32, f32), Rc<BlockLayout>)];

fn annotation_shadows(
    doc: &crate::model::Document,
    layout: &DocumentLayout,
    annotations: &[MeasuredAnnotation],
    blocks: &ExposedLayouts,
) -> Vec<(usize, paint::TextShadow)> {
    let mut out = Vec::new();
    for annotation in annotations {
        let Some(look) = layout.annotation_look(&annotation.kind) else {
            continue;
        };
        let inked = crate::view::look::Inked::of_annotation(
            layout.theme(),
            doc,
            &annotation.id,
            &annotation.payload,
        );
        if !look.shows(&inked) {
            continue;
        }
        let Some(shadow) = look.shadow(&inked) else {
            continue;
        };
        for (index, _, block) in blocks {
            let Some(text) = doc.block(*index).map(|b| b.text_range()) else {
                continue;
            };
            let Some(covered) = annotation.range.intersection(text) else {
                continue;
            };
            let start = block.layout_offset(covered.start - text.start, 0);
            let end = block.layout_offset(covered.end - text.start, 0);
            out.push((
                *index,
                paint::TextShadow {
                    bytes: crate::view::layout::char_bytes(&block.text, start..end),
                    offset: shadow.offset,
                    blur: shadow.blur,
                    color: shadow.color,
                },
            ));
        }
    }
    out
}

fn annotation_strokes(
    doc: &crate::model::Document,
    layout: &DocumentLayout,
    annotations: &[MeasuredAnnotation],
    (blocks, shaper): (&ExposedLayouts, &dyn Shaper),
) -> Vec<(usize, crate::view::look::Stroke)> {
    let skip = layout.crossings(shaper);
    let gaps = |row: &RangeRow, band: (f32, f32), span: (f32, f32), gap: f32| {
        let Some(skip) = skip else {
            return Vec::new();
        };
        blocks
            .iter()
            .find(|(index, _, _)| *index == row.row.block)
            .map_or_else(Vec::new, |(_, origin, block)| {
                skip.gaps(block, *origin, row.row.row, band, span, gap)
            })
    };
    let mut out = Vec::new();
    let mut cover = crate::view::look::WashCover::default();
    for annotation in annotations {
        let Some(look) = layout.annotation_look(&annotation.kind) else {
            continue;
        };
        let inked = crate::view::look::Inked::of_annotation(
            layout.theme(),
            doc,
            &annotation.id,
            &annotation.payload,
        );
        if !look.shows(&inked) {
            continue;
        }
        for row in &annotation.rows {
            let mut strokes = Vec::new();
            look.strokes(
                std::slice::from_ref(row),
                &inked,
                (layout.typography(), &gaps),
                &mut strokes,
            );
            if look.merges_washes() {
                let mut kept = Vec::with_capacity(strokes.len());
                for stroke in strokes {
                    cover.clip(&annotation.kind, stroke, &mut kept);
                }
                strokes = kept;
            }
            out.extend(strokes.into_iter().map(|stroke| (row.row.block, stroke)));
        }
    }
    out
}
