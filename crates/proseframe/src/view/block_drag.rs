//! Notion-style block drag: a handle beside the block under the pointer,
//! the block lifted and carried, the page making room where it will land,
//! and Cmd/Ctrl-Shift-↑/↓ to move it by keyboard. Opt-in: nothing of it
//! runs until a host installs [`BlockDrag`].
//!
//! # What is whose
//!
//! As every node drag in this crate, the look is the host's
//! (`docs/tickets/proseframe-node-views.md`, "Drag presentation belongs to
//! the host"). This module is the behavior, the same on every front end:
//!
//! - **Which block a handle is for.** The pointer's block's node: a block
//!   at the top level, a container whole (a quote, a table, a host's
//!   container), and a list item at any depth with what is nested under it
//!   (`handle_node_at`). Over a block of a multi-block selection the
//!   handle carries the whole selection.
//!   [`BlockDragRules::handles`] lets a host leave a node without one (a
//!   node that has a grip of its own).
//! - **Where the handle is.** In the gutter just left of the node: its
//!   right edge [`BlockDragTuning::handle_gap_px`] left of the node's own
//!   left edge (a list item's marker included), centered on its first line
//!   ([`Hover::handle`], document space).
//! - **The gesture.** A press on the handle begins a gesture
//!   ([`Host::begin_gesture`]); past [`BlockDragTuning::threshold_px`] the
//!   run is lifted: collapsed where it stood, with room its size open
//!   there, so nothing moves. Each move asks for the place under the run's
//!   left edge ([`Host::boundary_at`], so moving right nests it into a
//!   quote or a list item, moving left takes it out) and opens room there,
//!   one gap per node ([`GapHeight::Node`]): the blocks move aside to show
//!   the landing. No line. A place the run may not go
//!   (the move is refused, or [`BlockDragRules::allows`] says no)
//!   shows the page as it was: the room goes back home, and a release
//!   there sends it home. A press with no drag selects the run.
//! - **Release.** The run settles onto its landing ([`Settling`]), then a
//!   front end commits ([`BlockDragState::finish`]): one
//!   [`Command::MoveNodes`] and the presentation cleared in the same
//!   update, so nothing visible changes (the landing is exact,
//!   [`crate::view::presentation`]). Escape or a release off the page
//!   flies it home. One undo step.
//! - **Keyboard.** [`BlockDragTuning`]'s keys move the selection's run one
//!   step: the run is presented at
//!   its new place at once, the blocks it passes slide on the reflow
//!   motion, and its image travels there on the same curve and time
//!   ([`BlockDragTuning::rearrange_ms`]). A text selection keeps its place
//!   in the moved text.
//! - **Reduced motion** ([`Host::reduced_motion`]): every step is instant.
//! - **Screen readers.** A lifted node is collapsed, not moved: it is read
//!   where it stood until the drop. What happened is said in words
//!   ([`BlockDragState::announcements`]) for a front end to announce.
//!
//! A front end draws [`BlockDragState::hover`]'s handle and the lifted
//! run's images ([`crate::extension::layout::NodeImage`]) at the poses
//! [`Held::pose`] and [`Settling::pose`] give, and calls
//! [`BlockDragState::finish`] when [`Settling::arrived`] and the flow has
//! settled. The GPUI front end's `proseframe::gpui::block_drag` does all of
//! it with a look the host can tune or replace.
//!
//! # Attribution
//!
//! The behavior follows TipTap's DragHandle extension (a handle placed
//! left of the hovered node, `nested` handles for nested content, the
//! press that selects the node; MIT), prosemirror-view's drop of a moved
//! node selection (through [`Command::MoveNodes`], see
//! [`crate::engine::moving`]), and BlockNote's side menu and
//! `moveBlocksUp`/`moveBlocksDown` (MPL-2.0; reimplemented from their
//! documented behavior, not their code). Notion's keys are Cmd-Shift-↑/↓.

use std::cell::RefCell;
use std::rc::Rc;

use crate::engine::{Boundary, Command, Keystroke, NodeRef, Platform, Selection};
use crate::model::{Document, Range};
use crate::view::clock::{Clock, SystemClock};
use crate::view::extension::{
    Autoscroll, CursorIcon, Extension, Frame, Gesture, GestureEvent, Handled, Host, PointerButton,
    PointerEvent,
};
use crate::view::layout::Rect;
use crate::view::presentation::{Gap, GapHeight, NodeLook, Presentation};

/// A cubic Bézier easing curve, CSS's `cubic-bezier(x1, y1, x2, y2)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ease(pub f32, pub f32, pub f32, pub f32);

impl Ease {
    /// A quick start and a soft landing: `cubic-bezier(0, 0, 0.2, 1)`.
    pub const OUT: Ease = Ease(0.0, 0.0, 0.2, 1.0);
    /// A slow start and a long soft landing:
    /// `cubic-bezier(0.515, 0.005, 0.216, 0.999)`.
    pub const SOFT: Ease = Ease(0.515, 0.005, 0.216, 0.999);

    /// The curve's progress at time `t` (0..1).
    pub fn ease(self, t: f32) -> f32 {
        let t = if t.is_nan() { 1.0 } else { t.clamp(0.0, 1.0) };
        if t <= 0.0 || t >= 1.0 {
            return t;
        }
        let Ease(x1, y1, x2, y2) = self;
        let bezier = |a: f32, b: f32, s: f32| {
            let u = 1.0 - s;
            3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
        };
        let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
        let mut s = t;
        for _ in 0..32 {
            let x = bezier(x1, x2, s);
            if (x - t).abs() < 1e-5 {
                break;
            }
            if x < t {
                lo = s;
            } else {
                hi = s;
            }
            s = (lo + hi) / 2.0;
        }
        bezier(y1, y2, s)
    }
}

