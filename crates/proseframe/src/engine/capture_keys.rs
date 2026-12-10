//! The arrow keys everywhere else: a port of prosemirror-view's
//! `captureKeyDown`.
//!
//! # Attribution
//!
//! A port of `selectHorizontally`, `selectVertically`, `moveSelectionBlock`
//! and `apply` from `src/capturekeys.ts` of
//! [prosemirror-view](https://github.com/ProseMirror/prosemirror-view) (MIT,
//! Copyright (C) 2015-2017 by Marijn Haverbeke <marijn@haverbeke.berlin> and
//! others), and of the `Selection.findFrom` / `Selection.near` /
//! `NodeSelection` they lean on from `prosemirror-state/src/selection.ts`.
//! Same branches, same order; each function names the one it came from.
//! `findFrom` itself is [`Editor::find_from`] (`crate::engine::selection`), which
//! [`crate::engine::table_arrows`] already needed.
use crate::engine::command::{CommandStep, Direction};
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::selection::Selection;

pub(crate) fn apply(editor: &mut Editor, selection: Selection) -> CommandStep {
    editor.move_selection(selection);
    CommandStep::scroll()
}

fn apply_toward(editor: &mut Editor, selection: Selection, forward: bool) -> CommandStep {
    let selection = editor.on_stops(selection, Some(forward));
    apply(editor, selection)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Neighbor {
    Atom,
    Unselectable,
    Text,
}

impl Editor {
    pub(crate) fn select_horizontally(
        &mut self,
        direction: Direction,
        shift: bool,
    ) -> Option<CommandStep> {
        let forward = direction == Direction::Forward;
        if let Selection::Text { anchor, head, .. } = self.selection {
            let sel = self.selection.clone();
            let beside = if forward {
                head
            } else {
                head.saturating_sub(1)
            };
            if self.hidden().hides(beside) {
                return None;
            }
            if shift {
                let at = self.neighbor(head, forward);
                if at == Neighbor::Text {
                    return None;
                }
                let head = if forward {
                    head + 1
                } else {
                    head - 1 - usize::from(self.carriage_return_before(head - 1))
                };
                return Some(apply(self, Selection::new(anchor, head)));
            } else if !sel.is_collapsed() {
                return None;
            } else if self.end_of_textblock_horizontal(head, forward) {
                let next = self.move_selection_block(forward)?;
                if matches!(next, Selection::Node { .. }) {
                    return Some(apply(self, next));
                }
                return None;
            } else {
                let pos = if forward { head } else { head - 1 };
                if let Some(node) = self.atom_container_beside(pos, forward) {
                    if self.selectable_inline_at(node.open).is_some() {
                        return Some(apply(self, Selection::inline(&node)));
                    }
                    let to = if forward { node.close + 1 } else { node.open };
                    return Some(apply_toward(self, Selection::caret(to), forward));
                }
                match self.neighbor(head, forward) {
                    Neighbor::Text => return None,
                    Neighbor::Atom => return Some(apply(self, Selection::node(pos))),
                    Neighbor::Unselectable => {
                        let to = if forward {
                            pos + 1
                        } else {
                            pos - usize::from(self.carriage_return_before(pos))
                        };
                        return Some(apply(self, Selection::caret(to)));
                    }
                }
            }
        }
        if let Selection::Node {
            pos,
            level: None,
            end,
        } = self.selection
            && !self.doc.is_block(pos)
        {
            let to = if forward { end } else { pos };
            return Some(apply_toward(self, Selection::caret(to), forward));
        }
        let next = self.move_selection_block(forward)?;
        Some(apply(self, next))
    }

    pub(crate) fn select_vertically(
        &mut self,
        direction: Direction,
        shift: bool,
        end_of_textblock: bool,
    ) -> Option<CommandStep> {
        let forward = direction == Direction::Forward;
        let is_text = matches!(self.selection, Selection::Text { .. });
        if (is_text && !self.selection.is_collapsed()) || shift {
            return None;
        }

        let inline_content = match &self.selection {
            Selection::Text { .. } => true,
            Selection::Node { pos, level, .. } => level.is_none() && !self.doc.is_block(*pos),
            Selection::Cells(_) | Selection::All { .. } | Selection::Gap { .. } => false,
        };
        if (!inline_content || end_of_textblock)
            && let Some(next) = self.move_selection_block(forward)
            && matches!(next, Selection::Node { .. })
        {
            return Some(apply(self, next));
        }
        if !inline_content {
            let beyond = if let Selection::All { .. } = self.selection {
                let boundary = self.side_boundary(forward)?;
                self.near_boundary(boundary, forward)
            } else {
                self.move_selection_block(forward)?
            };
            return Some(apply(self, beyond));
        }
        None
    }

    fn move_selection_block(&self, forward: bool) -> Option<Selection> {
        let boundary = self.side_boundary(forward)?;
        self.find_from(boundary, forward, false)
    }

    fn side_boundary(&self, forward: bool) -> Option<usize> {
        match &self.selection {
            Selection::Cells(cells) => {
                let map = self.doc.table(&cells.table)?;
                let cell = map.cell(&cells.head)?;
                if forward {
                    cell.blocks.last().map(|b| b + 1)
                } else {
                    cell.blocks.first().copied()
                }
            }
            Selection::Node { pos, .. } if self.doc.is_block(*pos) => {
                let run = self.node_selection_blocks()?;
                Some(if forward { run.end } else { run.start })
            }
            Selection::All { .. } => Some(if forward { self.doc.block_count() } else { 0 }),
            Selection::Gap { pos, .. } => self.gap_boundary(*pos),
            Selection::Text { .. } | Selection::Node { .. } => {
                let side = if forward {
                    self.selection.to()
                } else {
                    self.selection.from()
                };
                let index = self.caret_block(side).index;
                Some(if forward { index + 1 } else { index })
            }
        }
    }

    pub(crate) fn end_of_textblock_horizontal(&self, pos: usize, forward: bool) -> bool {
        let text = self.caret_block(pos).text_range();
        if forward {
            pos == text.end
        } else {
            pos == text.start
        }
    }

    pub(crate) fn select_node(&mut self, pos: usize, level: Option<usize>) -> CommandStep {
        if let Some(level) = level {
            return match self.selectable_container(pos, level) {
                Some(container) => apply(self, Selection::container(&container)),
                None => CommandStep::rejected(Rejection::NotThisHandler),
            };
        }
        if self.is_selectable_atom_at(pos) {
            return apply(self, Selection::node(pos));
        }
        match self.selectable_inline_at(pos) {
            Some(node) => apply(self, Selection::inline(&node)),
            None => CommandStep::rejected(Rejection::NotThisHandler),
        }
    }

    fn carriage_return_before(&self, pos: usize) -> bool {
        let block = self.caret_block(pos);
        let text = block.text_range();
        pos > text.start
            && self
                .doc
                .block_text(block.index)
                .unwrap_or_default()
                .chars()
                .nth(pos - 1 - text.start)
                == Some('\r')
    }

    fn neighbor(&self, head: usize, forward: bool) -> Neighbor {
        let pos = if forward {
            head
        } else {
            match head.checked_sub(1) {
                Some(pos) => pos,
                None => return Neighbor::Text,
            }
        };
        let block = self.caret_block(head);
        let text = block.text_range();
        if pos < text.start || pos >= text.end {
            return Neighbor::Text;
        }
        if self.doc.is_atom_at(pos) {
            return Neighbor::Atom;
        }
        let chars = self.doc.block_text(block.index).unwrap_or_default();
        match chars.chars().nth(pos - text.start) {
            Some('\n') => Neighbor::Unselectable,
            _ => Neighbor::Text,
        }
    }
}
