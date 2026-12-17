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
