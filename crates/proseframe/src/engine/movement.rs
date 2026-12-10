//! Selection and movement commands.

use std::collections::BTreeSet;

use crate::model::{Range, Result};

use crate::engine::command::{CommandStep, Direction, MoveUnit, TextUnit};
use crate::engine::config::Rejection;
use crate::engine::drawn::{DrawnKind, TextEnd};
use crate::engine::editor::Editor;
use crate::engine::segmentation;
use crate::engine::selection::{Collapse, Selection};
use crate::engine::stops::Walked;

impl Editor {
    pub(crate) fn move_to(&mut self, pos: usize, extend: bool) -> CommandStep {
        self.move_to_end(TextEnd::at(pos), extend)
    }

    pub(crate) fn move_to_end(&mut self, end: TextEnd, extend: bool) -> CommandStep {
        let len = self.doc.len();
        let pos = crate::engine::selection::clamp_position(end.pos, len);
        let anchor = if extend {
            self.selection.anchor_end()
        } else {
            TextEnd::new(pos, end.inner)
        };
        let head = self.selection.head_end();
        let bias = TextEnd::new(pos, end.inner) >= head;
        let drawn = self.drawn();
        let at_end = |at: TextEnd| -> TextEnd {
            match drawn.at(at.pos) {
                Some(run)
                    if run.kind != DrawnKind::Text && at.inner > 0 && at.inner < run.len() =>
                {
                    drawn.nearer_edge(at)
                }
                _ => drawn.clamp(at),
            }
        };
        let selection = self.between(
            crate::engine::selection::clamp_position(anchor.pos, len),
            pos,
            Some(bias),
        );
        let anchor = if selection.anchor() == anchor.pos {
            at_end(anchor)
        } else {
            TextEnd::at(selection.anchor())
        };
        let head = if selection.head() == pos {
            at_end(TextEnd::new(pos, end.inner))
        } else {
            TextEnd::at(selection.head())
        };
        let selection = self.on_stops(Selection::ends(anchor, head), Some(bias));
        self.move_selection(selection);
        CommandStep::scroll()
    }

    pub(crate) fn mark_to_exit(
        &self,
    ) -> Option<(crate::model::Mark, BTreeSet<crate::model::Mark>)> {
        let pos = self.selection.head();
        if !self.selection.is_collapsed() || pos != self.caret_block(pos).range.end {
            return None;
        }
        let schema = self.doc.schema();
        let marks = self.marks_at_caret(pos);
        let mark = marks
            .iter()
            .find(|mark| schema.exitable_for(&mark.name))
            .cloned()?;
        Some((mark, marks))
    }

    fn handle_mark_exit(&mut self) -> Result<Option<CommandStep>> {
        let Some((mark, mut stored)) = self.mark_to_exit() else {
            return Ok(None);
        };
        stored.remove(&mark);
        self.stored_marks = Some(stored);
        self.insert_text(" ").map(Some)
    }

    pub(crate) fn select_textblock_side(&mut self, end: bool) -> CommandStep {
        let pos = match &self.selection {
            Selection::Text { .. } => {
                if end {
                    self.selection.to()
                } else {
                    self.selection.from()
                }
            }
            Selection::Node {
                pos, level: None, ..
            } if !self.doc.is_block(*pos) => *pos,
            Selection::Node { .. }
            | Selection::Cells(_)
            | Selection::All { .. }
            | Selection::Gap { .. } => {
                return CommandStep::Rejected(Rejection::NotThisHandler);
            }
        };
        let text = self.caret_block(pos).text_range();
        let side = if end { text.end } else { text.start };
        self.move_selection(Selection::caret(side));
        CommandStep::scroll()
    }

