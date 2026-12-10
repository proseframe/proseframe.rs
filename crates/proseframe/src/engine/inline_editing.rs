use std::collections::BTreeSet;

use crate::model::{
    DeleteFromOutside, InlineRef, InlineSpec, InnerEdge, InstanceId, ModelError, OnSplit,
    PositionedBlock, Range, Result, TokenRole,
};

use crate::engine::command::{CommandStep, Granularity};
use crate::engine::editor::Editor;
use crate::engine::segmentation;
use crate::engine::selection::Selection;
use crate::engine::stops::Stops;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InlineSplit {
    pub(crate) at: usize,
    pub(crate) nodes: Vec<InstanceId>,
    pub(crate) into_node: bool,
}

impl InlineSplit {
    pub(crate) fn caret(&self) -> usize {
        self.at + 1 + 2 * self.nodes.len() + usize::from(self.into_node)
    }
}

impl Editor {
    fn inline_spec(&self, node: &InlineRef) -> Option<InlineSpec> {
        self.doc.schema().inline(node.family()).cloned()
    }

    pub(crate) fn delete_beside_inline(
        &mut self,
        block: &PositionedBlock,
        p: usize,
        granularity: Granularity,
        forward: bool,
    ) -> Result<Option<CommandStep>> {
        if !self.doc.schema().has_inlines() {
            return Ok(None);
        }
        let text = block.text_range();
        let edge = if forward { text.end } else { text.start };
        let q = {
            let hidden = self.hidden();
            let stops = Stops::new(&self.doc, Some(&hidden));
            let mut q = p;
            if forward {
                while q < text.end && stops.folds(q) {
                    q += 1;
                }
            } else {
                while q > text.start && stops.folds(q - 1) {
                    q -= 1;
                }
            }
            q
        };
        if q == edge {
            if q == p {
                return Ok(None);
            }
            return if forward {
                self.delete_at_block_end(block).map(Some)
            } else {
                self.backspace_at_block_start(block).map(Some)
            };
        }
        let c = if forward { q } else { q - 1 };
        if let Some(token) = self.doc.inline_token_at(c)
            && token.paired
            && let Some(node) = self.doc.inline(&token.id)
        {
            let outside = (token.role == TokenRole::Close) != forward;
            return if outside {
                self.delete_from_outside(&node, granularity, forward)
                    .map(Some)
            } else {
                self.delete_at_inner_edge(&node, forward).map(Some)
            };
        }
        if self.doc.is_atom_at(c)
            && !self.doc.inline_at(c).is_empty()
            && self.is_selectable_atom_at(c)
        {
            self.move_selection(Selection::node(c));
            return Ok(Some(CommandStep::scroll()));
        }
        let range = self.unit_beside(block, q, granularity, forward);
        let range = self.doc.fit_inline_deletion(range)?;
        let across = self.marks_across(range);
        self.doc.delete(range)?;
        let caret = if forward { p } else { range.start + (p - q) };
        self.move_selection(Selection::caret(caret));
        self.ensure_marks(across);
        Ok(Some(CommandStep::scroll()))
    }

    fn unit_beside(
        &self,
        block: &PositionedBlock,
        q: usize,
        granularity: Granularity,
        forward: bool,
    ) -> Range {
        let start = block.range.start + 1;
        let off = q - start;
        let text = match granularity {
            Granularity::Grapheme => self.doc.block_text(block.index).unwrap_or_default(),
            Granularity::Word => self.word_text(block.index),
        };
        let len = text.chars().count();
        let is_token = |t: usize| self.doc.inline_token_at(t).is_some();
        if forward {
            let to = match granularity {
                Granularity::Grapheme => segmentation::next_grapheme(&text, off),
                Granularity::Word => segmentation::next_word_end(&text, off),
            }
            .unwrap_or(len);
            let to = (q..start + to).find(|&t| is_token(t)).unwrap_or(start + to);
            Range::new(q, to.max(q + 1))
        } else {
            let from = match granularity {
                Granularity::Grapheme => segmentation::prev_grapheme(&text, off),
                Granularity::Word => segmentation::prev_word_start(&text, off),
            }
            .unwrap_or(0);
            let from = (start + from..q)
                .rev()
                .find(|&t| is_token(t))
                .map_or(start + from, |t| t + 1);
            Range::new(from.min(q - 1), q)
        }
    }

    fn delete_from_outside(
        &mut self,
        node: &InlineRef,
        granularity: Granularity,
        forward: bool,
    ) -> Result<CommandStep> {
        let Some(spec) = self.inline_spec(node) else {
            return self.delete_inline_node(node);
        };
        let in_node = !self.doc.inline_at(node.open).is_empty();
        let select = match spec.delete_from_outside {
            DeleteFromOutside::StepIn => {
                let inside = if forward { node.open + 1 } else { node.close };
                let block = self.caret_block(inside);
                let step = self.delete_beside_inline(&block, inside, granularity, forward)?;
                return Ok(step.unwrap_or_else(CommandStep::done));
            }
            DeleteFromOutside::SelectNode => true,
            _ => in_node,
        };
        if select && spec.selectable {
            self.move_selection(Selection::inline(node));
            return Ok(CommandStep::scroll());
        }
        self.delete_inline_node(node)
    }