/// Every number of the block drag's behavior and of its default look.
/// The defaults are a drag tuned by hand (2026-10-12).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockDragTuning {
    /// The lifted run's scale, uniform, about its center.
    pub lift_scale: f32,
    /// How long the lift takes (scale up, shadow in), ms.
    pub lift_ms: f32,
    /// The lift's curve.
    pub lift_ease: Ease,
    /// The lifted run's opacity, 0..1.
    pub opacity: f32,
    /// The lifted run's shadow: its offset down, px.
    pub shadow_y_px: f32,
    /// Its blur, as CSS writes it, px.
    pub shadow_blur_px: f32,
    /// Its spread, px (negative pulls it in).
    pub shadow_spread_px: f32,
    /// Its ink's alpha over black.
    pub shadow_alpha: f32,
    /// How long the run takes to settle onto its landing, or fly home, ms.
    pub settle_ms: f32,
    /// The settle's curve, and a keyboard move's.
    pub settle_ease: Ease,
    /// How long the blocks take to move out of the way, ms; also how long
    /// a keyboard move's image travels.
    pub rearrange_ms: f32,
    /// How near the page's top or bottom edge the pointer scrolls it, px.
    pub autoscroll_zone_px: f32,
    /// How far a press on the handle travels before the run lifts, px.
    pub threshold_px: f32,
    /// The handle's width, px.
    pub handle_width_px: f32,
    /// The handle's height, px.
    pub handle_height_px: f32,
    /// From the handle's right edge to the node's left edge, px.
    pub handle_gap_px: f32,
    /// How far right of the run's left edge the place under it is read,
    /// px: how far a run must move right past a deeper text edge (a
    /// quote's, an item's) to nest there.
    pub nest_reach_px: f32,
}

impl Default for BlockDragTuning {
    fn default() -> BlockDragTuning {
        BlockDragTuning {
            lift_scale: 1.05,
            lift_ms: 180.0,
            lift_ease: Ease::OUT,
            opacity: 1.0,
            shadow_y_px: 12.0,
            shadow_blur_px: 24.0,
            shadow_spread_px: -6.0,
            shadow_alpha: 0.2,
            settle_ms: 350.0,
            settle_ease: Ease::SOFT,
            rearrange_ms: 180.0,
            autoscroll_zone_px: 48.0,
            threshold_px: 4.0,
            handle_width_px: 18.0,
            handle_height_px: 24.0,
            handle_gap_px: 4.0,
            nest_reach_px: 24.0,
        }
    }
}

/// Whether a node gets a drag handle ([`BlockDragRules::handles`]).
pub type HandleRule = Rc<dyn Fn(&Document, NodeRef) -> bool>;

/// Whether a run may go to a place ([`BlockDragRules::allows`]).
pub type PlaceRule = Rc<dyn Fn(&Document, &[NodeRef], Boundary) -> bool>;

/// A host's say over which nodes have handles and where runs may go,
/// beyond what the engine allows. The default says yes to everything.
#[derive(Clone, Default)]
pub struct BlockDragRules {
    /// Whether `node` gets a handle (`None`: every node does).
    pub handles: Option<HandleRule>,
    /// Whether the run may go to the place (`None`: wherever the engine
    /// lets it).
    pub allows: Option<PlaceRule>,
}

impl std::fmt::Debug for BlockDragRules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockDragRules")
            .field("handles", &self.handles.is_some())
            .field("allows", &self.allows.is_some())
            .finish()
    }
}

/// The keys that move the selection's run one step.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveKeys {
    /// One step up.
    pub up: Keystroke,
    /// One step down.
    pub down: Keystroke,
}

impl MoveKeys {
    /// Notion's: Cmd-Shift-↑/↓ on a Mac, Ctrl-Shift-↑/↓ elsewhere.
    pub fn notion(mac: bool) -> MoveKeys {
        let key = |name: &str| {
            Keystroke::key(name)
                .with_cmd(mac)
                .with_ctrl(!mac)
                .with_shift(true)
        };
        MoveKeys {
            up: key("up"),
            down: key("down"),
        }
    }
}

/// Where a run is drawn: its painted top-left (window), its scale, and
/// how far it is lifted (the shadow's strength), 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The painted left edge, window.
    pub x: f32,
    /// The painted top edge, window.
    pub y: f32,
    /// The uniform scale.
    pub scale: f32,
    /// How far it is lifted, 0..1.
    pub lift: f32,
}

impl Pose {
    /// At rest at `(x, y)`.
    pub fn resting(x: f32, y: f32) -> Pose {
        Pose {
            x,
            y,
            scale: 1.0,
            lift: 0.0,
        }
    }

    /// The pose `t` (0..1) of the way from this one to `to`.
    #[must_use]
    pub fn lerp(self, to: Pose, t: f32) -> Pose {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Pose {
            x: mix(self.x, to.x),
            y: mix(self.y, to.y),
            scale: mix(self.scale, to.scale),
            lift: mix(self.lift, to.lift),
        }
    }
}

pub(crate) fn progress(now_ms: u64, since_ms: u64, duration_ms: f32) -> f32 {
    if duration_ms.is_nan() || duration_ms <= 0.0 {
        return 1.0;
    }
    (now_ms.saturating_sub(since_ms) as f32 / duration_ms).clamp(0.0, 1.0)
}

/// The node a handle is for, under the pointer ([module docs](self)).
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    /// The run the handle carries: the node, or the selection's run when
    /// the node is in it.
    pub nodes: Vec<NodeRef>,
    /// The node under the pointer (the one the handle stands beside).
    pub node: NodeRef,
    /// The node's frame, document space.
    pub frame: Rect,
    /// The handle's box, document space.
    pub handle: Rect,
    /// The pointer is over the handle.
    pub over_handle: bool,
}

/// What is carried: the run, where each node's image stands in it, and
/// how it was picked up.
#[derive(Clone, Debug, PartialEq)]
pub struct Lifted {
    /// The run as it was picked up. The presentation follows it through
    /// edits ([`BlockDragState::presented_nodes`]).
    pub nodes: Vec<NodeRef>,
    /// Each node's image's top-left from the run's top-left, unscaled.
    pub offsets: Vec<(f32, f32)>,
    /// The run's frame where it stood, document space.
    pub frame: Rect,
    /// Where the pointer took the run, from its frame's top-left,
    /// unscaled.
    pub grab: (f32, f32),
    /// Where the run stands: the place a move leaves it where it is.
    pub home: Boundary,
    /// What the run is, in words, for announcements.
    pub what: String,
    /// A text selection inside the run, as offsets from the run's first
    /// block's start (anchor, head): kept through a keyboard move.
    pub selection: Option<(usize, usize)>,
}

