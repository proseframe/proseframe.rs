use std::collections::BTreeSet;

use crate::model::{Block, InstanceKind, Mark, Range};

use crate::engine::blocks;
use crate::engine::editor::Editor;
use crate::engine::selection::Selection;

fn attrs_include(mark: &Mark, query: &Mark) -> bool {
    query
        .attrs
        .iter()
        .all(|(key, value)| mark.attrs.get(key) == Some(value))
}

struct Piece {
    len: usize,
    marks: BTreeSet<Mark>,
}

impl Editor {
    /// Whether `mark` is active over the selection: TipTap's
    /// `isMarkActive(state, mark.name, mark.attrs)`.
    ///
    /// The mark's **attributes are a filter**: the mark counts where
    /// text carries a mark of that name whose attributes include them,
    /// so `Mark::flag("link")` is any link and
    /// `Mark::with_attr("link", "href", url)` is that one.
    ///
    /// - **A caret** (and a gap cursor): the stored marks if the user
    ///   toggled any, else the marks of the position
    ///   (`state.storedMarks || $from.marks()`,
    ///   `Editor::marks_at_caret`). This is also what the next typed
    ///   character carries.
    /// - **A range** (a node selection, a cell selection -- every cell's
    ///   text -- and a text range): active when the text carrying the
    ///   mark is **as long as the selected text**. Each piece of text
    ///   counts by its length. Text in a block whose type takes no
    ///   formatting (a code block) is not counted at all, and neither
    ///   is a hard break or an inline atom that carries no mark (the
    ///   reference's non-text leaf with no marks). Where the mark
    ///   covers some of the text, text under a mark whose spec
    ///   **excludes** it counts as covered (`code` excluding every
    ///   other mark, in TipTap's schema). No counted text at all is
    ///   not active.
    ///
    /// [`crate::engine::Command::ToggleFormat`] removes the mark exactly when
    /// this is `true` and adds it otherwise (TipTap's `toggleMark`), so
    /// the button and the key cannot disagree: over text that is half
    /// bold, bold is **not** active wherever the head is, and pressing
    /// Bold makes it all bold.
    pub fn is_mark_active(&self, mark: &Mark) -> bool {
        let mark = &self.doc.schema().normalize_mark(mark);
        match self.mark_query_ranges() {
            None => self
                .caret_marks()
                .iter()
                .any(|m| m.name == mark.name && attrs_include(m, mark)),
            Some(ranges) => self.mark_active_over(&ranges, mark),
        }
    }

    pub(crate) fn caret_marks(&self) -> BTreeSet<Mark> {
        match (&self.stored_marks, &self.selection) {
            (Some(stored), _) => stored.clone(),
            (None, Selection::Gap { .. }) => BTreeSet::new(),
            (None, sel) => self.marks_at_caret(sel.head()),
        }
    }

    fn mark_query_ranges(&self) -> Option<Vec<Range>> {
        match &self.selection {
            Selection::Gap { .. } => None,
            Selection::Cells(_) => Some(
                self.selected_cell_ranges()
                    .into_iter()
                    .flat_map(|r| self.toggle_ranges(r))
                    .collect(),
            ),
            sel if sel.range().is_empty() => None,
            sel => Some(self.toggle_ranges(sel.range())),
        }
    }

    pub(crate) fn mark_active_over(&self, ranges: &[Range], mark: &Mark) -> bool {
        let pieces = self.mark_pieces(ranges, Some(mark));
        let selection: usize = pieces.iter().map(|p| p.len).sum();
        if selection == 0 {
            return false;
        }
        let schema = self.doc.schema();
        let excludes = |other: &Mark| {
            other.name != mark.name
                && schema
                    .mark_for_stored_name(&other.name)
                    .is_some_and(|spec| spec.excludes.contains(&mark.name))
        };
        let mut matched = 0;
        let mut excluded = 0;
        for piece in &pieces {
            for m in &piece.marks {
                if m.name == mark.name && attrs_include(m, mark) {
                    matched += piece.len;
                }
                if excludes(m) {
                    excluded += piece.len;
                }
            }
        }
        let covered = if matched > 0 {
            matched + excluded
        } else {
            matched
        };
        covered >= selection
    }