    pub(crate) fn move_by(
        &mut self,
        unit: MoveUnit,
        direction: Direction,
        extend: bool,
    ) -> Result<CommandStep> {
        if unit == MoveUnit::Grapheme
            && direction == Direction::Forward
            && !extend
            && let Some(step) = self.handle_mark_exit()?
        {
            return Ok(step);
        }
        if unit == MoveUnit::Grapheme
            && let Some(step) = self.table_arrow(
                crate::model::tablemap::Axis::Horizontal,
                direction,
                extend,
                false,
            )
        {
            return Ok(step);
        }
        if unit == MoveUnit::Grapheme
            && !extend
            && let Some(step) =
                self.gap_arrow(crate::model::tablemap::Axis::Horizontal, direction, false)
        {
            return Ok(step);
        }
        let forward = direction == Direction::Forward;
        if unit == MoveUnit::Grapheme
            && (self.doc.schema().has_inlines() || self.draws_in_block_of(self.selection.head()))
        {
            let sel = self.selection.clone();
            match self.walk(&sel, forward, extend) {
                Some(Walked::To(selection)) => {
                    self.move_selection(selection);
                    return Ok(CommandStep::scroll());
                }
                Some(Walked::Leaves(edge)) if edge != sel.head() => {
                    let head = self.arrival(self.step(edge, unit, direction), forward);
                    let anchor = if extend { sel.anchor_end() } else { head };
                    let selection = self.on_stops(Selection::ends(anchor, head), Some(forward));
                    self.move_selection(selection);
                    return Ok(CommandStep::scroll());
                }
                _ => {}
            }
        }
        if unit == MoveUnit::Grapheme
            && let Some(step) = self.select_horizontally(direction, extend)
        {
            return Ok(step);
        }
        let sel = self.selection.clone();
        if let Selection::Gap { .. } = sel {
            return Ok(CommandStep::done());
        }
        if !extend && !sel.is_collapsed() && unit == MoveUnit::Grapheme {
            let next = match direction {
                Direction::Backward => sel.collapsed(Collapse::ToStart),
                Direction::Forward => sel.collapsed(Collapse::ToEnd),
            };
            self.move_selection(next);
            return Ok(CommandStep::scroll());
        }
        let head = self.step_end(sel.head_end(), unit, direction);
        let anchor = if extend { sel.anchor_end() } else { head };
        let selection = self.on_stops(Selection::ends(anchor, head), Some(forward));
        self.move_selection(selection);
        Ok(CommandStep::scroll())
    }

    pub(crate) fn draws_in_block_of(&self, pos: usize) -> bool {
        if !self.hiding.draws() {
            return false;
        }
        let drawn = self.drawn_around(pos, pos);
        if drawn.runs().is_empty() {
            return false;
        }
        let block = self.caret_block(pos);
        let text = block.text_range();
        !drawn.within(text).is_empty()
    }

    pub(crate) fn arrival(&self, pos: usize, forward: bool) -> TextEnd {
        if forward {
            TextEnd::at(pos)
        } else {
            TextEnd::new(pos, self.drawn().at(pos).map_or(0, |run| run.len()))
        }
    }

    pub(crate) fn step_end(&self, end: TextEnd, unit: MoveUnit, direction: Direction) -> TextEnd {
        if unit == MoveUnit::Word {
            return self.word_step_end(end, direction);
        }
        self.step_end_once(end, unit, direction)
    }

    fn word_step_end(&self, end: TextEnd, direction: Direction) -> TextEnd {
        let forward = direction == Direction::Forward;
        let first = self.step_end_once(end, MoveUnit::Word, direction);
        let draws = self.hiding.draws() && !self.drawn().runs().is_empty();
        if (!self.doc.schema().has_inlines() && !draws)
            || !self.in_inline_content(end.pos)
            || !self.in_inline_content(first.pos)
        {
            return first;
        }
        let snapped = |at: TextEnd| self.with_stops(|stops| stops.nearest_end(at, forward));
        let here = snapped(end);
        let mut landed = first;
        for _ in 0..self.doc.len() {
            if landed == end || !self.in_inline_content(landed.pos) || snapped(landed) != here {
                return landed;
            }
            let next = self.step_end_once(landed, MoveUnit::Word, direction);
            if next == landed {
                return landed;
            }
            landed = next;
        }
        landed
    }

    fn step_end_once(&self, end: TextEnd, unit: MoveUnit, direction: Direction) -> TextEnd {
        let forward = direction == Direction::Forward;
        if !self.hiding.draws() || self.drawn().runs().is_empty() {
            return TextEnd::at(self.step(end.pos, unit, direction));
        }
        let drawn = self.drawn();
        let len_at = |pos: usize| drawn.at(pos).map_or(0, |run| run.len());
        let end = drawn.clamp(end);
        match unit {
            MoveUnit::Grapheme => {
                let hidden = self.hidden();
                let stops =
                    crate::engine::stops::Stops::new(&self.doc, Some(&hidden)).with_drawn(&drawn);
                match stops.step_in_run(end, forward) {
                    Some(next) => next,
                    None => self.arrival(self.step(end.pos, unit, direction), forward),
                }
            }
            MoveUnit::Word => self
                .drawn_word_step(end, forward)
                .unwrap_or_else(|| self.arrival(self.step(end.pos, unit, direction), forward)),
            MoveUnit::BlockBoundary => {
                let text = self.caret_block(end.pos).text_range();
                if forward && end.pos == text.end && end.inner < len_at(end.pos) {
                    return TextEnd::new(end.pos, len_at(end.pos));
                }
                if !forward && end.pos == text.start && end.inner > 0 {
                    return TextEnd::at(end.pos);
                }
                let pos = self.step(end.pos, unit, direction);
                if forward {
                    TextEnd::new(pos, len_at(pos))
                } else {
                    TextEnd::at(pos)
                }
            }
            MoveUnit::DocumentBoundary => {
                let pos = self.step(end.pos, unit, direction);
                if forward {
                    TextEnd::new(pos, len_at(pos))
                } else {
                    TextEnd::at(pos)
                }
            }
        }
    }