/// A press on a handle, not yet past the threshold.
#[derive(Clone, Debug, PartialEq)]
pub struct Pressed {
    /// The handle pressed.
    pub hover: Hover,
    /// The pointer when it was pressed, window and document space.
    pub window_at: (f32, f32),
    /// The press, document space.
    pub point: (f32, f32),
}

/// The run in the hand.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// What is carried.
    pub lifted: Lifted,
    /// The pointer, window coordinates.
    pub pointer: (f32, f32),
    /// The pointer on the page, document space, as of its last move.
    pub point: (f32, f32),
    /// Where it would land now (home when the place under it refuses it).
    pub target: Boundary,
    /// The place under it refuses it.
    pub refused: bool,
    /// When it was lifted.
    pub since_ms: u64,
}

impl Held {
    /// The run in the hand at `now_ms`: lifting, its grab point under the
    /// pointer (window).
    pub fn pose(&self, now_ms: u64, tuning: &BlockDragTuning, reduced: bool) -> Pose {
        let t = if reduced {
            1.0
        } else {
            tuning
                .lift_ease
                .ease(progress(now_ms, self.since_ms, tuning.lift_ms))
        };
        let scale = 1.0 + (tuning.lift_scale - 1.0) * t;
        Pose {
            x: self.pointer.0 - self.lifted.grab.0 * scale,
            y: self.pointer.1 - self.lifted.grab.1 * scale,
            scale,
            lift: t,
        }
    }

    /// The lift is still under way.
    pub fn lifting(&self, now_ms: u64, tuning: &BlockDragTuning, reduced: bool) -> bool {
        !reduced && progress(now_ms, self.since_ms, tuning.lift_ms) < 1.0
    }
}

/// How a run got to its landing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Travel {
    /// Let go of by the pointer: it settles over [`BlockDragTuning::settle_ms`].
    Dropped,
    /// Moved by a key: it travels with the blocks it passes, over
    /// [`BlockDragTuning::rearrange_ms`].
    Keyboard,
}

/// The run on its way to its landing (or home).
#[derive(Clone, Debug, PartialEq)]
pub struct Settling {
    /// What is carried.
    pub lifted: Lifted,
    /// Where it was when it was let go (window); `None` for a keyboard
    /// move, which starts where the run stands.
    pub from: Option<Pose>,
    /// When it was let go.
    pub since_ms: u64,
    /// Where it lands: a place, or `None`, home.
    pub to: Option<Boundary>,
    /// How it got here.
    pub travel: Travel,
    /// The commit is scheduled.
    pub finishing: bool,
    /// Its room is open at its landing. A keyboard move hides the run in
    /// place first (paint only) and opens the room on the next frame, so
    /// the flow's motion has no source to fade out under the image.
    pub staged: bool,
}

impl Settling {
    fn duration(&self, tuning: &BlockDragTuning) -> f32 {
        match self.travel {
            Travel::Dropped => tuning.settle_ms,
            Travel::Keyboard => tuning.rearrange_ms,
        }
    }

    /// The run at `now_ms`, from `start` (where it stood, for a keyboard
    /// move) onto `landing` (both window).
    pub fn pose(
        &self,
        now_ms: u64,
        start: (f32, f32),
        landing: (f32, f32),
        tuning: &BlockDragTuning,
    ) -> Pose {
        let t = tuning
            .settle_ease
            .ease(progress(now_ms, self.since_ms, self.duration(tuning)));
        let from = self.from.unwrap_or(Pose::resting(start.0, start.1));
        from.lerp(Pose::resting(landing.0, landing.1), t)
    }

    /// It is on its landing.
    pub fn arrived(&self, now_ms: u64, tuning: &BlockDragTuning) -> bool {
        progress(now_ms, self.since_ms, self.duration(tuning)) >= 1.0
    }
}

/// Where a block drag is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    /// Nothing carried.
    #[default]
    Idle,
    /// A handle pressed, not yet moved past the threshold.
    Pressed(Pressed),
    /// A run in the hand.
    Held(Held),
    /// A run on its way to its landing, or home.
    Settling(Settling),
}

/// What a block drag did, for a host's log.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockDragEvent {
    /// The run was lifted.
    Lifted {
        /// The run, in words (`describe`).
        what: String,
    },
    /// A press on the handle with no drag selected the run.
    Selected {
        /// The run, in words.
        what: String,
    },
    /// The run moved (one undo step), by pointer or keyboard.
    Moved {
        /// The run, in words.
        what: String,
        /// How.
        travel: Travel,
    },
    /// The run went back where it was: Escape, a release off the page,
    /// on its own place, or where it may not go.
    Canceled {
        /// The run, in words.
        what: String,
    },
    /// A keyboard move found no place further that way.
    AtEdge {
        /// The run, in words.
        what: String,
        /// The way it was asked to go.
        up: bool,
    },
}

/// What a [`BlockDrag`] and the front end that draws it share.
#[derive(Clone)]
pub struct BlockDragState {
    /// The mode is on: handles show and the keys move blocks. Off, the
    /// extension does nothing.
    pub enabled: bool,
    /// The numbers.
    pub tuning: BlockDragTuning,
    /// The host's say over handles and places.
    pub rules: BlockDragRules,
    /// The keys that move the selection's run.
    pub keys: MoveKeys,
    /// The handle shown, if any.
    pub hover: Option<Hover>,
    /// Where the drag is.
    pub phase: Phase,
    /// The view's motion is reduced (as of the last callback).
    pub reduced: bool,
    /// What the motion's time is read from (a test's manual clock).
    pub clock: Rc<dyn Clock>,
    /// Sentences for a screen reader, oldest first, for a front end to
    /// announce and clear.
    pub announcements: Vec<String>,
    /// What happened, for a host's log, oldest first.
    pub events: Vec<BlockDragEvent>,
}

impl std::fmt::Debug for BlockDragState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockDragState")
            .field("enabled", &self.enabled)
            .field("hover", &self.hover)
            .field("phase", &self.phase)
            .finish_non_exhaustive()
    }
}

