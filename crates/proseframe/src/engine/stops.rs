//! Caret stops with **inline containers** in the text
//! ([`crate::model::inline`]): where a caret may stand, and where an arrow
//! lands (`docs/tickets/proseframe-inline-containers.md`, "Caret stops").
//!
//! # The rule
//!
//! A *stop* is a caret position a caret may stand at, or a node selection
//! of a selectable inline atom (or of an [`atom`](crate::model::InlineSpec::atom)
//! inline container) that an arrow reaches. In document order:
//!
//! 1. **A position where text is refused is no stop**, inside a node whose
//!    type says [`caret_where_text_allowed`](crate::model::InlineSpec::caret_where_text_allowed):
//!    the start of a member whose content is `reference text*`, the end of
//!    a group whose content ends with a member. Nor is a position inside
//!    hidden text ([`crate::engine::hidden`]).
//! 2. **Some tokens fold their two sides into one stop**: a token whose
//!    boundary is [`TokenBoundary::Merge`] (the stop stands on the side it
//!    prefers, or on the side where a caret may stand when only one may),
//!    a broken token (one that pairs with nothing, which reads as no
//!    character) and a hidden one (each on its lower side). Tokens that
//!    touch fold together.
//! 3. **Each press moves to the next stop**, crossing every refused
//!    position and every folded token on the way. So crossing a
//!    [`TokenBoundary::Distinct`] token whose two sides are stops costs one
//!    press, and crossing anything invisible costs nothing more.
//!
//! The engine decides stops without pixels. The view checks its side of
//! the bargain: a token a press crosses must show, with room or with a
//! change drawn while the caret is inside
//! ([`crate::extension::inline`], "Invisible stops").
//!
//! # Where it runs
//!
//! - Every text selection is put on stops where it is set, and after a
//!   command maps it: a caret on the nearest stop, a
//!   range's ends outward, and over a node whose type says
//!   [`selection_covers_whole`](crate::model::InlineSpec::selection_covers_whole)
//!   to the node's edge.
//! - Left and Right, in a schema that declares an inline
//!   container: a press inside a textblock goes to the next stop. At the
//!   block's edge the arrow does what it always did.
//! - Word movement and a double click's word read tokens as word
//!   boundaries (a folded token is no boundary),
//!   and land on stops.
//! - A vertical move or a click lands on the stop nearest its x (the
//!   view's).
//!
//! # What the reference says
//!
//! Nothing a test could pin. Beside and inside a node with content,
//! ProseMirror's `selectHorizontally` declines and the browser moves the
//! caret (slice 0's run, §2), which a headless run cannot see. The
//! backdrop port ([`crate::engine::Command::CaptureArrow`]) declines there
//! too; the press the browser would make is this walk.

use std::collections::BTreeSet;

use crate::model::content::TEXT;
use crate::model::{Document, InlineRef, InlineSpec, Range, TokenBoundary, TokenRole, TokenSide};

use crate::engine::command::{Direction, MoveUnit};
use crate::engine::drawn::{Drawn, DrawnKind, DrawnRun, TextEnd};
use crate::engine::editor::Editor;
use crate::engine::hidden::Hidden;
use crate::engine::segmentation::{TOKEN_BOUNDARY, TOKEN_JOINED};
use crate::engine::selection::Selection;

const MAX_WIDENINGS: usize = 16;

/// One caret stop ([module docs](self)): what an arrow press lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Stop {
    /// A caret at this position.
    Caret(usize),
    /// A node selection of the inline atom whose sentinel is at `pos`
    /// (`end` is `pos + 1`), or of the inline container whose open token
    /// is (`end` is after its close token).
    Node {
        /// The position before the node.
        pos: usize,
        /// The position after it.
        end: usize,
    },
}

impl Stop {
    /// The selection that stands on this stop.
    pub fn selection(self) -> Selection {
        match self {
            Stop::Caret(pos) => Selection::caret(pos),
            Stop::Node { pos, end } => Selection::Node {
                pos,
                level: None,
                end,
            },
        }
    }