    pub(crate) fn drawn_word_text(&self, index: usize) -> Option<(String, Vec<TextEnd>)> {
        let drawn = self.drawn();
        let block = self.doc.block(index)?;
        let text_range = block.text_range();
        if drawn.within(text_range).is_empty()
            || !self.hidden().block_hiding_in(&self.doc, index).is_empty()
        {
            return None;
        }
        let stored: Vec<char> = self.word_text(index).chars().collect();
        let mut out = String::new();
        let mut gaps = Vec::new();
        for k in 0..=stored.len() {
            let pos = text_range.start + k;
            if let Some(run) = drawn.at(pos) {
                for (i, c) in run.text.chars().enumerate() {
                    gaps.push(TextEnd::new(pos, i));
                    out.push(c);
                }
                gaps.push(TextEnd::new(pos, run.len()));
            } else {
                gaps.push(TextEnd::at(pos));
            }
            if let Some(&c) = stored.get(k) {
                out.push(c);
            }
        }
        Some((out, gaps))
    }

    fn drawn_word_step(&self, end: TextEnd, forward: bool) -> Option<TextEnd> {
        let block = self.caret_block(end.pos);
        let (text, gaps) = self.drawn_word_text(block.index)?;
        let at = gaps.iter().position(|gap| *gap == end)?;
        let last = gaps.len() - 1;
        let len = self.doc.len();
        Some(if forward {
            match segmentation::next_word_end(&text, at) {
                Some(g) => gaps[g],
                None if at < last => gaps[last],
                None => self.arrival((end.pos + 1).min(len), true),
            }
        } else {
            match segmentation::prev_word_start(&text, at) {
                Some(g) => gaps[g],
                None if at > 0 => gaps[0],
                None => self.arrival(end.pos.saturating_sub(1).max(1), false),
            }
        })
    }

    pub(crate) fn step(&self, pos: usize, unit: MoveUnit, direction: Direction) -> usize {
        let hidden = self.hidden();
        if hidden.is_empty() {
            return self.step_in_text(pos, unit, direction);
        }
        let forward = direction == Direction::Forward;
        match unit {
            MoveUnit::Grapheme | MoveUnit::Word => {
                let target = self.step_visible(&hidden, pos, unit, forward);
                hidden.snap(&self.doc, target, forward).unwrap_or(pos)
            }
            MoveUnit::BlockBoundary | MoveUnit::DocumentBoundary => {
                let target = self.step_in_text(pos, unit, direction);
                hidden.nearest(&self.doc, target, forward).unwrap_or(pos)
            }
        }
    }

    fn step_visible(
        &self,
        hidden: &crate::engine::hidden::Hidden,
        pos: usize,
        unit: MoveUnit,
        forward: bool,
    ) -> usize {
        let block = self.caret_block(pos);
        let text_start = block.range.start + 1;
        let hiding = hidden.block_hiding_in(&self.doc, block.index);
        let direction = if forward {
            Direction::Forward
        } else {
            Direction::Backward
        };
        if hiding.is_empty() {
            return self.step_in_text(pos, unit, direction);
        }
        let text = if unit == MoveUnit::Word {
            self.word_text(block.index)
        } else {
            self.doc.block_text(block.index).unwrap_or_default()
        };
        let visible = hiding.visible(&text, true);
        let at = visible.visible_offset(pos - text_start);
        let landed = match (unit, forward) {
            (MoveUnit::Word, false) => {
                segmentation::prev_word_start(&visible.text, at).or((at > 0).then_some(0))
            }
            (MoveUnit::Word, true) => segmentation::next_word_end(&visible.text, at)
                .or((at < visible.len()).then_some(visible.len())),
            (_, false) => segmentation::prev_grapheme(&visible.text, at),
            (_, true) => segmentation::next_grapheme(&visible.text, at),
        };
        let landed = landed.and_then(|v| {
            if forward {
                visible.after_unit(v)
            } else {
                visible.before_unit(v)
            }
        });
        match landed {
            Some(offset) => text_start + offset,
            None if forward && block.index + 1 < self.doc.block_count() => block.range.end + 1,
            None if !forward && block.index > 0 => block.range.start,
            None => pos,
        }
    }

