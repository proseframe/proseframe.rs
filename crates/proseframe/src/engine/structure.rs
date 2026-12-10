//! Structural and inline commands added for ProseMirror / TipTap parity:
//! hard breaks, block-type toggles, lift, join, select-parent, exit-code,
//! links and case transforms.
//!
//! These sit beside [`crate::engine::editing`] (which holds the original phase 2
//! commands) rather than inside it, so the parity surface is easy to find.
//! Everything here goes through the same `CommandStep` protocol: a
//! [`crate::engine::Rejection`] when the surface or the document state does not
//! permit the command, never a panic.

use crate::model::{Block, Mark, Range, Result, builtin};

use crate::engine::blocks;
use crate::engine::command::Case;
use crate::engine::command::CommandStep;
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::paste::Fit;
use crate::engine::selection::Selection;

enum CodeBlockArrow {
    Opens,
    Steps(usize),
    Exits,
}

impl Editor {
    pub(crate) fn insert_line_break(&mut self) -> Result<CommandStep> {
        let block = self.caret_block(self.selection.head());
        if blocks::is_code_like(self.doc.schema(), &block.block) {
            return self.exit_code();
        }
        self.insert_text("\n")
    }

    pub(crate) fn insert_block_node(&mut self, block: Block) -> Result<CommandStep> {
        if self.doc.validate_block(&block).is_err() || !self.config.allows_block(&block) {
            return Ok(CommandStep::Rejected(Rejection::BlockTypeNotAllowed(block)));
        }
        self.grouped(|ed| {
            if ed.selected_block_node() {
                if !ed.replace_selected_block_node()? {
                    return Ok(CommandStep::done());
                }
            } else if let Some(CommandStep::Rejected(r)) = ed.open_block_at_gap()? {
                return Ok(CommandStep::Rejected(r));
            }
            let range = ed.selected_range();
            if !range.is_empty() {
                let caret = ed.delete_range(range)?;
                ed.move_selection(crate::engine::selection::Selection::caret(caret));
            }
            let start = ed.selection.head();
            let content = [crate::engine::clipboard::FragmentBlock {
                block,
                runs: Vec::new(),
            }];
            let pasted = ed.paste_content(start, &content, &[], &[], Fit::Content)?;
            let mut end = pasted.caret;
            if let Some(node) = ed.doc.block(pasted.last)
                && !ed.followed_in_its_parent(&node)
            {
                let schema = ed.doc.schema();
                let mut after = crate::engine::blocks::default_block(schema);
                after.parents = node.block.parents.clone();
                let after = crate::engine::blocks::keep_cell(schema, &node.block, after);
                let after = crate::engine::blocks::not_cell_start(after);
                ed.doc.split_block(node.range.end, after)?;
                end = node.range.end + 1;
            }
            ed.move_selection(crate::engine::selection::Selection::caret(end));
            Ok(CommandStep::scroll())
        })
    }

    fn followed_in_its_parent(&self, node: &crate::model::PositionedBlock) -> bool {
        fn cell(b: &Block) -> (Option<&str>, Option<&str>, Option<&str>) {
            (b.cell_table(), b.cell_row(), b.cell_col())
        }
        self.doc.block(node.index + 1).is_some_and(|next| {
            next.block.parents.starts_with(&node.block.parents)
                && (!node.block.is_cell() || cell(&next.block) == cell(&node.block))
        })
    }

    pub(crate) fn block_type_gate(&self, wanted: &Block) -> std::result::Result<(), Rejection> {
        if self.doc.validate_block(wanted).is_err() || !self.config.allows_block(wanted) {
            return Err(Rejection::BlockTypeNotAllowed(wanted.clone()));
        }
        Ok(())
    }