impl Default for BlockDragState {
    fn default() -> BlockDragState {
        BlockDragState {
            enabled: true,
            tuning: BlockDragTuning::default(),
            rules: BlockDragRules::default(),
            keys: MoveKeys::notion(Platform::current().is_mac()),
            hover: None,
            phase: Phase::Idle,
            reduced: false,
            clock: Rc::new(SystemClock::new()),
            announcements: Vec::new(),
            events: Vec::new(),
        }
    }
}

/// The shared state, as a host and its extension hold it.
pub type SharedBlockDrag = Rc<RefCell<BlockDragState>>;

/// The presentation of a run carried to `to`: each node out of the flow,
/// and room each one's size open at `to`, in order.
pub fn presentation(nodes: &[NodeRef], to: Boundary) -> Presentation {
    presented(nodes, to, NodeLook::collapsed())
}

fn presented(nodes: &[NodeRef], to: Boundary, look: NodeLook) -> Presentation {
    let mut presentation = Presentation::new();
    for node in nodes {
        presentation = presentation.with_node(*node, look);
    }
    for node in nodes {
        presentation = presentation.with_gap(Gap::new(to, GapHeight::Node(*node)));
    }
    presentation
}

impl BlockDragState {
    /// On, with the defaults.
    pub fn new() -> BlockDragState {
        BlockDragState::default()
    }

    /// Shared, for a [`BlockDrag`] and its front end.
    pub fn shared(self) -> SharedBlockDrag {
        Rc::new(RefCell::new(self))
    }

    /// The time now, ms.
    pub fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    /// A run is lifted or on its way.
    pub fn is_active(&self) -> bool {
        matches!(self.phase, Phase::Held(_) | Phase::Settling(_))
    }

    /// The run the presentation carries now (it follows edits), or
    /// `fallback`.
    pub fn presented_nodes(presentation: &Presentation, fallback: &[NodeRef]) -> Vec<NodeRef> {
        let nodes: Vec<NodeRef> = presentation
            .nodes
            .iter()
            .filter(|(_, look)| !look.is_plain())
            .map(|(node, _)| *node)
            .collect();
        if nodes.len() == fallback.len() {
            nodes
        } else {
            fallback.to_vec()
        }
    }

    /// The run has landed (or a press came while it settled): the move
    /// to commit and the selection to put after it, with the state back
    /// to idle. A front end runs the command, sets the selection and
    /// clears the presentation **in one update**, so nothing visible
    /// changes. `None` when nothing is settling or held.
    pub fn finish(&mut self, doc: &Document, presentation: &Presentation) -> Option<Finish> {
        let phase = std::mem::take(&mut self.phase);
        let (lifted, to, travel) = match phase {
            Phase::Idle | Phase::Pressed(_) => return None,
            Phase::Held(held) => (held.lifted, None, Travel::Dropped),
            Phase::Settling(settling) => (settling.lifted, settling.to, settling.travel),
        };
        let nodes = Self::presented_nodes(presentation, &lifted.nodes);
        let to = to.filter(|to| !stays(doc, &nodes, *to));
        let command = to.map(|to| Command::MoveNodes {
            nodes: nodes.clone(),
            to,
        });
        Some(Finish {
            command,
            lifted,
            travel,
        })
    }

    /// After a front end ran [`Finish::command`]: report it, and where the
    /// selection goes.
    pub fn finished(&mut self, finish: &Finish, moved: bool) {
        let what = finish.lifted.what.clone();
        if moved {
            self.say(match finish.travel {
                Travel::Dropped => format!("Moved {what}."),
                Travel::Keyboard => format!("Moved {what}."),
            });
            self.events.push(BlockDragEvent::Moved {
                what,
                travel: finish.travel,
            });
        } else {
            self.say(format!("{} is back where it was.", capitalized(&what)));
            self.events.push(BlockDragEvent::Canceled { what });
        }
    }

    fn say(&mut self, sentence: String) {
        self.announcements.push(sentence);
    }
}

/// What [`BlockDragState::finish`] hands a front end.
#[derive(Clone, Debug, PartialEq)]
pub struct Finish {
    /// The move, or `None` when the run goes back where it was.
    pub command: Option<Command>,
    /// What was carried.
    pub lifted: Lifted,
    /// How it got there.
    pub travel: Travel,
}