    fn mark_pieces(&self, ranges: &[Range], mark: Option<&Mark>) -> Vec<Piece> {
        let schema = self.doc.schema();
        let formatting = mark.is_some_and(|m| {
            schema
                .mark_for_stored_name(&m.name)
                .is_none_or(|spec| !spec.instanced)
        });
        let mut out = Vec::new();
        for &range in ranges {
            if range.is_empty() {
                continue;
            }
            for block in self.blocks_touched(range) {
                let code = blocks::is_code_like(schema, &block.block);
                if code && formatting {
                    continue;
                }
                let Some(within) = block.text_range().intersection(range) else {
                    continue;
                };
                let parts = match mark {
                    Some(mark) if formatting => self.doc.markable(within, &mark.name),
                    _ => vec![within],
                };
                for (_, run) in parts.into_iter().flat_map(|part| self.clipped_runs(part)) {
                    let marked = !run.formatting.is_empty()
                        || run.instances.values().any(|k| *k == InstanceKind::Range);
                    let len = if run.atom().is_some() || run.token().is_some() {
                        if marked { run.len() } else { 0 }
                    } else if marked || code {
                        run.len()
                    } else {
                        run.text.chars().filter(|c| *c != '\n').count()
                    };
                    if len > 0 {
                        out.push(Piece {
                            len,
                            marks: run.formatting,
                        });
                    }
                }
            }
        }
        out
    }

    pub(crate) fn active_mark_set(&self) -> BTreeSet<Mark> {
        let Some(ranges) = self.mark_query_ranges() else {
            return self.caret_marks();
        };
        let candidates: BTreeSet<Mark> = self
            .mark_pieces(&ranges, None)
            .into_iter()
            .flat_map(|p| p.marks)
            .collect();
        candidates
            .into_iter()
            .filter(|m| self.mark_active_over(&ranges, m))
            .collect()
    }

    /// Whether `block` is active at the selection: TipTap's
    /// `isNodeActive`, asked in the form [`crate::engine::Command::ToggleBlockType`]
    /// takes, so a toolbar asks with the very value its button executes.
    /// `true` means pressing it would toggle the type **off**.
    ///
    /// - **A type** (`heading` with `level: 2`, `code-block`): every
    ///   block the selection touches is of that type, with those
    ///   attributes (an attribute the block does not store counts as its
    ///   default, as the reference's node attributes always hold one).
    ///   At a caret, the block it is in.
    /// - **A wrap** (a block whose `parents` name the wrapper, the
    ///   quote button's `paragraph` in `blockquote`): every block from
    ///   the selection's first to its last is inside that wrapper
    ///   (TipTap's `toggleWrap`, which lifts when this holds).
    /// - **A list item type** (`unordered-list-item`): every block the
    ///   selection is in is inside a list item of that type, at any
    ///   depth: `isActive('bulletList')`, which is `true` in an ordered
    ///   list nested in a bullet list. [`crate::engine::Command::ToggleList`]
    ///   decides by the **innermost** list instead (TipTap's
    ///   `toggleList`, `findParentNode`), so there, as in TipTap, the
    ///   bullet button shows pressed and pressing it turns the inner
    ///   list into bullets.
    ///
    /// A cell selection is answered at its anchor cell, where a block
    /// toggle over one acts ([`crate::engine::Applied::cells_collapsed`]); a gap
    /// cursor has no block and nothing is active there.
    pub fn is_block_active(&self, block: &Block) -> bool {
        let range = match &self.selection {
            Selection::Gap { .. } => return false,
            Selection::Cells(_) => match self.anchor_cell_caret() {
                Some(pos) => Range::new(pos, pos),
                None => return false,
            },
            sel => sel.range(),
        };
        let schema = self.doc.schema();
        if blocks::is_list_item(schema, block) {
            let (from, to) = self.block_span_of(range);
            return (from..=to).all(|i| {
                self.doc.block(i).is_some_and(|info| {
                    blocks::is_already(schema, &info.block, block)
                        || (block.attrs.is_empty() && info.block.parents.contains(&block.type_name))
                })
            });
        }
        if let Some(wrapper) = block.parents.last() {
            return self.wrap_active_over(self.block_span_of(range), wrapper);
        }
        self.all_already_over(range, block)
    }

    pub(crate) fn block_span_of(&self, range: Range) -> (usize, usize) {
        if self.selection.range() == range
            && let Some(run) = self.node_selection_blocks()
        {
            return (run.start, run.end - 1);
        }
        (
            self.caret_block(range.start).index,
            self.caret_block(range.end).index,
        )
    }

    pub(crate) fn wrap_active_over(&self, (from, to): (usize, usize), wrapper: &str) -> bool {
        let above = self
            .selected_container()
            .filter(|c| c.blocks == (from..to + 1))
            .map(|c| c.level);
        (from..=to).all(|i| {
            self.doc.block(i).is_some_and(|info| {
                let chain = &info.block.parents[..above.unwrap_or(info.block.parents.len())];
                chain.iter().any(|p| p == wrapper)
            })
        })
    }

    pub(crate) fn all_already_over(&self, range: Range, wanted: &Block) -> bool {
        let touched = self.blocks_touched(range);
        let schema = self.doc.schema();
        !touched.is_empty()
            && touched
                .iter()
                .all(|b| blocks::is_already(schema, &b.block, wanted))
    }
}