    fn of(selection: &Selection) -> Option<Stop> {
        match *selection {
            Selection::Text { head, .. } if selection.is_collapsed() => Some(Stop::Caret(head)),
            Selection::Node {
                pos,
                level: None,
                end,
            } => Some(Stop::Node { pos, end }),
            _ => None,
        }
    }
}

pub(crate) struct Stops<'a> {
    doc: &'a Document,
    hidden: Option<&'a Hidden>,
    drawn: Option<&'a Drawn>,
}

impl<'a> Stops<'a> {
    pub(crate) fn new(doc: &'a Document, hidden: Option<&'a Hidden>) -> Stops<'a> {
        Stops {
            doc,
            hidden: hidden.filter(|hidden| !hidden.is_empty()),
            drawn: None,
        }
    }

    pub(crate) fn with_drawn(mut self, drawn: &'a Drawn) -> Stops<'a> {
        self.drawn = Some(drawn).filter(|drawn| !drawn.runs().is_empty());
        self
    }

    fn run_at(&self, pos: usize) -> Option<&'a DrawnRun> {
        self.drawn?.at(pos)
    }

    pub(crate) fn len_at(&self, pos: usize) -> usize {
        self.run_at(pos).map_or(0, DrawnRun::len)
    }

    fn clamped(&self, end: TextEnd) -> TextEnd {
        TextEnd::new(end.pos, end.inner.min(self.len_at(end.pos)))
    }

    fn place_in_run(&self, end: TextEnd) -> bool {
        let Some(run) = self.run_at(end.pos) else {
            return end.inner == 0;
        };
        let len = run.len();
        end.inner == 0
            || end.inner == len
            || (end.inner < len
                && run.kind == DrawnKind::Text
                && grapheme_boundary(&run.text, end.inner))
    }

    pub(crate) fn step_in_run(&self, end: TextEnd, forward: bool) -> Option<TextEnd> {
        let run = self.run_at(end.pos)?;
        let len = run.len();
        let inner = end.inner.min(len);
        let to = match (forward, run.kind) {
            (true, _) if inner >= len => return None,
            (false, _) if inner == 0 => return None,
            (true, DrawnKind::Text) => {
                crate::engine::segmentation::next_grapheme(&run.text, inner).unwrap_or(len)
            }
            (false, DrawnKind::Text) => {
                crate::engine::segmentation::prev_grapheme(&run.text, inner).unwrap_or(0)
            }
            (true, _) => len,
            (false, _) => 0,
        };
        Some(TextEnd::new(end.pos, to))
    }

    fn spec(&self, family: &str) -> Option<&'a InlineSpec> {
        self.doc.schema().inline(family)
    }

    pub(crate) fn text_of(&self, pos: usize) -> Range {
        let cache = &self.doc.cache;
        let index = cache.block_index_at(pos.saturating_sub(1));
        let start = cache.block_start(index) + 1;
        Range::new(start, start + cache.block_parts(index).1)
    }

    fn fold_at(&self, t: usize) -> Option<Option<usize>> {
        let token = self.doc.inline_token_at(t)?;
        if !token.paired || self.hidden.is_some_and(|hidden| hidden.hides(t)) {
            return Some(None);
        }
        match self.spec(token.id.family())?.boundary(token.role) {
            TokenBoundary::Distinct => None,
            TokenBoundary::Merge { prefer } => Some(Some(match (token.role, prefer) {
                (TokenRole::Open, TokenSide::Outside) | (TokenRole::Close, TokenSide::Inside) => t,
                (TokenRole::Open, TokenSide::Inside) | (TokenRole::Close, TokenSide::Outside) => {
                    t + 1
                }
            })),
        }
    }

    pub(crate) fn folds(&self, t: usize) -> bool {
        self.fold_at(t).is_some()
    }

    pub(crate) fn valid(&self, k: usize) -> bool {
        if let Some(hidden) = self.hidden
            && !hidden.caret_allowed(self.doc, k)
        {
            return false;
        }
        let Some(node) = self.doc.inline_at(k).into_iter().next() else {
            return true;
        };
        let rules = self
            .spec(node.family())
            .is_some_and(|spec| spec.caret_where_text_allowed);
        !rules || self.doc.inline_content_allows(k, TEXT)
    }

    pub(crate) fn token_costs_a_press(&self, t: usize) -> bool {
        self.doc.inline_token_at(t).is_some()
            && self.fold_at(t).is_none()
            && self.is_stop_end(TextEnd::new(t, self.len_at(t)))
            && self.is_stop_end(TextEnd::at(t + 1))
    }

    pub(crate) fn group_end(&self, end: TextEnd) -> (TextEnd, TextEnd) {
        let end = self.clamped(end);
        let len = self.len_at(end.pos);
        if end.inner > 0 && end.inner < len {
            return (end, end);
        }
        let text = self.text_of(end.pos);
        let mut lo = end;
        if lo.inner == 0 {
            let mut k = lo.pos;
            while k > text.start && self.fold_at(k - 1).is_some() {
                k -= 1;
                let l = self.len_at(k);
                lo = TextEnd::new(k, l);
                if l > 0 {
                    break;
                }
            }
        }
        let mut hi = end;
        if hi.inner == len {
            let mut k = hi.pos;
            while k < text.end && self.fold_at(k).is_some() {
                k += 1;
                hi = TextEnd::at(k);
                if self.len_at(k) > 0 {
                    break;
                }
            }
        }
        (lo, hi)
    }

    fn places((lo, hi): (TextEnd, TextEnd)) -> impl Iterator<Item = TextEnd> {
        std::iter::once(lo).chain(
            (lo.pos + 1..=hi.pos)
                .filter(move |_| hi.pos > lo.pos)
                .map(TextEnd::at),
        )
    }

    pub(crate) fn valid_end(&self, end: TextEnd) -> bool {
        self.valid(end.pos) && self.place_in_run(end)
    }

    fn separator_edge(&self, end: TextEnd) -> bool {
        self.run_at(end.pos).is_some_and(|run| {
            run.kind == DrawnKind::Separator && (end.inner == 0 || end.inner == run.len())
        })
    }

    fn side_of(&self, end: TextEnd) -> Vec<TextEnd> {
        let text = self.text_of(end.pos);
        let token = |t: usize| self.doc.inline_token_at(t).is_some();
        let mut out = Vec::new();
        if end.inner == 0 {
            let mut k = end.pos;
            while k > text.start && token(k - 1) {
                k -= 1;
                let l = self.len_at(k);
                out.push(TextEnd::new(k, l));
                if l > 0 {
                    break;
                }
            }
        } else {
            let mut k = end.pos;
            while k < text.end && token(k) {
                k += 1;
                out.push(TextEnd::at(k));
                if self.len_at(k) > 0 {
                    break;
                }
            }
        }
        out
    }

    fn gives_way(&self, end: TextEnd) -> bool {
        self.separator_edge(end)
            && self.side_of(end).into_iter().any(|place| {
                !self.separator_edge(place)
                    && self.stop_of_plain(self.group_end(place)) == Some(place)
            })
    }

    fn stop_of_end(&self, group: (TextEnd, TextEnd)) -> Option<TextEnd> {
        let stop = self.stop_of_plain(group)?;
        if !self.gives_way(stop) {
            return Some(stop);
        }
        Stops::places(group)
            .filter(|&end| self.valid_end(end) && !self.separator_edge(end))
            .find(|_| true)
    }

    fn stop_of_plain(&self, group: (TextEnd, TextEnd)) -> Option<TextEnd> {
        if group.0 == group.1 {
            return self.valid_end(group.0).then_some(group.0);
        }
        let preferred: BTreeSet<TextEnd> = (group.0.pos..group.1.pos)
            .filter_map(|t| {
                let side = self.fold_at(t).flatten()?;
                Some(if side == t {
                    TextEnd::new(t, self.len_at(t))
                } else {
                    TextEnd::at(side)
                })
            })
            .collect();
        let valid: Vec<TextEnd> = Stops::places(group)
            .filter(|&end| self.valid_end(end))
            .collect();
        valid
            .iter()
            .find(|end| preferred.contains(end))
            .or(valid.first())
            .copied()
    }

    pub(crate) fn is_stop_end(&self, end: TextEnd) -> bool {
        let end = self.clamped(end);
        self.stop_of_end(self.group_end(end)) == Some(end)
    }

    fn beyond(&self, group: (TextEnd, TextEnd), forward: bool) -> Option<TextEnd> {
        let text = self.text_of(group.0.pos);
        if forward {
            let hi = group.1;
            if let Some(next) = self.step_in_run(hi, true) {
                return Some(next);
            }
            (hi.pos < text.end).then(|| TextEnd::at(hi.pos + 1))
        } else {
            let lo = group.0;
            if let Some(prev) = self.step_in_run(lo, false) {
                return Some(prev);
            }
            (lo.pos > text.start).then(|| TextEnd::new(lo.pos - 1, self.len_at(lo.pos - 1)))
        }
    }

    pub(crate) fn snap_end(&self, end: TextEnd, forward: bool) -> Option<TextEnd> {
        let mut group = self.group_end(end);
        loop {
            if let Some(stop) = self.stop_of_end(group) {
                return Some(stop);
            }
            group = self.group_end(self.beyond(group, forward)?);
        }
    }

    pub(crate) fn nearest_end(&self, end: TextEnd, forward: bool) -> Option<TextEnd> {
        self.snap_end(end, forward)
            .or_else(|| self.snap_end(end, !forward))
    }

    pub(crate) fn word_char(&self, t: usize, c: char) -> char {
        if c != crate::model::atoms::SENTINEL || self.doc.inline_token_at(t).is_none() {
            return c;
        }
        if self.fold_at(t).is_some() {
            TOKEN_JOINED
        } else {
            TOKEN_BOUNDARY
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Walked {
    To(Selection),
    Leaves(usize),
}

impl Editor {
    pub(crate) fn with_stops<T>(&self, f: impl FnOnce(&Stops<'_>) -> T) -> T {
        let hidden = self.hidden();
        let drawn = self.drawn();
        f(&Stops::new(&self.doc, Some(&hidden)).with_drawn(&drawn))
    }

    /// Whether a caret may stand at `pos` and stops there
    /// ([module docs](self)): a legal text position, outside hidden text,
    /// and on a stop of the inline containers around it. With no inline
    /// container in the schema, every text position outside hidden text
    /// is one. Before any run drawn at `pos`: [`Self::is_caret_stop_at`]
    /// takes an offset into it.
    pub fn is_caret_stop(&self, pos: usize) -> bool {
        self.is_caret_stop_at(TextEnd::at(pos))
    }

    /// [`Self::is_caret_stop`] for an end with an offset into the run drawn
    /// at its position ([`crate::engine::drawn`]): inside a text run, at a
    /// grapheme boundary; inside a chrome run, never.
    pub fn is_caret_stop_at(&self, end: TextEnd) -> bool {
        if end.pos == 0 || end.pos > self.doc.len() || !self.in_inline_content(end.pos) {
            return false;
        }
        self.with_stops(|stops| stops.is_stop_end(end))
    }

    /// The stops a plain Left and a plain Right press would land on from
    /// a caret at `pos`, as `(before, after)`: a caret, or a node
    /// selection of an inline atom or of an
    /// [`atom`](crate::model::InlineSpec::atom) inline container. Within
    /// the caret's textblock: `None` on a side where the press leaves the
    /// block (it lands in the block beside, as it always has), and where
    /// `pos` holds no caret. A caret among drawn text is
    /// [`Stop::Caret`] of its position.
    pub fn stops_around(&self, pos: usize) -> (Option<Stop>, Option<Stop>) {
        let from = Selection::caret(pos);
        let side = |forward| match self.walk(&from, forward, false) {
            Some(Walked::To(selection)) => Stop::of(&selection),
            _ => None,
        };
        (side(false), side(true))
    }

    pub(crate) fn caret_stop_that_way_at(&self, end: TextEnd, forward: bool) -> Option<TextEnd> {
        if !self.in_inline_content(end.pos) {
            return None;
        }
        self.with_stops(|stops| stops.snap_end(end, forward))
    }

    pub(crate) fn on_stops(&self, selection: Selection, head_forward: Option<bool>) -> Selection {
        let Selection::Text { .. } = selection else {
            return selection;
        };
        let (anchor, head) = (selection.anchor_end(), selection.head_end());
        let drawn = self.drawn();
        let draws = !drawn.runs().is_empty();
        if (!self.doc.schema().has_inlines() && !draws)
            || !self.in_inline_content(head.pos)
            || !self.in_inline_content(anchor.pos)
        {
            return selection;
        }
        let hidden = self.hidden();
        let stops = Stops::new(&self.doc, Some(&hidden)).with_drawn(&drawn);
        if anchor == head {
            let at = stops.nearest_end(head, head_forward.unwrap_or(true));
            return Selection::caret_at(at.unwrap_or_else(|| stops.clamped(head)));
        }
        let (mut anchor, mut head) = (anchor, head);
        let forward = head_forward.unwrap_or(head > anchor);
        let outside = |node: &InlineRef, after: bool| {
            if after {
                TextEnd::at(node.close + 1)
            } else {
                TextEnd::new(node.open, stops.len_at(node.open))
            }
        };
        for _ in 0..MAX_WIDENINGS {
            head = stops.nearest_end(head, forward).unwrap_or(head);
            anchor = stops.nearest_end(anchor, anchor > head).unwrap_or(anchor);
            let widened_head = self
                .covering_whole(head.pos, anchor.pos)
                .map(|node| outside(&node, forward));
            let widened_anchor = self
                .covering_whole(anchor.pos, head.pos)
                .map(|node| outside(&node, anchor > head));
            if widened_head.is_none() && widened_anchor.is_none() {
                return Selection::ends(anchor, head);
            }
            head = widened_head.unwrap_or(head);
            anchor = widened_anchor.unwrap_or(anchor);
        }
        Selection::ends(anchor, head)
    }

    fn covering_whole(&self, end: usize, other: usize) -> Option<InlineRef> {
        let schema = self.doc.schema();
        self.doc.inline_at(end).into_iter().rev().find(|node| {
            !node.holds(other)
                && schema
                    .inline(node.family())
                    .is_some_and(|spec| spec.selection_covers_whole)
        })
    }

    pub(crate) fn selectable_inline_at(&self, pos: usize) -> Option<InlineRef> {
        let token = self.doc.inline_token_at(pos)?;
        if !token.paired || token.role != TokenRole::Open {
            return None;
        }
        self.doc
            .schema()
            .inline(token.id.family())
            .filter(|spec| spec.selectable)?;
        self.doc.inline(&token.id)
    }

    pub(crate) fn atom_container_beside(&self, at: usize, forward: bool) -> Option<InlineRef> {
        let token = self.doc.inline_token_at(at)?;
        let facing = if forward {
            TokenRole::Open
        } else {
            TokenRole::Close
        };
        if !token.paired || token.role != facing {
            return None;
        }
        self.doc
            .schema()
            .inline(token.id.family())
            .filter(|spec| spec.atom)?;
        self.doc.inline(&token.id)
    }

    pub(crate) fn walk(&self, from: &Selection, forward: bool, extend: bool) -> Option<Walked> {
        let hidden = self.hidden();
        let drawn = self.drawn();
        let stops = Stops::new(&self.doc, Some(&hidden)).with_drawn(&drawn);
        let (anchor, start) = match *from {
            Selection::Text { .. } if from.is_collapsed() || extend => {
                (from.anchor_end(), from.head_end())
            }
            Selection::Node {
                pos,
                level: None,
                end,
            } if !self.doc.is_block(pos) => {
                let side = if forward {
                    TextEnd::at(end)
                } else {
                    TextEnd::new(pos, stops.len_at(pos))
                };
                let to = stops.nearest_end(side, forward).unwrap_or(side);
                return Some(Walked::To(Selection::caret_at(to)));
            }
            _ => return None,
        };
        if start.pos == 0 || start.pos > self.doc.len() || !self.in_inline_content(start.pos) {
            return None;
        }
        let start = stops.clamped(start);
        let text = stops.text_of(start.pos);
        let at_edge = |q: TextEnd| {
            if forward {
                q.pos >= text.end && q.inner >= stops.len_at(q.pos)
            } else {
                q.pos <= text.start && q.inner == 0
            }
        };
        let direction = if forward {
            Direction::Forward
        } else {
            Direction::Backward
        };
        let start_group = stops.group_end(start).0;
        let land = |head: TextEnd| {
            let selection = if extend {
                Selection::ends(anchor, head)
            } else {
                Selection::caret_at(head)
            };
            Walked::To(self.on_stops(selection, Some(forward)))
        };
        let mut q = start;
        loop {
            if at_edge(q) {
                return Some(Walked::Leaves(q.pos));
            }
            if let Some(next) = stops.step_in_run(q, forward) {
                q = next;
            } else {
                let beside = if forward { q.pos } else { q.pos - 1 };
                let mut over = None;
                if !hidden.hides(beside) {
                    if self.is_selectable_atom_at(beside) {
                        if !extend {
                            return Some(Walked::To(Selection::node(beside)));
                        }
                    } else if let Some(node) = self.atom_container_beside(beside, forward) {
                        if !extend && self.selectable_inline_at(node.open).is_some() {
                            return Some(Walked::To(Selection::inline(&node)));
                        }
                        over = Some(if forward { node.close + 1 } else { node.open });
                    }
                }
                let next = over.unwrap_or_else(|| self.step(q.pos, MoveUnit::Grapheme, direction));
                if next == q.pos {
                    return None;
                }
                let arrived = if forward {
                    TextEnd::at(next)
                } else {
                    TextEnd::new(next, stops.len_at(next))
                };
                if next < text.start || next > text.end {
                    return Some(land(arrived));
                }
                q = arrived;
            }
            if stops.group_end(q).0 != start_group && stops.is_stop_end(q) {
                return Some(land(q));
            }
        }
    }

    pub(crate) fn word_text(&self, index: usize) -> String {
        let text = self.doc.block_text(index).unwrap_or_default();
        if !self.doc.schema().has_inlines() {
            return text;
        }
        let start = self.doc.cache.block_start(index) + 1;
        let hidden = self.hidden();
        let stops = Stops::new(&self.doc, Some(&hidden));
        text.chars()
            .enumerate()
            .map(|(k, c)| stops.word_char(start + k, c))
            .collect()
    }

    pub(crate) fn exit_inline(&mut self, forward: bool) -> crate::engine::command::CommandStep {
        let node = match self.selection {
            Selection::Node {
                pos, level: None, ..
            } if !self.doc.is_block(pos) => self
                .doc
                .inline_token_at(pos)
                .filter(|token| token.paired && token.role == TokenRole::Open)
                .and_then(|token| self.doc.inline(&token.id))
                .filter(|node| node.open == pos)
                .or_else(|| self.innermost_inline(pos, pos + 1)),
            Selection::Text { .. } => {
                self.innermost_inline(self.selection.from(), self.selection.to())
            }
            _ => None,
        };
        let Some(node) = node else {
            return crate::engine::command::CommandStep::Rejected(
                crate::engine::config::Rejection::NotThisHandler,
            );
        };
        let side = if forward { node.close + 1 } else { node.open };
        let selection = self.on_stops(Selection::caret(side), Some(forward));
        self.move_selection(selection);
        crate::engine::command::CommandStep::scroll()
    }

    pub(crate) fn innermost_inline(&self, from: usize, to: usize) -> Option<InlineRef> {
        self.doc
            .inline_at(from)
            .into_iter()
            .find(|node| node.holds(to))
    }
}

fn grapheme_boundary(text: &str, inner: usize) -> bool {
    if inner == 0 {
        return true;
    }
    match crate::engine::segmentation::prev_grapheme(text, inner) {
        Some(prev) => crate::engine::segmentation::next_grapheme(text, prev) == Some(inner),
        None => false,
    }
}