fn capitalized(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn node_blocks(doc: &Document, node: &NodeRef) -> Option<std::ops::Range<usize>> {
    crate::engine::moving::node_blocks(doc, node).map(|(blocks, _)| blocks)
}

fn run_blocks(doc: &Document, nodes: &[NodeRef]) -> Option<std::ops::Range<usize>> {
    let mut start = usize::MAX;
    let mut end = 0;
    for node in nodes {
        let blocks = node_blocks(doc, node)?;
        start = start.min(blocks.start);
        end = end.max(blocks.end);
    }
    (start < end).then_some(start..end)
}

pub(crate) fn home(doc: &Document, nodes: &[NodeRef]) -> Option<Boundary> {
    let blocks = run_blocks(doc, nodes)?;
    let first = doc.block(blocks.start)?;
    let chain_len = match nodes.first()?.level {
        Some(level) => level,
        None => first.block.parents.len(),
    };
    let chain = &first.block.parents[..chain_len];
    crate::engine::moving::places_in(doc, blocks.start)
        .into_iter()
        .find(|place| place.chain == chain)
        .map(|place| place.boundary)
}

pub(crate) fn stays(doc: &Document, nodes: &[NodeRef], to: Boundary) -> bool {
    let Some(blocks) = run_blocks(doc, nodes) else {
        return true;
    };
    if to.index != blocks.start && to.index != blocks.end {
        return false;
    }
    let Some(first) = doc.block(blocks.start) else {
        return true;
    };
    let chain_len = match nodes.first().and_then(|n| n.level) {
        Some(level) => level,
        None => first.block.parents.len(),
    };
    let chain = &first.block.parents[..chain_len];
    crate::engine::moving::find_place(crate::engine::moving::places_in(doc, to.index), to)
        .is_some_and(|place| place.chain == chain)
}

pub(crate) fn describe(doc: &Document, nodes: &[NodeRef]) -> String {
    if nodes.len() > 1 {
        return format!("{} blocks", nodes.len());
    }
    let Some(node) = nodes.first() else {
        return "nothing".into();
    };
    let Some(blocks) = node_blocks(doc, node) else {
        return "the block".into();
    };
    let Some(first) = doc.block(blocks.start) else {
        return "the block".into();
    };
    let kind = match node.level {
        Some(level) => {
            let entry = first.block.parents.get(level).cloned().unwrap_or_default();
            let name = doc
                .schema()
                .container_instance(&entry)
                .map(|(name, _)| name.to_owned())
                .unwrap_or(entry);
            match name.as_str() {
                crate::model::builtin::BLOCKQUOTE => "quote".to_owned(),
                crate::model::builtin::TABLE => "table".to_owned(),
                other => other.replace(['-', '_'], " "),
            }
        }
        None => match first.block.type_name.as_str() {
            crate::model::builtin::HEADING => "heading".to_owned(),
            crate::model::builtin::BULLET_ITEM | crate::model::builtin::ORDERED_ITEM => {
                "list item".to_owned()
            }
            crate::model::builtin::CODE_BLOCK => "code block".to_owned(),
            crate::model::builtin::HORIZONTAL_RULE => "divider".to_owned(),
            crate::model::builtin::IMAGE => "image".to_owned(),
            _ => "paragraph".to_owned(),
        },
    };
    let text = doc.block_text(blocks.start).unwrap_or_default();
    let words: String = text
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ");
    if words.is_empty() {
        format!("the {kind}")
    } else {
        let more = if text.split_whitespace().count() > 4 {
            "…"
        } else {
            ""
        };
        format!("the {kind} “{words}{more}”")
    }
}

pub(crate) fn handle_node_at(doc: &Document, index: usize) -> Option<NodeRef> {
    let block = doc.block(index)?;
    let schema = doc.schema();
    let is_owner = |name: &str| crate::engine::moving::is_item_type(schema, name);
    let parents = &block.block.parents;
    if is_owner(&block.block.type_name) {
        return Some(NodeRef::block(block.range.start));
    }
    if let Some(level) = (0..parents.len()).rev().find(|&l| is_owner(&parents[l])) {
        let prefix = &parents[..level];
        let owner = (0..index).rev().find_map(|j| {
            let b = doc.block(j)?;
            (b.block.parents == prefix && b.block.type_name == parents[level])
                .then_some(b.range.start)
        })?;
        return Some(NodeRef::block(owner));
    }
    if parents.is_empty() {
        return Some(NodeRef::block(block.range.start));
    }
    let container = doc.container_at(block.range.start, 0)?;
    Some(NodeRef {
        pos: container.range.start,
        level: Some(0),
    })
}

/// The extension that runs block drag ([module docs](self)). Install it
/// with a [`SharedBlockDrag`] the front end also holds.
pub struct BlockDrag {
    /// What it shares with its front end.
    pub state: SharedBlockDrag,
}

impl std::fmt::Debug for BlockDrag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockDrag").finish_non_exhaustive()
    }
}

impl BlockDrag {
    /// The extension over `state`.
    pub fn new(state: SharedBlockDrag) -> BlockDrag {
        BlockDrag { state }
    }

    /// The gesture a lifted run runs.
    pub fn gesture_for(tuning: &BlockDragTuning) -> Gesture {
        Gesture::new(
            Autoscroll::NearEdge(tuning.autoscroll_zone_px.max(0.0)),
            Some(CursorIcon::Grabbing),
        )
    }

    fn hover_at(&self, host: &mut Host<'_>, x: f32, y: f32) -> Option<Hover> {
        let (pos, _) = host.hit_test(x.max(0.0), y);
        let index = host.document().block_at(pos).index;
        let node = handle_node_at(host.document(), index)?;
        let state = self.state.borrow();
        if let Some(handles) = &state.rules.handles
            && !handles(host.document(), node)
        {
            return None;
        }
        let tuning = state.tuning;
        drop(state);
        let frame = node_frame(host, &node)?;
        let blocks = node_blocks(host.document(), &node)?;
        let first = host.block_geometry(blocks.start)?;
        let line_mid = first.top + first.text_top + first.line_height / 2.0;
        let is_item = crate::engine::moving::is_item_type(
            host.document().schema(),
            &host.document().block_at(node.pos).block.type_name,
        );
        let left = if is_item {
            first.left - host.layout().typography().list_indent
        } else {
            frame.x
        };
        let handle = Rect::new(
            left - tuning.handle_gap_px - tuning.handle_width_px,
            line_mid - tuning.handle_height_px / 2.0,
            tuning.handle_width_px,
            tuning.handle_height_px,
        );
        let selected = host.editor().selected_nodes();
        let nodes = if selected.len() > 1 && selected.contains(&node) {
            selected
        } else {
            vec![node]
        };
        let over_handle = contains(handle, x, y, 2.0);
        Some(Hover {
            nodes,
            node,
            frame,
            handle,
            over_handle,
        })
    }

    fn lift(
        &mut self,
        pressed: Pressed,
        host: &mut Host<'_>,
        pointer: (f32, f32),
        point: (f32, f32),
    ) {
        let nodes = pressed.hover.nodes.clone();
        let doc = host.document();
        let Some(home) = home(doc, &nodes) else {
            self.state.borrow_mut().phase = Phase::Idle;
            host.end_gesture();
            return;
        };
        let what = describe(doc, &nodes);
        let Some((frame, offsets)) = run_frames(host, &nodes) else {
            self.state.borrow_mut().phase = Phase::Idle;
            host.end_gesture();
            return;
        };
        host.set_presentation(presentation(&nodes, home));
        let mut state = self.state.borrow_mut();
        let since_ms = state.now_ms();
        state.hover = None;
        state.phase = Phase::Held(Held {
            lifted: Lifted {
                nodes,
                offsets,
                frame,
                grab: (pressed.point.0 - frame.x, pressed.point.1 - frame.y),
                home,
                what: what.clone(),
                selection: None,
            },
            pointer,
            point,
            target: home,
            refused: false,
            since_ms,
        });
        state.say(format!(
            "Picked up {what}. Move it and release to drop it, or press Escape to put it back."
        ));
        state.events.push(BlockDragEvent::Lifted { what });
        host.notify();
    }