    fn step_in_text(&self, pos: usize, unit: MoveUnit, direction: Direction) -> usize {
        let block = self.caret_block(pos);
        let text_start = block.range.start + 1;
        let text_end = block.range.end;
        let len = self.doc.len();
        match (unit, direction) {
            (MoveUnit::Grapheme, Direction::Backward) => {
                if pos > text_start {
                    let text = self.doc.block_text(block.index).unwrap_or_default();
                    text_start + segmentation::prev_grapheme(&text, pos - text_start).unwrap_or(0)
                } else {
                    pos.saturating_sub(1).max(1)
                }
            }
            (MoveUnit::Grapheme, Direction::Forward) => {
                if pos < text_end {
                    let text = self.doc.block_text(block.index).unwrap_or_default();
                    text_start
                        + segmentation::next_grapheme(&text, pos - text_start)
                            .unwrap_or(text_end - text_start)
                } else {
                    (pos + 1).min(len)
                }
            }
            (MoveUnit::Word, Direction::Backward) => {
                let text = self.word_text(block.index);
                match segmentation::prev_word_start(&text, pos - text_start) {
                    Some(off) => text_start + off,
                    None if pos > text_start => text_start,
                    None => pos.saturating_sub(1).max(1),
                }
            }
            (MoveUnit::Word, Direction::Forward) => {
                let text = self.word_text(block.index);
                match segmentation::next_word_end(&text, pos - text_start) {
                    Some(off) => text_start + off,
                    None if pos < text_end => text_end,
                    None => (pos + 1).min(len),
                }
            }
            (MoveUnit::BlockBoundary, Direction::Backward) => {
                if pos > text_start {
                    text_start
                } else if block.index > 0 {
                    self.doc
                        .block(block.index - 1)
                        .map(|b| b.range.start + 1)
                        .unwrap_or(pos)
                } else {
                    pos
                }
            }
            (MoveUnit::BlockBoundary, Direction::Forward) => {
                if pos < text_end {
                    text_end
                } else {
                    self.doc
                        .block(block.index + 1)
                        .map(|b| b.range.end)
                        .unwrap_or(pos)
                }
            }
            (MoveUnit::DocumentBoundary, Direction::Backward) => 1,
            (MoveUnit::DocumentBoundary, Direction::Forward) => len,
        }
    }

    pub(crate) fn select_all(&mut self) -> CommandStep {
        self.move_selection(Selection::All {
            end: self.doc.len(),
        });
        CommandStep::done()
    }

    pub(crate) fn select_unit(&mut self, pos: usize, unit: TextUnit) -> CommandStep {
        self.select_unit_at(TextEnd::at(pos), unit)
    }

    pub(crate) fn select_unit_at(&mut self, end: TextEnd, unit: TextUnit) -> CommandStep {
        let pos = crate::engine::selection::clamp_position(end.pos, self.doc.len());
        let end = TextEnd::new(pos, end.inner);
        let (from, to) = self.unit_ends(end, unit);
        self.move_selection(Selection::ends(from, to));
        CommandStep::scroll()
    }

    pub(crate) fn unit_ends(&self, end: TextEnd, unit: TextUnit) -> (TextEnd, TextEnd) {
        let block = self.caret_block(end.pos);
        if let Some((text, gaps)) = self.drawn_word_text(block.index) {
            let at = gaps
                .iter()
                .position(|gap| *gap == self.drawn().clamp(end))
                .unwrap_or(0);
            let local = match unit {
                TextUnit::Word => segmentation::word_at(&text, at),
                TextUnit::Block => Some(Range::new(0, text.chars().count())),
            }
            .unwrap_or(Range::new(at, at));
            let local = segmentation::trimmed(&text, local);
            if local.is_empty() {
                return (end, end);
            }
            return (gaps[local.start], gaps[local.end]);
        }
        let range = self.unit_range(end.pos, unit);
        (TextEnd::at(range.start), TextEnd::at(range.end))
    }

    pub(crate) fn unit_range(&self, pos: usize, unit: TextUnit) -> Range {
        let block = self.caret_block(pos);
        let text_start = block.range.start + 1;
        let text = match unit {
            TextUnit::Word => self.word_text(block.index),
            TextUnit::Block => self.doc.block_text(block.index).unwrap_or_default(),
        };
        let off = pos - text_start;
        if unit == TextUnit::Word {
            let hiding = self.hidden().block_hiding_in(&self.doc, block.index);
            if !hiding.is_empty() {
                let visible = hiding.visible(&text, true);
                let at = visible.visible_offset(off);
                let Some(word) = segmentation::word_at(&visible.text, at) else {
                    return Range::new(pos, pos);
                };
                let word = segmentation::trimmed(&visible.text, word);
                if word.is_empty() {
                    return Range::new(pos, pos);
                }
                return Range::new(
                    text_start + visible.units[word.start].start,
                    text_start + visible.units[word.end - 1].end,
                );
            }
        }
        let local = match unit {
            TextUnit::Word => segmentation::word_at(&text, off),
            TextUnit::Block => Some(Range::new(0, text.chars().count())),
        }
        .unwrap_or(Range::new(off, off));
        let local = segmentation::trimmed(&text, local);
        if local.is_empty() {
            return Range::new(pos, pos);
        }
        Range::new(text_start + local.start, text_start + local.end)
    }
}
