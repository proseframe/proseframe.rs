//! Search highlights: every match of a find painted under the text, and
//! the current one over the selection, so it reads as the current match
//! whether or not the selection is on it. The view's half of
//! [`crate::engine::search`] (prosemirror-search's decorations,
//! `ProseMirror-search-match` and `ProseMirror-active-search-match`).
//!
//! The application owns the find: it computes the matches
//! ([`crate::engine::search::find_all`]), decides which is current and how
//! each looks, and hands them to the extension through its
//! [`HighlightHandle`]; the extension only paints. Only the matches on
//! screen are measured, so a page with thousands of matches costs what its
//! visible ones cost.
//!
//! ```
//! use proseframe::view::search::{Highlight, MatchLook, SearchHighlights};
//! use proseframe::model::Range;
//!
//! let (extension, handle) = SearchHighlights::new();
//! // view.install(Bundle::new().extension(extension));
//! handle.set(vec![
//!     Highlight::new(Range::new(1, 4), MatchLook::Current),
//!     Highlight::new(Range::new(9, 12), MatchLook::Match),
//! ]);
//! # let _ = extension;
//! ```
//!
//! A highlight on an empty range where a drawn run stands (the range a
//! match of drawn letters alone has,
//! [`crate::engine::search::find_all_as_read`]) paints the run's box.
//!
//! Every front end paints it: the extension draws rectangles through the
//! [`Painter`] vocabulary.

use std::cell::RefCell;
use std::rc::Rc;

use crate::engine::drawn::TextEnd;
use crate::model::Range;
use crate::view::extension::{Canvas, Extension, Frame, Host, Layer, Painter, Slot};
use crate::view::layout::{Affinity, Rect};
use crate::view::theme::{Color, Theme};

/// How one match looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatchLook {
    /// A match.
    Match,
    /// The current match: painted over the selection.
    Current,
    /// A match the application sets apart (one a replace will skip, say):
    /// fainter than a match.
    Muted,
}

/// One match to paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Highlight {
    /// Its positions.
    pub range: Range,
    /// How it looks.
    pub look: MatchLook,
}

impl Highlight {
    /// `range` painted as `look`.
    pub fn new(range: Range, look: MatchLook) -> Highlight {
        Highlight { range, look }
    }
}

/// The colors and the shape of the highlights: the application's style
/// data. [`HighlightStyle::for_theme`] is a plain fallback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HighlightStyle {
    /// A match's fill.
    pub match_fill: Color,
    /// The current match's fill.
    pub current_fill: Color,
    /// The current match's border, drawn inside its edge; transparent for
    /// none.
    pub current_border: Color,
    /// A muted match's fill.
    pub muted_fill: Color,
    /// Corner radius.
    pub radius: f32,
    /// How far a highlight reaches past the glyph box, horizontally and
    /// vertically.
    pub pad: (f32, f32),
}

impl HighlightStyle {
    /// An amber match and a stronger current match, for a theme's light or
    /// dark page.
    pub fn for_theme(theme: &Theme) -> HighlightStyle {
        let (m, c) = if theme.dark {
            (0xd9a33a55, 0xe8962ccc)
        } else {
            (0xffd34d70, 0xff9f1acc)
        };
        let mut muted = theme.muted;
        muted.a = 0.18;
        HighlightStyle {
            match_fill: Color::rgba(m),
            current_fill: Color::rgba(c),
            current_border: Color::TRANSPARENT,
            muted_fill: muted,
            radius: 3.0,
            pad: (1.0, 1.0),
        }
    }
}

#[derive(Debug, Default)]
struct Shared {
    highlights: Vec<Highlight>,
    style: Option<HighlightStyle>,
    current_under_selection: bool,
    version: u64,
}

/// The application's side of a [`SearchHighlights`]: what to paint. A
/// change is painted at the view's next frame, which the application asks
/// for as it asks for any redraw.
#[derive(Clone, Debug, Default)]
pub struct HighlightHandle(Rc<RefCell<Shared>>);

impl HighlightHandle {
    /// Paint these matches (any order).
    pub fn set(&self, mut highlights: Vec<Highlight>) {
        highlights.sort_by_key(|h| (h.range.start, h.range.end));
        let mut shared = self.0.borrow_mut();
        if shared.highlights != highlights {
            shared.highlights = highlights;
            shared.version += 1;
        }
    }

    /// Paint nothing.
    pub fn clear(&self) {
        self.set(Vec::new());
    }

    /// The matches being painted, in document order.
    pub fn highlights(&self) -> Vec<Highlight> {
        self.0.borrow().highlights.clone()
    }

    /// Paint the current match under the selection with the other
    /// matches instead of over it: for a view that draws no selection but
    /// draws over the layer between the selection and the text (a reading
    /// mode that paints its own text).
    pub fn set_current_under_selection(&self, on: bool) {
        let mut shared = self.0.borrow_mut();
        if shared.current_under_selection != on {
            shared.current_under_selection = on;
            shared.version += 1;
        }
    }