    fn target_at(&self, host: &mut Host<'_>, held: &Held, point: (f32, f32)) -> (Boundary, bool) {
        let (tuning, rules) = {
            let state = self.state.borrow();
            (state.tuning, state.rules.clone())
        };
        let x = point.0 - held.lifted.grab.0 + tuning.nest_reach_px;
        let Some(line) = host.boundary_at(x, point.1) else {
            return (held.target, held.refused);
        };
        let nodes = BlockDragState::presented_nodes(host.presentation(), &held.lifted.nodes);
        let allowed = |host: &Host<'_>, to: Boundary| {
            stays(host.document(), &nodes, to)
                || (host.editor().can_move(&nodes, to)
                    && rules
                        .allows
                        .as_ref()
                        .is_none_or(|allows| allows(host.document(), &nodes, to)))
        };
        if allowed(host, line.boundary) {
            return (line.boundary, false);
        }
        for to in host.editor().boundaries_at(line.boundary.index) {
            if to.depth < line.boundary.depth && allowed(host, to) {
                return (to, false);
            }
        }
        let home = home(host.document(), &nodes).unwrap_or(held.lifted.home);
        (home, true)
    }

    fn release(&mut self, held: Held, to: Option<Boundary>, host: &mut Host<'_>) {
        let reduced = self.state.borrow().reduced;
        let nodes = BlockDragState::presented_nodes(host.presentation(), &held.lifted.nodes);
        let moves = to.filter(|to| !stays(host.document(), &nodes, *to));
        if reduced {
            let moved = moves.is_some_and(|to| {
                host.execute(Command::MoveNodes {
                    nodes: nodes.clone(),
                    to,
                })
                .is_ok_and(|outcome| outcome.document_changed())
            });
            host.set_presentation(Presentation::new());
            let mut state = self.state.borrow_mut();
            state.phase = Phase::Idle;
            let finish = Finish {
                command: None,
                lifted: held.lifted,
                travel: Travel::Dropped,
            };
            state.finished(&finish, moved);
            host.notify();
            return;
        }
        let mut state = self.state.borrow_mut();
        let now = state.now_ms();
        let from = held.pose(now, &state.tuning, false);
        if moves.is_none()
            && let Some(home) = home(host.document(), &nodes)
        {
            host.set_presentation(presentation(&nodes, home));
        }
        state.phase = Phase::Settling(Settling {
            lifted: held.lifted,
            from: Some(from),
            since_ms: now,
            to: moves,
            travel: Travel::Dropped,
            finishing: false,
            staged: true,
        });
        host.request_animation_frame();
    }

    fn keyboard_move(&mut self, host: &mut Host<'_>, up: bool) -> Handled {
        let nodes = host.editor().selected_nodes();
        if nodes.is_empty() {
            return Handled::Pass;
        }
        let rules = self.state.borrow().rules.clone();
        if let Some(handles) = &rules.handles
            && nodes.iter().any(|node| !handles(host.document(), *node))
        {
            return Handled::Pass;
        }
        let what = describe(host.document(), &nodes);
        let to = host.editor().step_place(&nodes, up).filter(|to| {
            rules
                .allows
                .as_ref()
                .is_none_or(|allows| allows(host.document(), &nodes, *to))
        });
        let Some(to) = to else {
            let mut state = self.state.borrow_mut();
            let edge = if up { "top" } else { "bottom" };
            state.say(format!("{} is at the {edge}.", capitalized(&what)));
            state.events.push(BlockDragEvent::AtEdge { what, up });
            return Handled::Consumed;
        };
        let start = run_blocks(host.document(), &nodes)
            .and_then(|blocks| host.document().block(blocks.start))
            .map(|b| b.range.start);
        let kept = match (host.editor().selection(), start) {
            (Selection::Text { anchor, head, .. }, Some(start)) => {
                Some((anchor - start, head - start))
            }
            _ => None,
        };
        let reduced = self.state.borrow().reduced;
        if reduced {
            let moved = host
                .execute(Command::MoveNodes {
                    nodes: nodes.clone(),
                    to,
                })
                .is_ok_and(|outcome| outcome.document_changed());
            if moved {
                restore_selection(host, kept);
            }
            let lifted = Lifted {
                nodes,
                offsets: Vec::new(),
                frame: Rect::default(),
                grab: (0.0, 0.0),
                home: to,
                what,
                selection: kept,
            };
            let finish = Finish {
                command: None,
                lifted,
                travel: Travel::Keyboard,
            };
            self.state.borrow_mut().finished(&finish, moved);
            host.notify();
            return Handled::Consumed;
        }
        let Some(home) = home(host.document(), &nodes) else {
            return Handled::Pass;
        };
        let Some((frame, offsets)) = run_frames(host, &nodes) else {
            return Handled::Pass;
        };
        let mut hidden = Presentation::new();
        for node in &nodes {
            hidden = hidden.with_node(*node, NodeLook::faded(0.0));
        }
        host.set_presentation(hidden);
        let mut state = self.state.borrow_mut();
        let now = state.now_ms();
        state.hover = None;
        state.phase = Phase::Settling(Settling {
            lifted: Lifted {
                nodes,
                offsets,
                frame,
                grab: (0.0, 0.0),
                home,
                what,
                selection: kept,
            },
            from: None,
            since_ms: now,
            to: Some(to),
            travel: Travel::Keyboard,
            finishing: false,
            staged: false,
        });
        host.request_animation_frame();
        Handled::Consumed
    }

    fn finish_now(&mut self, host: &mut Host<'_>) {
        let finish = {
            let presentation = host.presentation().clone();
            self.state
                .borrow_mut()
                .finish(host.document(), &presentation)
        };
        if let Some(finish) = finish {
            apply_finish(host, &self.state, finish);
        }
    }
}

fn apply_finish(host: &mut Host<'_>, state: &SharedBlockDrag, finish: Finish) {
    let moved = finish.command.clone().is_some_and(|command| {
        host.execute(command)
            .is_ok_and(|outcome| outcome.document_changed())
    });
    if moved {
        restore_selection(host, finish.lifted.selection);
    }
    host.set_presentation(Presentation::new());
    state.borrow_mut().finished(&finish, moved);
    host.notify();
}