    fn delete_inline_node(&mut self, node: &InlineRef) -> Result<CommandStep> {
        let range = self.doc.fit_inline_deletion(node.range())?;
        self.doc.delete(range)?;
        self.move_selection(Selection::caret(range.start));
        Ok(CommandStep::scroll())
    }

    fn delete_at_inner_edge(&mut self, node: &InlineRef, forward: bool) -> Result<CommandStep> {
        let Some(spec) = self.inline_spec(node) else {
            return Ok(CommandStep::done());
        };
        match spec.delete_at_inner_edge {
            InnerEdge::SelectNode if spec.selectable => {
                self.move_selection(Selection::inline(node));
                Ok(CommandStep::scroll())
            }
            InnerEdge::Unwrap => {
                self.doc.check_inline_unwrap(node)?;
                let caret = if forward { node.close - 1 } else { node.open };
                self.doc.unwrap_inline(&node.id)?;
                self.move_selection(Selection::caret(caret));
                Ok(CommandStep::scroll())
            }
            _ => Ok(CommandStep::done()),
        }
    }

    pub(crate) fn inline_split_point(&self, p: usize) -> Result<Option<InlineSplit>> {
        if !self.doc.schema().has_inlines() {
            return Ok(None);
        }
        let holding = self.doc.inline_at(p);
        if holding.is_empty() {
            return Ok(None);
        }
        let on_split = |node: &InlineRef| self.inline_spec(node).map(|spec| spec.on_split);
        if let Some(node) = holding
            .iter()
            .find(|node| on_split(node) == Some(OnSplit::Refuse))
        {
            return Err(ModelError::InlineSplit {
                family: node.family().to_owned(),
                id: node.id.clone(),
            });
        }
        let leaves = holding
            .iter()
            .rev()
            .find(|node| on_split(node) == Some(OnSplit::ExitAfter));
        let (at, cut, into_node) = if let Some(node) = leaves {
            let at = node.close + 1;
            (at, self.doc.inline_at(at), false)
        } else if let [only] = &holding[..]
            && only.content().is_empty()
            && only.close + 1 < self.caret_block(p).range.end
        {
            (only.open, Vec::new(), true)
        } else {
            (p, holding, false)
        };
        if let Some(node) = cut
            .iter()
            .find(|node| !self.doc.inline_split_fits(node, at))
        {
            return Err(ModelError::InlineContent {
                family: node.family().to_owned(),
                id: Some(node.id.clone()),
            });
        }
        Ok(Some(InlineSplit {
            at,
            nodes: cut.into_iter().map(|node| node.id).collect(),
            into_node,
        }))
    }

    pub(crate) fn selected_inline_node(&self) -> Option<InlineRef> {
        let Selection::Node {
            pos, level: None, ..
        } = self.selection
        else {
            return None;
        };
        let token = self.doc.inline_token_at(pos)?;
        if !token.paired || token.role != TokenRole::Open {
            return None;
        }
        self.doc.inline(&token.id).filter(|node| node.open == pos)
    }

    pub(crate) fn separate_cut_inline(&mut self) -> Result<()> {
        let cut = self.doc.take_inline_splits();
        if cut.is_empty() {
            return Ok(());
        }
        let spanning: Vec<InstanceId> = cut
            .into_iter()
            .filter(|id| self.doc.inline(id).is_none() && self.spans_blocks(id))
            .collect();
        if spanning.is_empty() {
            return Ok(());
        }
        for id in &spanning {
            let refuses = self
                .doc
                .schema()
                .inline(id.family())
                .is_some_and(|spec| spec.on_split != OnSplit::Split);
            if refuses {
                return Err(ModelError::InlineSplit {
                    family: id.family().to_owned(),
                    id: id.clone(),
                });
            }
        }
        let made = self.doc.separate_split_inline(&spanning)?;
        let halves: BTreeSet<&InstanceId> = spanning
            .iter()
            .chain(made.iter().map(|(_, new)| new))
            .collect();
        for id in halves {
            if let Some(node) = self.doc.inline(id)
                && !self.doc.inline_content_valid(&node)
            {
                return Err(ModelError::InlineContent {
                    family: node.family().to_owned(),
                    id: Some(node.id.clone()),
                });
            }
        }
        Ok(())
    }

    fn spans_blocks(&self, id: &InstanceId) -> bool {
        let cache = &self.doc.cache;
        let tokens = cache.inline_trees().tokens_of(id);
        tokens
            .open
            .zip(tokens.close)
            .is_some_and(|(open, close)| cache.block_index_at(open) < cache.block_index_at(close))
    }
}
