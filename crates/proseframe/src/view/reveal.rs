use crate::engine::Editor;
use crate::model::tablemap::CellRef;
use crate::model::{Range, TableId};

use crate::view::layout::{DocumentLayout, Rect, scroll_to_reveal};
use crate::view::shaper::Shaper;

/// The scroll a reveal moves, and the page it moves it over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    /// The scroll offset before the reveal.
    pub y: f32,
    /// The largest offset; a reveal is clamped to it.
    pub max: f32,
    /// The typography's page padding.
    pub padding: f32,
    /// The viewport's height.
    pub height: f32,
}

/// What a reveal did to the scroll offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Revealed {
    /// The scroll offset to use for the rest of the frame.
    pub scroll_y: f32,
    /// Whether the visible region has to be laid out again at it.
    pub relayout: bool,
    /// What this frame brought into view, in document space: the caret's
    /// rectangle or the range's, grown by the typography's reveal margin
    /// above and below. `None` when nothing asked. A view that fits its
    /// content hands it to its host's scroller
    /// ([`crate::extension::frame::Prepared::host_reveal`]).
    pub target: Option<Rect>,
}

/// The reveals the next frame owes, and the cell the caret was last seen
/// in.
#[derive(Clone, Debug, Default)]
pub struct Reveal {
    caret: bool,
    range: Option<Range>,
    cell: Option<(TableId, CellRef)>,
    caret_cell: Option<(TableId, CellRef)>,
    settling: Option<Settling>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settling {
    Caret,
    Range(Range),
}

impl Reveal {
    /// Nothing pending.
    pub fn new() -> Reveal {
        Reveal::default()
    }

    /// Ask the next frame to scroll the caret into view.
    pub fn caret(&mut self) {
        self.caret = true;
    }

    pub(crate) fn forget_caret(&mut self) {
        self.caret = false;
    }

    /// Ask the next frame to scroll a range into view. It reveals one
    /// rectangle — the union of the range's glyph boxes — so pass the
    /// part that moved rather than a whole grown selection if only its
    /// edge should come on screen.
    pub fn range(&mut self, range: Range) {
        self.range = Some(range);
    }

    /// Whether a caret reveal is pending.
    pub fn wants_caret(&self) -> bool {
        self.caret
    }

    /// Forget everything pending (a state change that leaves no caret to
    /// reveal, a reset).
    #[cfg(feature = "internals")]
    pub fn clear(&mut self) {
        self.caret = false;
        self.range = None;
        self.cell = None;
    }

    /// After a selection change: if the caret **changed cell**, ask for
    /// that cell too.
    ///
    /// Tab and Shift-Tab move between cells through the engine
    /// (`Editor::table_binding`), so the view only learns about it from
    /// the caret. Revealing the caret's whole cell rather than the caret
    /// brings the cell it landed in on screen, which is what the move
    /// meant — but only when the cell actually changed.
    pub fn note_selection(&mut self, editor: &Editor) {
        let cell = editor
            .document()
            .cell_of(editor.selection().head().saturating_sub(1));
        if cell != self.caret_cell {
            self.cell = cell.clone();
            self.caret_cell = cell;
        }
    }

    /// Do this frame's reveal. `caret_rect` is the caret's rectangle in
    /// document space, or `None` when there is no caret to reveal
    /// (the extensions own input, or the view is read-only).
    ///
    /// `scroll` is where the page is scrolled to and how far it can go.
    /// The order and the rules are in the module documentation.
    pub fn apply(
        &mut self,
        editor: &Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        caret_rect: Option<Rect>,
        scroll: Scroll,
    ) -> Revealed {
        let Scroll {
            y: mut scroll_y,
            max: max_scroll,
            padding,
            height,
        } = scroll;
        let cell = self
            .cell
            .take()
            .filter(|_| self.caret && self.range.is_none());
        self.settling = None;
        let (rect, what) = match self.range.take() {
            Some(range) => {
                self.caret = false;
                (
                    range_rect(editor, layout, shaper, range),
                    Settling::Range(range),
                )
            }
            None if self.caret => {
                self.caret = false;
                (caret_rect, Settling::Caret)
            }
            None => (None, Settling::Caret),
        };

        let margin = layout.typography().caret.reveal_margin;
        let mut relayout = false;
        if let Some((table, cell)) = cell
            && let Some(rect) = layout
                .table_box(&table)
                .and_then(|t| t.cell(&cell).and_then(|c| t.cell_bounds(c)))
        {
            let wanted = scroll_to_reveal(scroll_y, padding, height, rect, margin)
                .clamp(0.0, max_scroll.max(0.0));
            if (wanted - scroll_y).abs() > 0.01 {
                scroll_y = wanted;
            }
        }
        let target = rect.map(|r| Rect::new(r.x, r.y - margin, r.width, r.height + 2.0 * margin));
        if let Some(rect) = rect {
            let wanted = scroll_to_reveal(scroll_y, padding, height, rect, margin)
                .clamp(0.0, max_scroll.max(0.0));
            if (wanted - scroll_y).abs() > 0.01 {
                scroll_y = wanted;
                relayout = true;
                self.settling = Some(what);
            }
        }
        Revealed {
            scroll_y,
            relayout,
            target,
        }
    }

    pub(crate) fn settle(
        &mut self,
        editor: &Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        caret_rect: Option<Rect>,
        scroll: Scroll,
    ) -> Option<f32> {
        let rect = match self.settling? {
            Settling::Caret => caret_rect,
            Settling::Range(range) => range_rect(editor, layout, shaper, range),
        };
        let margin = layout.typography().caret.reveal_margin;
        let wanted = rect.map(|rect| {
            scroll_to_reveal(scroll.y, scroll.padding, scroll.height, rect, margin)
                .clamp(0.0, scroll.max.max(0.0))
        });
        match wanted {
            Some(wanted) if (wanted - scroll.y).abs() > 0.01 => Some(wanted),
            _ => {
                self.settling = None;
                None
            }
        }
    }
}

fn range_rect(
    editor: &Editor,
    layout: &mut DocumentLayout,
    shaper: &dyn Shaper,
    range: Range,
) -> Option<Rect> {
    union_rect(
        layout
            .glyph_rects_for_range(editor.document(), range, shaper)
            .iter()
            .map(|r| r.rect),
    )
}

crate::model::pub_for_internals_item! {
    /// The bounding rectangle of a set of rectangles; `None` when empty.
    pub fn union_rect(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
        let mut out: Option<Rect> = None;
        for r in rects {
            out = Some(match out {
                None => r,
                Some(acc) => {
                    let x = acc.x.min(r.x);
                    let y = acc.y.min(r.y);
                    Rect::new(
                        x,
                        y,
                        acc.right().max(r.right()) - x,
                        acc.bottom().max(r.bottom()) - y,
                    )
                }
            });
        }
        out
    }
}