fn restore_selection(host: &mut Host<'_>, kept: Option<(usize, usize)>) {
    let Some((anchor, head)) = kept else {
        return;
    };
    let start = host.editor().selection().from();
    let first = host.document().block_at(start).range.start;
    let len = host.document().len();
    let range = Range::new((first + anchor).min(len), (first + head).min(len));
    host.set_selection(range);
}

fn contains(rect: Rect, x: f32, y: f32, slack: f32) -> bool {
    x >= rect.x - slack
        && x < rect.x + rect.width + slack
        && y >= rect.y - slack
        && y < rect.y + rect.height + slack
}

fn node_frame(host: &mut Host<'_>, node: &NodeRef) -> Option<Rect> {
    host.node_image(*node).map(|image| image.frame())
}

fn run_frames(host: &mut Host<'_>, nodes: &[NodeRef]) -> Option<(Rect, Vec<(f32, f32)>)> {
    let frames: Vec<Rect> = nodes
        .iter()
        .map(|node| node_frame(host, node))
        .collect::<Option<_>>()?;
    let first = *frames.first()?;
    let left = frames.iter().map(|f| f.x).fold(f32::INFINITY, f32::min);
    let right = frames
        .iter()
        .map(|f| f.x + f.width)
        .fold(f32::NEG_INFINITY, f32::max);
    let bottom = frames
        .iter()
        .map(|f| f.y + f.height)
        .fold(f32::NEG_INFINITY, f32::max);
    let frame = Rect::new(left, first.y, right - left, bottom - first.y);
    let offsets = frames.iter().map(|f| (f.x - left, f.y - first.y)).collect();
    Some((frame, offsets))
}

impl Extension for BlockDrag {
    fn prepaint(&mut self, _frame: &Frame, host: &mut Host<'_>) {
        let mut state = self.state.borrow_mut();
        state.reduced = host.reduced_motion();
        let now = state.now_ms();
        if let Phase::Settling(settling) = &mut state.phase
            && !settling.staged
            && let Some(to) = settling.to
        {
            let nodes =
                BlockDragState::presented_nodes(host.presentation(), &settling.lifted.nodes);
            host.set_presentation(presented(
                &nodes,
                to,
                NodeLook {
                    opacity: 0.0,
                    collapsed: true,
                },
            ));
            settling.staged = true;
            settling.since_ms = now;
            host.request_animation_frame();
        }
    }

    fn cursor(&self, _input: crate::view::extension::InputOwner) -> Option<CursorIcon> {
        let state = self.state.borrow();
        match &state.phase {
            Phase::Idle => state
                .hover
                .as_ref()
                .filter(|hover| hover.over_handle)
                .map(|_| CursorIcon::Grab),
            Phase::Pressed(_) | Phase::Held(_) => Some(CursorIcon::Grabbing),
            Phase::Settling(_) => None,
        }
    }

    fn mouse_move(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        let (enabled, idle) = {
            let state = self.state.borrow();
            (state.enabled, matches!(state.phase, Phase::Idle))
        };
        if !enabled || !idle {
            return Handled::Pass;
        }
        let hover = (event.inside && !event.dragging)
            .then(|| self.hover_at(host, event.point.0, event.point.1))
            .flatten();
        let mut state = self.state.borrow_mut();
        if state.hover != hover {
            state.hover = hover;
            host.notify();
        }
        Handled::Pass
    }

    fn mouse_down(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        if event.button != Some(PointerButton::Left) {
            return Handled::Pass;
        }
        if matches!(self.state.borrow().phase, Phase::Settling(_)) {
            self.finish_now(host);
        }
        let hover = {
            let state = self.state.borrow();
            if !state.enabled || !matches!(state.phase, Phase::Idle) {
                return Handled::Pass;
            }
            state.hover.clone()
        };
        let hover = hover
            .and_then(|_| self.hover_at(host, event.point.0, event.point.1))
            .filter(|hover| hover.over_handle);
        let Some(hover) = hover else {
            return Handled::Pass;
        };
        let tuning = self.state.borrow().tuning;
        self.state.borrow_mut().phase = Phase::Pressed(Pressed {
            hover,
            window_at: event.window_point,
            point: event.point,
        });
        host.begin_gesture(BlockDrag::gesture_for(&tuning));
        host.notify();
        Handled::Consumed
    }

    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        if matches!(self.state.borrow().phase, Phase::Settling(_)) {
            self.finish_now(host);
        }
        let (enabled, keys, idle) = {
            let state = self.state.borrow();
            (
                state.enabled,
                state.keys.clone(),
                matches!(state.phase, Phase::Idle),
            )
        };
        if !enabled || !idle {
            return Handled::Pass;
        }
        if *key == keys.up {
            return self.keyboard_move(host, true);
        }
        if *key == keys.down {
            return self.keyboard_move(host, false);
        }
        Handled::Pass
    }

    fn gesture(&mut self, event: GestureEvent, host: &mut Host<'_>) {
        let phase = self.state.borrow().phase.clone();
        match (phase, event) {
            (Phase::Pressed(pressed), GestureEvent::Move(event)) => {
                let threshold = self.state.borrow().tuning.threshold_px;
                let (dx, dy) = (
                    event.window_point.0 - pressed.window_at.0,
                    event.window_point.1 - pressed.window_at.1,
                );
                if dx.hypot(dy) >= threshold {
                    self.lift(pressed, host, event.window_point, event.point);
                    self.gesture(GestureEvent::Move(event), host);
                }
            }
            (Phase::Pressed(pressed), GestureEvent::End(_)) => {
                let nodes = pressed.hover.nodes;
                select_run(host, &nodes);
                let what = describe(host.document(), &nodes);
                let mut state = self.state.borrow_mut();
                state.phase = Phase::Idle;
                state.say(format!("Selected {what}."));
                state.events.push(BlockDragEvent::Selected { what });
                host.notify();
            }
            (Phase::Pressed(_), GestureEvent::Cancel) => {
                self.state.borrow_mut().phase = Phase::Idle;
                host.notify();
            }
            (Phase::Held(held), GestureEvent::Move(event)) => {
                let (target, refused) = self.target_at(host, &held, event.point);
                let mut state = self.state.borrow_mut();
                let Phase::Held(now) = &mut state.phase else {
                    return;
                };
                now.pointer = event.window_point;
                now.point = event.point;
                now.refused = refused;
                if target != now.target {
                    now.target = target;
                    let nodes =
                        BlockDragState::presented_nodes(host.presentation(), &now.lifted.nodes);
                    host.set_presentation(presentation(&nodes, target));
                }
                host.notify();
            }
            (Phase::Held(mut held), GestureEvent::End(event)) => {
                held.pointer = event.window_point;
                held.point = event.point;
                let to = (event.inside && !held.refused).then_some(held.target);
                self.release(held, to, host);
            }
            (Phase::Held(held), GestureEvent::Cancel) => self.release(held, None, host),
            _ => {}
        }
    }
}