    pub(crate) fn toggle_block_type(&mut self, wanted: Block) -> Result<CommandStep> {
        if blocks::is_list_item(self.doc.schema(), &wanted) {
            let name = wanted.type_name.clone();
            return self.toggle_list(&name);
        }
        if let Err(reason) = self.block_type_gate(&wanted) {
            return Ok(CommandStep::Rejected(reason));
        }
        if !wanted.parents.is_empty() {
            return self.toggle_wrap(wanted);
        }
        let touched = self.blocks_touched(self.selection.range());
        let schema = self.doc.schema();
        let all_already = self.all_already_over(self.selection.range(), &wanted);
        let target_is_paragraph =
            all_already || wanted.type_name == self.doc.schema().default_block_name();
        let tree = self.tree();
        let fixed = |index: usize| !target_is_paragraph && tree.is_item_block(index);
        let applicable = touched.iter().any(|b| {
            !tree.is_atom(b.index)
                && !fixed(b.index)
                && !blocks::is_already(schema, &b.block, &wanted)
        });
        let indices: Vec<usize> = self
            .touched_indices()
            .into_iter()
            .filter(|&i| !applicable || !fixed(i))
            .collect();
        self.grouped(|ed| {
            ed.retype_each(&indices, false, |ed, info| {
                let schema = ed.document().schema();
                Some(if all_already {
                    blocks::toggled_off(schema, &info.block, &wanted)
                } else {
                    blocks::toggled_on(schema, &info.block, &wanted)
                })
            })?;
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn lift(&mut self) -> Result<CommandStep> {
        let (indices, in_list) = match self.decide_lift()? {
            Ok(plan) => plan,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        if in_list {
            self.grouped(|ed| ed.lift_items(&indices))?;
            return Ok(CommandStep::done());
        }
        self.grouped(|ed| ed.retype_each(&indices, true, lifted_out))?;
        Ok(CommandStep::done())
    }

    pub(crate) fn decide_lift(&self) -> Result<std::result::Result<(Vec<usize>, bool), Rejection>> {
        if let Some(items) = self.list_items_to_lift() {
            if !self.would_retype_any(&items, crate::engine::editing::lifted_item)? {
                return Ok(Err(Rejection::NothingToLift));
            }
            return Ok(Ok((items, true)));
        }
        let indices = self.touched_indices();
        if !self.would_retype_any(&indices, lifted_out)? {
            return Ok(Err(Rejection::NothingToLift));
        }
        Ok(Ok((indices, false)))
    }

    pub(crate) fn join_up(&mut self) -> Result<CommandStep> {
        self.join_toward(false)
    }

    pub(crate) fn join_down(&mut self) -> Result<CommandStep> {
        self.join_toward(true)
    }

    fn join_toward(&mut self, forward: bool) -> Result<CommandStep> {
        if self.selection.node_pos().is_some() || self.cell_selection().is_some() {
            return Ok(CommandStep::Rejected(Rejection::NothingToJoin));
        }
        let range = self.selection.range();
        let pos = if forward { range.end } else { range.start };
        let block = self.caret_block(pos);
        let tree = self.tree();
        if tree.is_atom(block.index) {
            return Ok(CommandStep::Rejected(Rejection::NothingToJoin));
        }
        let Some((_, before, after)) = tree.join_point(block.index, forward) else {
            return Ok(CommandStep::Rejected(Rejection::NothingToJoin));
        };
        let selection = self.selection.clone();
        if !self.join_nodes(&tree, &before, &after, 1)? {
            return Ok(CommandStep::Rejected(Rejection::NothingToJoin));
        }
        self.move_selection(selection);
        Ok(CommandStep::scroll())
    }

    pub(crate) fn select_parent_block(&mut self) -> CommandStep {
        use crate::engine::tree::Kind;
        if let Some(node) = self.parent_inline() {
            self.move_selection(Selection::inline(&node));
            return CommandStep::scroll();
        }
        let tree = self.tree();
        let range = self.selection.range();
        let (first, last, exact) = match &self.selection {
            Selection::Node { pos, .. } if self.doc.is_block(*pos) => {
                let run = self
                    .node_selection_blocks()
                    .expect("a node selection of a block node");
                (run.start, run.end - 1, true)
            }
            Selection::Node { pos, .. } => {
                let index = self.caret_block(*pos).index;
                (index, index, false)
            }
            Selection::Cells(cells) => {
                let Some(head) = self
                    .doc
                    .table(&cells.table)
                    .and_then(|map| map.cell(&cells.head).cloned())
                    .and_then(|cell| cell.blocks.first().copied())
                else {
                    return CommandStep::done();
                };
                let Some(cell) = tree
                    .ancestors(head)
                    .into_iter()
                    .find(|node| matches!(node.kind, Kind::Cell { .. }))
                else {
                    return CommandStep::done();
                };
                return self.select_tree_node(&cell);
            }
            Selection::All { .. } | Selection::Gap { .. } => return CommandStep::done(),
            Selection::Text { .. } => {
                let last = self.caret_block(range.end).index;
                let ends_block = self
                    .doc
                    .block(last)
                    .is_some_and(|info| range.end == info.range.end);
                let first = if self.doc.is_block(range.start) {
                    Some(self.doc.block_at(range.start).index)
                } else if range.start <= 1 {
                    Some(0)
                } else {
                    None
                };
                match first {
                    Some(first) if ends_block => (first, last, true),
                    _ => (self.caret_block(range.start).index, last, false),
                }
            }
        };
        if exact {
            let path = tree.ancestors(first);
            if let Some(depth) = (0..path.len())
                .rev()
                .find(|&d| path[d].start == first && path[d].end == last + 1)
            {
                if depth <= 1 {
                    return CommandStep::done();
                }
                return self.select_tree_node(&path[depth - 1].clone());
            }
        }
        let (a, b) = (tree.ancestors(first), tree.ancestors(last));
        let shared = (0..a.len().min(b.len()))
            .take_while(|&d| a[d] == b[d])
            .last()
            .unwrap_or(0);
        if shared == 0 {
            return CommandStep::done();
        }
        self.select_tree_node(&a[shared].clone())
    }

    fn parent_inline(&self) -> Option<crate::model::InlineRef> {
        let (from, to) = match self.selection {
            Selection::Text { .. } => (self.selection.from(), self.selection.to()),
            Selection::Node {
                pos,
                level: None,
                end,
            } if !self.doc.is_block(pos) => (pos, end),
            _ => return None,
        };
        let schema = self.doc.schema();
        self.doc.inline_at(from).into_iter().find(|node| {
            node.holds(to)
                && schema
                    .inline(node.family())
                    .is_some_and(|spec| spec.selectable)
        })
    }

    pub(crate) fn exit_code(&mut self) -> Result<CommandStep> {
        let block = self.caret_block(self.selection.head());
        let schema = self.doc.schema();
        if !blocks::is_code_like(schema, &block.block)
            || self.caret_block(self.selection.anchor()).index != block.index
        {
            return Ok(CommandStep::Rejected(Rejection::NotInCodeBlock));
        }
        let after = blocks::default_block(schema).with_parents(block.block.parents.clone());
        let after = blocks::keep_cell(schema, &blocks::continuation(&block.block), after);
        if !self.config.allows_block(&after) {
            return Ok(CommandStep::Rejected(Rejection::BlockTypeNotAllowed(after)));
        }
        self.grouped(|ed| {
            let end = block.range.end;
            ed.doc.split_block(end, after)?;
            ed.move_selection(Selection::caret(end + 1));
            Ok(CommandStep::scroll())
        })
    }

    fn code_block_arrow_plan(
        &self,
        direction: crate::engine::command::Direction,
    ) -> Option<CodeBlockArrow> {
        let Selection::Text { head, .. } = self.selection else {
            return None;
        };
        if !self.selection.is_collapsed() {
            return None;
        }
        let block = self.caret_block(head);
        if !blocks::is_code_like(self.doc.schema(), &block.block) {
            return None;
        }
        let text = block.text_range();
        match direction {
            crate::engine::command::Direction::Backward => {
                (head == text.start && block.index == 0 && block.block.parents.is_empty())
                    .then_some(CodeBlockArrow::Opens)
            }
            crate::engine::command::Direction::Forward => {
                if head != text.end {
                    return None;
                }
                let tree = self.tree();
                let ancestors = tree.ancestors(block.index);
                let parent = &ancestors[ancestors.len() - 2];
                Some(if parent.end > block.index + 1 {
                    CodeBlockArrow::Steps(block.index + 1)
                } else {
                    CodeBlockArrow::Exits
                })
            }
        }
    }

    pub(crate) fn code_block_arrow_writes(
        &self,
        direction: crate::engine::command::Direction,
    ) -> bool {
        matches!(
            self.code_block_arrow_plan(direction),
            Some(CodeBlockArrow::Opens | CodeBlockArrow::Exits)
        )
    }

    pub(crate) fn code_block_arrow(
        &mut self,
        direction: crate::engine::command::Direction,
    ) -> Result<Option<CommandStep>> {
        match self.code_block_arrow_plan(direction) {
            None => Ok(None),
            Some(CodeBlockArrow::Opens) => {
                let paragraph = blocks::default_block(self.doc.schema());
                if !self.config.allows_block(&paragraph) {
                    return Ok(Some(CommandStep::Rejected(Rejection::BlockTypeNotAllowed(
                        paragraph,
                    ))));
                }
                self.grouped(|ed| {
                    ed.doc.insert_block_at_start(paragraph)?;
                    ed.move_selection(Selection::caret(1));
                    Ok(Some(CommandStep::scroll()))
                })
            }
            Some(CodeBlockArrow::Steps(next)) => {
                let near = self.near_boundary(next, true);
                self.move_selection(near);
                Ok(Some(CommandStep::scroll()))
            }
            Some(CodeBlockArrow::Exits) => self.exit_code().map(Some),
        }
    }

    fn link_range(&self) -> Range {
        let range = self.selection.range();
        let block = self.caret_block(range.start);
        let Some(runs) = self.doc.block_runs(block.index) else {
            return range;
        };
        let mut start = range.start;
        let mut end = range.end;
        let mut p = block.range.start + 1;
        for run in runs.iter() {
            let r = Range::new(p, p + run.len());
            let linked = run.formatting.iter().any(is_link);
            if linked && (r.contains(range.start) || (range.start == r.end && range.is_empty())) {
                start = start.min(r.start);
            }
            if linked && (r.contains(range.end) || range.end == r.end) {
                end = end.max(r.end);
            }
            p = r.end;
        }
        Range::new(start.min(end), end)
    }

    fn links_in(&self, range: Range) -> Vec<Mark> {
        let mut out: Vec<Mark> = Vec::new();
        for (_, run) in self.clipped_runs(range) {
            for mark in &run.formatting {
                if is_link(mark) && !out.contains(mark) {
                    out.push(mark.clone());
                }
            }
        }
        out
    }

    pub(crate) fn decide_set_link(&self, href: &str) -> std::result::Result<Range, Rejection> {
        if !self.config.formatting {
            return Err(Rejection::FormattingDisabled);
        }
        if href.is_empty() {
            return Err(Rejection::NoLinkTarget);
        }
        let protocols = self.document().schema().link_protocols();
        if !crate::engine::paste_rules::is_allowed_uri(href, protocols) {
            return Err(Rejection::LinkTargetNotAllowed);
        }
        let range = self.link_range();
        if range.is_empty() {
            return Err(Rejection::NothingSelected);
        }
        Ok(range)
    }

    pub(crate) fn set_link(&mut self, href: &str) -> Result<CommandStep> {
        let range = match self.decide_set_link(href) {
            Ok(range) => range,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        if self.clipped_runs(range).is_empty() {
            return Ok(CommandStep::done());
        }
        let existing = self.links_in(range);
        let link = Mark::with_attr(builtin::LINK, "href", href);
        self.grouped(|ed| {
            for mark in &existing {
                ed.doc.set_mark(range, mark, false)?;
            }
            ed.doc.set_mark(range, &link, true)?;
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn decide_unset_link(&self) -> std::result::Result<(), Rejection> {
        if !self.config.formatting {
            return Err(Rejection::FormattingDisabled);
        }
        Ok(())
    }

    pub(crate) fn unset_link(&mut self) -> Result<CommandStep> {
        if let Err(reason) = self.decide_unset_link() {
            return Ok(CommandStep::Rejected(reason));
        }
        let range = self.link_range();
        let existing = self.links_in(range);
        if existing.is_empty() {
            return Ok(CommandStep::done());
        }
        self.grouped(|ed| {
            for mark in &existing {
                ed.doc.set_mark(range, mark, false)?;
            }
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn toggle_link(&mut self, href: &str) -> Result<CommandStep> {
        match self.decide_toggle_link(href) {
            Err(reason) => Ok(CommandStep::Rejected(reason)),
            Ok(None) => self.unset_link(),
            Ok(Some(href)) => self.set_link(&href),
        }
    }

    pub(crate) fn decide_toggle_link(
        &self,
        href: &str,
    ) -> std::result::Result<Option<String>, Rejection> {
        if !self.config.formatting {
            return Err(Rejection::FormattingDisabled);
        }
        let protocols = self.document().schema().link_protocols();
        if !href.is_empty() && !crate::engine::paste_rules::is_allowed_uri(href, protocols) {
            return Err(Rejection::LinkTargetNotAllowed);
        }
        let range = self.link_range();
        if !range.is_empty() {
            let runs = self.clipped_runs(range);
            let all_linked = !runs.is_empty()
                && runs
                    .iter()
                    .all(|(_, run)| run.formatting.iter().any(is_link));
            if all_linked {
                return Ok(None);
            }
        }
        let href = if !href.is_empty() {
            href.to_owned()
        } else {
            let text: String = self
                .clipped_runs(range)
                .into_iter()
                .map(|(_, run)| run.text)
                .collect();
            infer_href(text.trim()).ok_or(Rejection::NoLinkTarget)?
        };
        self.decide_set_link(&href)?;
        Ok(Some(href))
    }

    pub(crate) fn transform_case(&mut self, case: Case) -> Result<CommandStep> {
        let range = self.selection.range();
        if range.is_empty() {
            return Ok(CommandStep::Rejected(Rejection::NothingSelected));
        }
        let runs = self.clipped_runs(range);
        let mut changed = false;
        let mut plan: Vec<(Range, String)> = Vec::new();
        let mut at_start = true;
        let mut prev_end: Option<usize> = None;
        for (r, run) in &runs {
            if prev_end.is_some_and(|end| end != r.start) {
                at_start = true;
            }
            prev_end = Some(r.end);
            if run.atom().is_some() {
                continue;
            }
            let next = recase(&run.text, case, &mut at_start);
            if next != run.text && next.chars().count() == run.text.chars().count() {
                changed = true;
            }
            let next = if next.chars().count() == run.text.chars().count() {
                next
            } else {
                run.text.clone()
            };
            plan.push((*r, next));
        }
        if !changed {
            return Ok(CommandStep::done());
        }
        let selection = self.selection.clone();
        self.grouped(|ed| {
            for (r, text) in &plan {
                ed.doc.respell(*r, text)?;
            }
            ed.move_selection(selection);
            Ok(CommandStep::done())
        })
    }
}

fn is_link(mark: &Mark) -> bool {
    mark.name == builtin::LINK
}

fn recase(text: &str, case: Case, at_start: &mut bool) -> String {
    match case {
        Case::Upper => text.to_uppercase(),
        Case::Lower => text.to_lowercase(),
        Case::Title => {
            let mut out = String::with_capacity(text.len());
            for c in text.chars() {
                if *at_start {
                    out.extend(c.to_uppercase());
                } else {
                    out.extend(c.to_lowercase());
                }
                *at_start = !c.is_alphanumeric();
            }
            out
        }
    }
}

pub(crate) fn infer_href(text: &str) -> Option<String> {
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    for scheme in ["http://", "https://", "mailto:", "ftp://"] {
        if lower.starts_with(scheme) {
            return Some(text.to_owned());
        }
    }
    if text.contains('@') && text.contains('.') && !text.starts_with('@') {
        return Some(format!("mailto:{text}"));
    }
    let host = text.split('/').next().unwrap_or(text);
    if host.contains('.') && !host.starts_with('.') && !host.ends_with('.') {
        return Some(format!("https://{text}"));
    }
    None
}

fn lifted_out(ed: &Editor, info: &crate::model::PositionedBlock) -> Option<Block> {
    let schema = ed.document().schema();
    if info.block.parents.is_empty() && !blocks::is_list_item(schema, &info.block) {
        return None;
    }
    Some(blocks::lifted(schema, &info.block))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recased(text: &str, case: Case) -> String {
        recase(text, case, &mut true)
    }

    #[test]
    fn recases() {
        assert_eq!(recased("hello world", Case::Upper), "HELLO WORLD");
        assert_eq!(recased("HELLO", Case::Lower), "hello");
        assert_eq!(recased("hello wide world", Case::Title), "Hello Wide World");
        assert_eq!(recased("o'neill", Case::Title), "O'Neill");
    }

    #[test]
    fn title_case_carries_the_word_across_calls() {
        let mut at_start = true;
        let first = recase("hel", Case::Title, &mut at_start);
        let second = recase("lo world", Case::Title, &mut at_start);
        assert_eq!(format!("{first}{second}"), "Hello World");
    }

    #[test]
    fn infers_hrefs() {
        assert_eq!(
            infer_href("https://a.test/x").as_deref(),
            Some("https://a.test/x")
        );
        assert_eq!(
            infer_href("example.com").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(infer_href("a@b.test").as_deref(), Some("mailto:a@b.test"));
        assert_eq!(infer_href("not a url"), None);
        assert_eq!(infer_href("plain"), None);
        assert_eq!(infer_href(""), None);
    }
}