    /// The colors and shape; `None` for [`HighlightStyle::for_theme`].
    pub fn set_style(&self, style: Option<HighlightStyle>) {
        let mut shared = self.0.borrow_mut();
        if shared.style != style {
            shared.style = style;
            shared.version += 1;
        }
    }
}

type Painted = (HighlightStyle, Vec<(Rect, MatchLook)>);

/// The extension ([module docs](self)).
#[derive(Debug)]
pub struct SearchHighlights {
    shared: HighlightHandle,
    rects: Vec<(Rect, MatchLook)>,
    style: Option<HighlightStyle>,
    painted: [Option<Painted>; 2],
}

impl SearchHighlights {
    /// The extension and the handle that feeds it.
    pub fn new() -> (SearchHighlights, HighlightHandle) {
        let shared = HighlightHandle::default();
        (
            SearchHighlights {
                shared: shared.clone(),
                rects: Vec::new(),
                style: None,
                painted: [None, None],
            },
            shared,
        )
    }

    /// How many highlight rectangles this frame measured: the visible
    /// matches' rows.
    pub fn measured(&self) -> usize {
        self.rects.len()
    }

    fn slot_index(slot: Slot) -> usize {
        usize::from(slot.layer == Layer::BelowText)
    }

    fn in_slot(&self, slot: Slot) -> Vec<(Rect, MatchLook)> {
        let over = slot.layer == Layer::BelowText;
        if self.shared.0.borrow().current_under_selection {
            if over {
                return Vec::new();
            }
            let mut all: Vec<_> = self.rects.clone();
            all.sort_by_key(|(_, look)| *look == MatchLook::Current);
            return all;
        }
        self.rects
            .iter()
            .filter(|(_, look)| (*look == MatchLook::Current) == over)
            .copied()
            .collect()
    }
}

fn run_box(host: &mut Host<'_>, pos: usize) -> Option<Rect> {
    let len = host.editor().drawn().at(pos)?.text.chars().count();
    if len == 0 {
        return None;
    }
    let from = host.caret_rect(TextEnd::new(pos, 0), Affinity::Downstream);
    let to = host.caret_rect(TextEnd::new(pos, len), Affinity::Upstream);
    let left = from.x.min(to.x);
    let right = from.x.max(to.x);
    let text = host.document().block_at(pos).text_range();
    let ink = host
        .range_rows(text)
        .into_iter()
        .find(|row| row.line.y <= from.y + 0.5 && from.y < row.line.bottom())
        .map_or(from, |row| row.ink);
    Some(Rect::new(left, ink.y, right - left, ink.height))
}

impl Extension for SearchHighlights {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::BelowSelection.into(), Layer::BelowText.into()]
    }

    fn prepaint(&mut self, frame: &Frame, host: &mut Host<'_>) {
        self.rects.clear();
        let shared = self.shared.0.borrow();
        let style = shared
            .style
            .unwrap_or_else(|| HighlightStyle::for_theme(&frame.theme));
        self.style = Some(style);
        if shared.highlights.is_empty() {
            return;
        }
        let viewport = frame.viewport;
        let (top, _) = host.hit_test(viewport.x, viewport.y);
        let (bottom, _) = host.hit_test(viewport.right() + 1.0e5, viewport.bottom());
        let list = &shared.highlights;
        let first = list.partition_point(|h| h.range.end < top);
        let (px, py) = style.pad;
        for h in list[first..].iter().take_while(|h| h.range.start <= bottom) {
            if h.range.start == h.range.end {
                if let Some(rect) = run_box(host, h.range.start) {
                    self.rects.push((
                        Rect::new(
                            rect.x - px,
                            rect.y - py,
                            rect.width + 2.0 * px,
                            rect.height + 2.0 * py,
                        ),
                        h.look,
                    ));
                }
                continue;
            }
            for row in host.range_rows(h.range) {
                let ink = row.ink;
                if ink.width <= 0.0 {
                    continue;
                }
                let rect = Rect::new(
                    ink.x - px,
                    ink.y - py,
                    ink.width + 2.0 * px,
                    ink.height + 2.0 * py,
                );
                self.rects.push((rect, h.look));
            }
        }
    }

    fn repaints(&self, slot: Slot) -> bool {
        match (&self.painted[Self::slot_index(slot)], self.style) {
            (Some((style, drawn)), Some(now)) => *style != now || *drawn != self.in_slot(slot),
            _ => true,
        }
    }

    fn paint(&mut self, slot: Slot, canvas: &mut Canvas<'_>) {
        let Some(style) = self.style else {
            return;
        };
        let drawn = self.in_slot(slot);
        for (rect, look) in &drawn {
            match look {
                MatchLook::Match => canvas.fill_rect(*rect, style.radius, style.match_fill),
                MatchLook::Muted => canvas.fill_rect(*rect, style.radius, style.muted_fill),
                MatchLook::Current if style.current_border.a > 0.0 => canvas.fill_bordered_rect(
                    *rect,
                    style.radius,
                    style.current_fill,
                    1.0,
                    style.current_border,
                ),
                MatchLook::Current => canvas.fill_rect(*rect, style.radius, style.current_fill),
            }
        }
        self.painted[Self::slot_index(slot)] = Some((style, drawn));
    }
}