fn select_run(host: &mut Host<'_>, nodes: &[NodeRef]) {
    if let [node] = nodes {
        let selectable = match node.level {
            Some(_) => true,
            None => {
                host.document().block_at(node.pos).block.type_name
                    == crate::model::builtin::HORIZONTAL_RULE
                    || host.document().block_at(node.pos).block.type_name
                        == crate::model::builtin::IMAGE
            }
        };
        if selectable
            && host
                .execute(Command::SelectNode {
                    pos: node.pos,
                    level: node.level,
                })
                .is_ok_and(|outcome| outcome.selection_changed() || outcome.is_applied())
        {
            return;
        }
    }
    let Some(blocks) = run_blocks(host.document(), nodes) else {
        return;
    };
    let doc = host.document();
    let (Some(first), Some(last)) = (doc.block(blocks.start), doc.block(blocks.end - 1)) else {
        return;
    };
    host.set_selection(Range::new(first.text_range().start, last.text_range().end));
}

/// The reflow motion the flow moves on while a run is dragged: a slide on
/// [`BlockDragTuning::settle_ease`] over [`BlockDragTuning::rearrange_ms`],
/// everything moving together from the first frame. A host turns the
/// motion on and sets this (`set_reflow`, `reflow_mut().set_tuning`).
#[cfg(feature = "reflow")]
pub fn rearrange_tuning(tuning: &BlockDragTuning) -> crate::view::reflow::ReflowTuning {
    use crate::view::reflow::{Curve, Order, Phasing, ReflowTuning};
    let Ease(x1, y1, x2, y2) = tuning.settle_ease;
    let together = Phasing {
        order: Order::During,
        fade_share: 1.0,
        overlap: 1.0,
    };
    ReflowTuning {
        duration_ms: tuning.rearrange_ms.max(1.0),
        movement: Curve::Bezier(x1, y1, x2, y2),
        fade: Curve::Linear,
        words: together,
        blocks: together,
        ..ReflowTuning::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_start_and_end_where_they_should() {
        for ease in [Ease::OUT, Ease::SOFT] {
            assert_eq!(ease.ease(0.0), 0.0);
            assert_eq!(ease.ease(1.0), 1.0);
            let mid = ease.ease(0.5);
            assert!(mid > 0.0 && mid < 1.0);
        }
        assert!(Ease::OUT.ease(0.25) > 0.5);
        assert!(Ease::SOFT.ease(0.25) < 0.25);
    }

    #[test]
    fn the_lift_keeps_the_grab_point_under_the_pointer() {
        let tuning = BlockDragTuning::default();
        let held = Held {
            lifted: Lifted {
                nodes: vec![NodeRef::block(0)],
                offsets: vec![(0.0, 0.0)],
                frame: Rect::new(0.0, 0.0, 600.0, 80.0),
                grab: (-12.0, 14.0),
                home: Boundary::new(0, 0),
                what: "x".into(),
                selection: None,
            },
            pointer: (300.0, 200.0),
            point: (0.0, 0.0),
            target: Boundary::new(0, 0),
            refused: false,
            since_ms: 1000,
        };
        for now in [1000, 1090, 1180, 4000] {
            let pose = held.pose(now, &tuning, false);
            let gx = pose.x + held.lifted.grab.0 * pose.scale;
            let gy = pose.y + held.lifted.grab.1 * pose.scale;
            assert!((gx - 300.0).abs() < 1e-3 && (gy - 200.0).abs() < 1e-3);
        }
        assert_eq!(held.pose(1000, &tuning, false).scale, 1.0);
        assert_eq!(held.pose(1180, &tuning, false).scale, tuning.lift_scale);
        let reduced = held.pose(1000, &tuning, true);
        assert_eq!((reduced.scale, reduced.lift), (tuning.lift_scale, 1.0));
    }

    #[test]
    fn a_keyboard_move_travels_on_the_rearrange_time_and_a_drop_on_the_settle() {
        let tuning = BlockDragTuning::default();
        let lifted = Lifted {
            nodes: vec![NodeRef::block(0)],
            offsets: vec![(0.0, 0.0)],
            frame: Rect::default(),
            grab: (0.0, 0.0),
            home: Boundary::new(0, 0),
            what: "x".into(),
            selection: None,
        };
        let keyboard = Settling {
            lifted: lifted.clone(),
            from: None,
            since_ms: 0,
            to: Some(Boundary::new(2, 0)),
            travel: Travel::Keyboard,
            finishing: false,
            staged: true,
        };
        assert_eq!(
            keyboard.pose(0, (10.0, 100.0), (10.0, 40.0), &tuning),
            Pose::resting(10.0, 100.0)
        );
        assert!(keyboard.arrived(180, &tuning) && !keyboard.arrived(179, &tuning));
        assert_eq!(
            keyboard.pose(180, (10.0, 100.0), (10.0, 40.0), &tuning),
            Pose::resting(10.0, 40.0)
        );
        let dropped = Settling {
            travel: Travel::Dropped,
            from: Some(Pose {
                x: 50.0,
                y: 300.0,
                scale: 1.05,
                lift: 1.0,
            }),
            ..keyboard
        };
        assert!(dropped.arrived(350, &tuning) && !dropped.arrived(349, &tuning));
        assert_eq!(
            dropped.pose(350, (0.0, 0.0), (10.0, 40.0), &tuning),
            Pose::resting(10.0, 40.0)
        );
    }
}
