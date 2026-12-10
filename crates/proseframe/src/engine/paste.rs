//! Copy, cut and paste.
//!
//! Copy produces three representations of the selection at once: plain
//! text, an HTML fragment (`crate::engine::html`) for other applications, and the
//! structured [`Fragment`] this app understands. Paste prefers them in the
//! reverse order: this app's fragment (formatting, inline atoms and range
//! annotations), then HTML, then plain text.
//!
//! An inline atom copies as [`FragmentAtom`] on its run and pastes as a
//! **new** atom with a fresh id and a copy of the metadata. Where it
//! cannot — the surface has atoms off, or the target schema has never
//! heard of the family — it arrives as its fallback text, so the words
//! survive even when the object does not.

use std::collections::BTreeMap;

use crate::model::{Annotation, Block, BlockContent, Mark, PositionedBlock, Range, Result};

use crate::engine::clipboard::{
    ClipboardPayload, Fragment, FragmentAnnotation, FragmentAtom, FragmentBlock, FragmentContainer,
    FragmentRun, FragmentToken,
};
use crate::engine::command::{CommandEffects, CommandStep};
use crate::engine::editor::Editor;
use crate::engine::fitter::Frontier;
use crate::engine::paste_rules::is_allowed_mark;
use crate::engine::selection::Selection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Landing {
    Merged,
    Before,
    After,
    Between,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fit {
    Slice,
    Node,
    Content,
}

fn paragraph_breaks(text: &str) -> impl Iterator<Item = &str> {
    let mut out: Vec<&str> = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\n' && bytes[i] != b'\r' {
            i += 1;
            continue;
        }
        out.push(&text[start..i]);
        while i < bytes.len() && (bytes[i] == b'\n' || bytes[i] == b'\r') {
            i += 1;
        }
        start = i;
    }
    out.push(&text[start..]);
    out.into_iter()
}

fn contiguous_with(
    doc: &crate::model::Document,
    index: usize,
    home: usize,
    member: &impl Fn(&PositionedBlock) -> bool,
) -> bool {
    let (lo, hi) = if index < home {
        (index, home)
    } else {
        (home, index)
    };
    (lo..=hi).all(|i| doc.block(i).is_some_and(|b| member(&b)))
}

type PastedInstances = Vec<(
    crate::model::ContainerId,
    BTreeMap<String, crate::model::AttrValue>,
)>;

pub(crate) struct Pasted {
    pub(crate) caret: usize,
    pub(crate) last: usize,
}

struct PastedTable {
    id: crate::model::TableId,
    rows: Vec<String>,
    cols: Vec<String>,
    widths: BTreeMap<String, i64>,
}

impl Editor {
    /// The selection as a fragment (`None` when collapsed).
    ///
    /// The raw producer: the plugins' [`crate::engine::EnginePlugin::on_copy`]
    /// hooks are **not** run here, only by the `Copy` and `Cut` commands.
    pub fn copy_selection(&self) -> Option<ClipboardPayload> {
        self.copy_of(&self.selection)
    }

    pub(crate) fn copy_of(&self, selection: &Selection) -> Option<ClipboardPayload> {
        if let Some(cells) = selection.cells() {
            return self.copy_cells(cells);
        }
        let range = match *selection {
            Selection::All { end } => Range::new(0, end),
            _ => selection.range(),
        };
        let drawn = self.drawn();
        let held: Vec<crate::engine::drawn::DrawnRun> = if drawn.runs().is_empty() {
            Vec::new()
        } else {
            let (from, to) = match selection {
                Selection::Text { .. } => selection.text_ends(),
                _ => (
                    crate::engine::drawn::TextEnd::new(range.start, usize::MAX),
                    crate::engine::drawn::TextEnd::at(range.end),
                ),
            };
            drawn.held_parts(from, to)
        };
        if range.is_empty() {
            if held.is_empty() {
                return None;
            }
            return Some(ClipboardPayload::plain(
                held.iter().map(|run| run.text.as_str()).collect::<String>(),
            ));
        }
        let annotations: Vec<FragmentAnnotation> = self
            .doc
            .annotations()
            .into_iter()
            .filter(|a| a.range.is_some_and(|r| r.intersection(range).is_some()))
            .map(|a| FragmentAnnotation {
                kind: a.kind().to_owned(),
                id: a.id.instance().to_owned(),
                payload: a.annotation.payload,
            })
            .collect();
        let mut blocks = Vec::new();
        let mut copied: Vec<crate::engine::list_numbering::CopiedItem> = Vec::new();
        let mut shown: Vec<FragmentBlock> = Vec::new();
        let shows = drawn
            .shown()
            .iter()
            .any(|run| run.pos < range.end && range.start < run.pos + run.replaces);
        let hidden = self.hidden();
        for block in self.blocks_touched(range) {
            if omitted_whole(&hidden, &block) {
                continue;
            }
            let text_range = block.text_range();
            let clipped = Range::new(
                text_range.start.max(range.start),
                text_range.end.min(range.end),
            );
            let pieces: Vec<(Range, FragmentRun)> = if clipped.is_empty() {
                Vec::new()
            } else {
                self.copied_runs(&hidden, clipped)
                    .into_iter()
                    .filter_map(|(at, run)| Some((at, self.fragment_run(at, run)?)))
                    .collect()
            };
            if !held.is_empty() || shows {
                let here: Vec<&crate::engine::drawn::DrawnRun> = held
                    .iter()
                    .filter(|run| text_range.start <= run.pos && run.pos <= text_range.end)
                    .collect();
                let letters = with_shown_letters(&pieces, drawn.shown());
                shown.push(FragmentBlock {
                    block: block.block.clone(),
                    runs: with_drawn(letters.as_deref().unwrap_or(&pieces), &here),
                });
            }
            copied.push(crate::engine::list_numbering::CopiedItem {
                index: block.index,
                whole: range.start <= text_range.start,
            });
            blocks.push(FragmentBlock {
                block: block.block,
                runs: pieces.into_iter().map(|(_, run)| run).collect(),
            });
        }
        if blocks.is_empty()
            && let Some(first) = self.blocks_touched(range).into_iter().next()
        {
            copied.push(crate::engine::list_numbering::CopiedItem {
                index: first.index,
                whole: range.start <= first.text_range().start,
            });
            blocks.push(FragmentBlock {
                block: first.block,
                runs: Vec::new(),
            });
        }
        let closed = self.container_selected_by(selection);
        if let Some(container) = &closed {
            for block in blocks.iter_mut().chain(shown.iter_mut()) {
                block.block.parents.drain(..container.level);
            }
        }
        let containers = self.fragment_containers(&blocks);
        let fragment = Fragment {
            source: self.doc.id(),
            blocks,
            annotations,
            containers,
            closed: closed.is_some(),
        };
        let mut fragment = fragment;
        self.clamp_cell_spans(&mut fragment.blocks);
        self.stamp_column_widths(&mut fragment.blocks);
        let written = if (held.is_empty() && !shows) || shown.len() != fragment.blocks.len() {
            None
        } else {
            let mut written = fragment.clone();
            self.clamp_cell_spans(&mut shown);
            self.stamp_column_widths(&mut shown);
            written.blocks = shown;
            Some(written)
        };
        let out = written.as_ref().unwrap_or(&fragment);
        let (for_html, for_text) =
            crate::engine::list_numbering::numbered_for_copy(&self.doc, out, &copied);
        let html =
            crate::engine::html::to_html_fragment(&for_html, self.doc.schema(), &self.atom_codecs);
        let text = for_text.plain_text_from(self.doc.schema(), &self.atom_codecs, &self.doc);
        Some(ClipboardPayload {
            text,
            html: Some(html),
            fragment: Some(fragment),
        })
    }

    pub(crate) fn fragment_of(&self, range: Range) -> Fragment {
        let annotations: Vec<FragmentAnnotation> = self
            .doc
            .annotations()
            .into_iter()
            .filter(|a| a.range.is_some_and(|r| r.intersection(range).is_some()))
            .map(|a| FragmentAnnotation {
                kind: a.kind().to_owned(),
                id: a.id.instance().to_owned(),
                payload: a.annotation.payload,
            })
            .collect();
        let first = self.doc.block_at(range.start).index;
        let last = self.doc.block_at(range.end).index;
        let mut blocks: Vec<FragmentBlock> = (first..=last)
            .filter_map(|index| self.doc.block(index))
            .map(|block| {
                let text_range = block.text_range();
                let clipped = Range::new(
                    text_range.start.max(range.start),
                    text_range.end.min(range.end),
                );
                let runs = if clipped.is_empty() {
                    Vec::new()
                } else {
                    self.clipped_runs(clipped)
                        .into_iter()
                        .filter_map(|(at, run)| self.fragment_run(at, run))
                        .collect()
                };
                FragmentBlock {
                    block: block.block,
                    runs,
                }
            })
            .collect();
        self.clamp_cell_spans(&mut blocks);
        self.stamp_column_widths(&mut blocks);
        let containers = self.fragment_containers(&blocks);
        Fragment {
            source: self.doc.id(),
            blocks,
            annotations,
            containers,
            closed: false,
        }
    }

    fn copy_cells(
        &self,
        cells: &crate::engine::selection::CellSelection,
    ) -> Option<ClipboardPayload> {
        let map = self.doc.table(&cells.table)?;
        let rect = cells.rect(&map)?;
        let mut blocks: Vec<FragmentBlock> = Vec::new();
        let mut ranges: Vec<Range> = Vec::new();
        let mut seen: std::collections::BTreeSet<crate::model::CellRef> =
            std::collections::BTreeSet::new();
        let mut widened: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        let slots: Vec<crate::model::CellRef> = (rect.top..rect.bottom)
            .flat_map(|row| (rect.left..rect.right).map(move |col| (row, col)))
            .filter_map(|(row, col)| map.slot(row, col).cloned())
            .collect();
        for key in slots {
            if !seen.insert(key.clone()) {
                continue;
            }
            let Some(cell) = map.cell(&key) else { continue };
            let left = cell.rect.left.max(rect.left);
            let colspan = cell.rect.right.min(rect.right).saturating_sub(left).max(1);
            let top = cell.rect.top.max(rect.top);
            let rowspan = cell.rect.bottom.min(rect.bottom).saturating_sub(top).max(1);
            let width = widened
                .insert(left)
                .then(|| map.cols().get(left).and_then(|c| map.column_width(c)))
                .flatten();
            for (n, &index) in cell.blocks.iter().enumerate() {
                let Some(info) = self.doc.block(index) else {
                    continue;
                };
                ranges.push(info.text_range());
                let mut block = info.block.clone();
                if let Some(at) = self.doc.schema().table_level(&block) {
                    block.parents.drain(..at);
                }
                if let Some(id) = map.rows().get(top) {
                    block
                        .attrs
                        .insert(crate::model::ROW_ATTR.to_owned(), id.as_str().into());
                }
                if let Some(id) = map.cols().get(left) {
                    block
                        .attrs
                        .insert(crate::model::COL_ATTR.to_owned(), id.as_str().into());
                }
                block.attrs.remove(crate::model::ROWSPAN_ATTR);
                block.attrs.remove(crate::model::COLSPAN_ATTR);
                block.attrs.remove(crate::model::tables::WIDTH_ATTR);
                if n == 0 {
                    if rowspan > 1 {
                        block = block.with_attr(crate::model::ROWSPAN_ATTR, rowspan as i64);
                    }
                    if colspan > 1 {
                        block = block.with_attr(crate::model::COLSPAN_ATTR, colspan as i64);
                    }
                    if let Some(width) = width {
                        block = block.with_attr(crate::model::tables::WIDTH_ATTR, width);
                    }
                } else {
                    block.attrs.remove(crate::model::HEADER_ATTR);
                }
                blocks.push(FragmentBlock {
                    runs: self.fragment_runs(info.text_range()),
                    block,
                });
            }
        }
        if blocks.is_empty() {
            return None;
        }
        let annotations: Vec<FragmentAnnotation> = self
            .doc
            .annotations()
            .into_iter()
            .filter(|a| {
                a.range
                    .is_some_and(|r| ranges.iter().any(|c| r.intersection(*c).is_some()))
            })
            .map(|a| FragmentAnnotation {
                kind: a.kind().to_owned(),
                id: a.id.instance().to_owned(),
                payload: a.annotation.payload,
            })
            .collect();
        let containers = self.fragment_containers(&blocks);
        let fragment = Fragment {
            source: self.doc.id(),
            blocks,
            annotations,
            containers,
            closed: false,
        };
        let html =
            crate::engine::html::to_html_fragment(&fragment, self.doc.schema(), &self.atom_codecs);
        let text = fragment.plain_text_from(self.doc.schema(), &self.atom_codecs, &self.doc);
        Some(ClipboardPayload {
            text,
            html: Some(html),
            fragment: Some(fragment),
        })
    }

    fn clamp_cell_spans(&self, blocks: &mut [FragmentBlock]) {
        let maps = self.doc.table_maps();
        for block in blocks.iter_mut() {
            let (Some(table), Some(row), Some(col)) = (
                block.block.cell_table(),
                block.block.cell_row(),
                block.block.cell_col(),
            ) else {
                continue;
            };
            let Some(cell) = maps
                .get(&crate::model::TableId::from_string(table))
                .and_then(|map| map.cell(&crate::model::CellRef::new(row, col)))
                .filter(|cell| !cell.rect.is_empty())
            else {
                continue;
            };
            let (rowspan, colspan) = (cell.rowspan(), cell.colspan());
            for (key, span) in [
                (crate::model::ROWSPAN_ATTR, rowspan),
                (crate::model::COLSPAN_ATTR, colspan),
            ] {
                if block.block.attr(key).is_none() {
                    continue;
                }
                if span > 1 {
                    block
                        .block
                        .attrs
                        .insert(key.to_owned(), (span as i64).into());
                } else {
                    block.block.attrs.remove(key);
                }
            }
        }
    }

    fn stamp_column_widths(&self, blocks: &mut [FragmentBlock]) {
        let maps = self.doc.table_maps();
        let mut started: std::collections::BTreeSet<(String, String)> =
            std::collections::BTreeSet::new();
        for block in blocks.iter_mut() {
            let (Some(table), Some(col)) = (
                block.block.cell_table().map(str::to_owned),
                block.block.cell_col().map(str::to_owned),
            ) else {
                continue;
            };
            if !started.insert((table.clone(), col.clone())) {
                continue;
            }
            let id = crate::model::TableId::from_string(table);
            let Some(width) = maps.get(&id).and_then(|map| map.column_width(&col)) else {
                continue;
            };
            block.block = block
                .block
                .clone()
                .with_attr(crate::model::tables::WIDTH_ATTR, width);
        }
    }

    fn copied_runs(
        &self,
        hidden: &crate::engine::hidden::Hidden,
        range: Range,
    ) -> Vec<(Range, crate::model::TextRun)> {
        let runs = self.clipped_runs(range);
        let omitted = hidden.omitted();
        if omitted.is_empty() || !omitted.iter().any(|span| span.intersects(range)) {
            return runs;
        }
        let mut out = Vec::with_capacity(runs.len());
        for (at, run) in runs {
            let chars: Vec<char> = run.text.chars().collect();
            let mut pos = at.start;
            while pos < at.end {
                let i = omitted.partition_point(|span| span.end <= pos);
                let next = omitted.get(i);
                if let Some(span) = next.filter(|span| span.start <= pos) {
                    pos = span.end.min(at.end);
                    continue;
                }
                let end = next.map_or(at.end, |span| span.start.min(at.end));
                out.push((
                    Range::new(pos, end),
                    crate::model::TextRun {
                        text: chars[pos - at.start..end - at.start].iter().collect(),
                        formatting: run.formatting.clone(),
                        instances: run.instances.clone(),
                    },
                ));
                pos = end;
            }
        }
        out
    }

    fn fragment_runs(&self, clipped: Range) -> Vec<FragmentRun> {
        if clipped.is_empty() {
            return Vec::new();
        }
        let hidden = self.hidden();
        self.copied_runs(&hidden, clipped)
            .into_iter()
            .filter_map(|(at, run)| self.fragment_run(at, run))
            .collect()
    }

    fn fragment_run(&self, at: Range, run: crate::model::TextRun) -> Option<FragmentRun> {
        let ids: Vec<String> = run
            .annotations()
            .map(|id| id.instance().to_owned())
            .collect();
        if let Some(id) = run.atom() {
            let atom = FragmentAtom {
                family: id.family().to_owned(),
                id: Some(id.instance().to_owned()),
                meta: self.doc.atom_meta(id).unwrap_or_default(),
            };
            return Some(FragmentRun::atom(atom, run.formatting).annotated(ids));
        }
        if let Some((id, role)) = run.token() {
            if !self
                .doc
                .inline_token_at(at.start)
                .is_some_and(|token| token.paired)
            {
                return None;
            }
            let token = FragmentToken {
                family: id.family().to_owned(),
                id: id.instance().to_owned(),
                role,
                attrs: self.doc.inline_attrs(id),
            };
            return Some(FragmentRun::token(token, run.formatting).annotated(ids));
        }
        Some(FragmentRun::new(run.text, run.formatting).annotated(ids))
    }

    pub(crate) fn copy(&mut self) -> CommandStep {
        let mut clipboard = self.copy_selection();
        if let Some(payload) = clipboard.as_mut() {
            self.transform_copy(payload);
        }
        CommandStep::Done(CommandEffects {
            clipboard,
            ..CommandEffects::default()
        })
    }

    pub(crate) fn cut(&mut self) -> Result<CommandStep> {
        let Some(mut payload) = self.copy_selection() else {
            return Ok(CommandStep::done());
        };
        self.transform_copy(&mut payload);
        if self.cell_selection().is_some() {
            self.clear_selected_cells()?;
        } else {
            self.delete_selection()?;
        }
        Ok(CommandStep::Done(CommandEffects {
            scroll: true,
            clipboard: Some(payload),
            ..CommandEffects::default()
        }))
    }

    pub(crate) fn paste(&mut self, payload: &ClipboardPayload) -> Result<CommandStep> {
        if !self.plugins.is_empty() {
            let mut payload = payload.clone();
            self.transform_paste(&mut payload);
            return self.paste_payload(&payload);
        }
        self.paste_payload(payload)
    }

    fn paste_payload(&mut self, payload: &ClipboardPayload) -> Result<CommandStep> {
        if payload.is_empty() {
            return Ok(CommandStep::done());
        }
        self.grouped(|ed| {
            let at_gap = matches!(ed.selection, Selection::Gap { .. });
            if at_gap && let Some(CommandStep::Rejected(r)) = ed.open_block_at_gap()? {
                return Ok(CommandStep::Rejected(r));
            }
            if !at_gap
                && (ed.cell_selection().is_some()
                    || (ed.table_at_caret().is_some() && !ed.in_code(ed.selection.head())))
            {
                let (blocks, annotations, containers) = ed.clipboard_blocks(payload);
                if let Some(step) = ed.paste_into_grid(&blocks, &annotations, &containers)? {
                    return Ok(step);
                }
            }
            if ed.selected_block_node() && !ed.replace_selected_block_node()? {
                return Ok(CommandStep::done());
            }
            let mut replaced = Vec::new();
            if ed.select_all_from_an_atom() {
                replaced = ed.doc.text_elements(ed.selection.range());
                ed.delete_selection_replacing()?;
            }
            let range = ed.selected_range();
            if !range.is_empty() {
                let opens_with_text = ed.opens_with_text(payload);
                let covered = ed.covered_wrappers(range, opens_with_text);
                replaced = ed.doc.text_elements(range);
                let caret = ed.delete_range(range)?;
                ed.move_selection(Selection::caret(caret));
                ed.uncover(caret, covered)?;
            }
            let start = ed.selection.head();
            ed.doc.expect_replacement(start, replaced);
            let end = if ed.in_code(start) && !payload.text.is_empty() {
                ed.paste_as_code(start, &payload.text)?
            } else {
                match &payload.fragment {
                    Some(f) => {
                        let fit = ed.fit_of(&f.blocks, false, f.closed);
                        ed.paste_content(start, &f.blocks, &f.annotations, &f.containers, fit)?
                            .caret
                    }
                    None => match payload.html.as_deref().map(|html| {
                        crate::engine::html::from_html_fragment(
                            html,
                            ed.doc.schema(),
                            &ed.atom_codecs,
                        )
                    }) {
                        Some((blocks, annotations, containers)) if !blocks.is_empty() => {
                            let closed = payload
                                .html
                                .as_deref()
                                .is_some_and(crate::engine::html::is_closed_html);
                            let fit = ed.fit_of(&blocks, true, closed);
                            ed.paste_content(start, &blocks, &annotations, &containers, fit)?
                                .caret
                        }
                        _ => ed.paste_plain(start, &payload.text)?,
                    },
                }
            };
            let end = end.min(ed.doc.len());
            let from_an_editor = payload.fragment.is_some()
                || payload
                    .html
                    .as_deref()
                    .is_some_and(crate::engine::html::is_editor_html);
            let end = if from_an_editor {
                end
            } else {
                ed.run_paste_rules(Range::new(start, end))?
            };
            let near = ed.near(end.min(ed.doc.len()), true);
            ed.move_selection(near);
            Ok(CommandStep::scroll())
        })
    }

    fn covered_wrappers(&self, range: Range, opens_with_text: bool) -> (Vec<String>, bool) {
        let schema = self.doc.schema();
        let info = self.caret_block(range.start);
        let parents = info.block.parents.clone();
        let inside = |b: &PositionedBlock| {
            b.text_range().start >= range.start && b.text_range().end <= range.end
        };
        let mut keep = parents.len();
        for k in (0..parents.len()).rev() {
            if schema.parent_spec(&parents[k]).is_some_and(|spec| {
                spec.instanced && (opens_with_text || spec.isolating || spec.defining)
            }) {
                break;
            }
            let prefix = &parents[..=k];
            let covered = self
                .doc
                .blocks()
                .filter(|b| b.block.parents.starts_with(prefix))
                .all(|b| inside(&b));
            if covered {
                keep = k;
            } else {
                break;
            }
        }
        let level = &parents[..keep];
        let in_run = |b: &PositionedBlock| {
            b.block.parents.starts_with(level)
                && (b.block.parents.len() > level.len()
                    || crate::engine::blocks::is_list_item(schema, &b.block))
        };
        let item_covered =
            crate::engine::blocks::is_list_item(schema, &info.block)
                && self.doc.blocks().filter(|b| in_run(b)).all(|b| {
                    !contiguous_with(&self.doc, b.index, info.index, &in_run) || inside(&b)
                });
        (parents[..keep].to_vec(), item_covered)
    }

    pub(crate) fn opens_with_text(&self, payload: &ClipboardPayload) -> bool {
        let schema = self.doc.schema();
        let first = match (&payload.fragment, payload.html.as_deref()) {
            (Some(f), _) => f.blocks.first().map(|b| b.block.clone()),
            (None, Some(html)) => {
                crate::engine::html::from_html_fragment(html, schema, &self.atom_codecs)
                    .0
                    .first()
                    .map(|b| b.block.clone())
            }
            (None, None) => None,
        };
        first.is_none_or(|block| {
            block.type_name == schema.default_block_name()
                && block.parents.iter().all(|p| {
                    schema
                        .parent_spec(p)
                        .is_some_and(|spec| spec.instanced && !spec.defining)
                })
        })
    }

    fn uncover(&mut self, pos: usize, (parents, retype): (Vec<String>, bool)) -> Result<()> {
        let info = self.caret_block(pos);
        if !info.text_range().is_empty() {
            return Ok(());
        }
        let mut next = if retype {
            crate::engine::blocks::default_block(self.doc.schema())
        } else {
            info.block.clone()
        };
        next.parents = parents;
        if next == info.block {
            return Ok(());
        }
        self.retype_block(info.index, next)?;
        Ok(())
    }

    fn in_code(&self, pos: usize) -> bool {
        let info = self.caret_block(pos);
        crate::engine::blocks::spec(self.doc.schema(), &info.block)
            .is_some_and(|spec| spec.code_like)
    }

    fn paste_as_code(&mut self, start: usize, text: &str) -> Result<usize> {
        let text: String = {
            let mut out = String::with_capacity(text.len());
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '\r' {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    out.push('\n');
                } else {
                    out.push(c);
                }
            }
            out
        };
        if text.is_empty() {
            return Ok(start);
        }
        let n = text.chars().count();
        self.doc.insert(start, &text)?;
        let inserted = Range::new(start, start + n);
        if self.config.formatting {
            for mark in &self.doc.marks_at(start) {
                self.doc.set_mark(inserted, mark, false)?;
            }
        }
        Ok(inserted.end)
    }

    fn paste_plain(&mut self, start: usize, text: &str) -> Result<usize> {
        let blocks = self.plain_blocks(start, text);
        Ok(self
            .paste_typed_content(start, &blocks, &[], &[], false, Fit::Slice)?
            .caret)
    }

    fn plain_blocks(&self, at: usize, text: &str) -> Vec<FragmentBlock> {
        let default = crate::engine::blocks::default_block(self.doc.schema());
        let marks = self.insertion_marks(Range::new(at, at));
        paragraph_breaks(text)
            .map(|line| FragmentBlock {
                block: default.clone(),
                runs: vec![FragmentRun::new(line, marks.iter().cloned().collect())],
            })
            .collect()
    }

    fn fragment_containers(&self, blocks: &[FragmentBlock]) -> Vec<FragmentContainer> {
        let schema = self.doc.schema();
        let entries: std::collections::BTreeSet<&String> = blocks
            .iter()
            .flat_map(|b| b.block.parents.iter())
            .filter(|entry| schema.container_instance(entry).is_some())
            .collect();
        entries
            .into_iter()
            .filter_map(|entry| crate::model::ContainerId::parse(entry))
            .map(|id| FragmentContainer {
                attrs: self.doc.container_attrs(&id),
                name: id.name().to_owned(),
                id: id.id().to_owned(),
            })
            .collect()
    }

    fn adopt_instances(
        &self,
        blocks: &[FragmentBlock],
        containers: &[FragmentContainer],
    ) -> (Vec<FragmentBlock>, PastedInstances) {
        let schema = self.doc.schema();
        if !schema.has_instanced_containers() {
            return (blocks.to_vec(), Vec::new());
        }
        let carried = |entry: &str| {
            containers
                .iter()
                .find(|c| c.entry() == entry)
                .map(|c| c.attrs.clone())
        };
        let mut renamed: BTreeMap<String, String> = BTreeMap::new();
        let mut instances = Vec::new();
        for entry in blocks.iter().flat_map(|b| b.block.parents.iter()) {
            if renamed.contains_key(entry) {
                continue;
            }
            let Some((name, _)) = schema.container_instance(entry) else {
                continue;
            };
            let Some(id) = crate::model::ContainerId::parse(entry) else {
                continue;
            };
            let spec = schema.block(name).expect("an instanced type");
            let (target, attrs) = if self.doc.container_blocks(&id).is_empty() {
                (id.clone(), carried(entry).unwrap_or_default())
            } else {
                let attrs = carried(entry).unwrap_or_else(|| self.doc.container_attrs(&id));
                (crate::model::ContainerId::new(name), attrs)
            };
            let attrs: BTreeMap<_, _> = attrs
                .into_iter()
                .filter(|(key, value)| {
                    spec.attr_spec(key)
                        .is_some_and(|attr| attr.check(value).is_ok())
                })
                .collect();
            renamed.insert(entry.clone(), target.entry());
            instances.push((target, attrs));
        }
        let blocks = blocks
            .iter()
            .map(|b| {
                let mut b = b.clone();
                for entry in &mut b.block.parents {
                    if let Some(to) = renamed.get(entry.as_str()) {
                        entry.clone_from(to);
                    }
                }
                b
            })
            .collect();
        (blocks, instances)
    }

    fn write_pasted_instances(&mut self, instances: &PastedInstances) -> Result<()> {
        for (id, attrs) in instances {
            if self.doc.container_blocks(id).is_empty() {
                continue;
            }
            self.doc.set_container_attrs(id, attrs)?;
        }
        Ok(())
    }

    fn clipboard_blocks(
        &self,
        payload: &ClipboardPayload,
    ) -> (
        Vec<FragmentBlock>,
        Vec<FragmentAnnotation>,
        Vec<FragmentContainer>,
    ) {
        if let Some(fragment) = &payload.fragment {
            return (
                self.fit_to_schema(&fragment.blocks),
                fragment.annotations.clone(),
                fragment.containers.clone(),
            );
        }
        if let Some(html) = payload.html.as_deref() {
            let (blocks, annotations, containers) =
                crate::engine::html::from_html_fragment(html, self.doc.schema(), &self.atom_codecs);
            if !blocks.is_empty() {
                return (self.fit_to_schema(&blocks), annotations, containers);
            }
        }
        (
            self.plain_blocks(self.selection.head(), &payload.text),
            Vec::new(),
            Vec::new(),
        )
    }

    pub(crate) fn paste_content(
        &mut self,
        start: usize,
        blocks: &[FragmentBlock],
        annotations: &[FragmentAnnotation],
        containers: &[FragmentContainer],
        fit: Fit,
    ) -> Result<Pasted> {
        self.paste_typed_content(start, blocks, annotations, containers, true, fit)
    }

    pub(crate) fn fit_of(&self, blocks: &[FragmentBlock], from_html: bool, closed: bool) -> Fit {
        if closed && !blocks.is_empty() {
            return Fit::Node;
        }
        let schema = self.doc.schema();
        let one_atom = match blocks {
            [only] => {
                crate::engine::blocks::is_atom(schema, &only.block)
                    && only.block.parents.is_empty()
                    && only.is_empty()
            }
            _ => false,
        };
        let one_table = from_html
            && blocks.first().is_some_and(|first| {
                blocks.iter().all(|b| {
                    b.block.is_cell()
                        && b.block.cell_table() == first.block.cell_table()
                        && schema.table_level(&b.block) == Some(0)
                })
            });
        if one_atom || one_table {
            Fit::Node
        } else {
            Fit::Slice
        }
    }

    pub(crate) fn paste_typed_content(
        &mut self,
        start: usize,
        blocks: &[FragmentBlock],
        annotations: &[FragmentAnnotation],
        containers: &[FragmentContainer],
        adopt: bool,
        fit: Fit,
    ) -> Result<Pasted> {
        let blocks = self.fit_to_schema(blocks);
        let (blocks, instances) = self.adopt_instances(&blocks, containers);
        let (blocks, tables) = self.rebase_tables(start, &blocks);
        for table in &tables {
            self.doc
                .create_table(&table.id, &table.rows, &table.cols, &table.widths)?;
        }
        let (pasted, spans) = self.paste_blocks(start, &blocks, adopt, fit)?;
        self.paste_annotations(&spans, annotations)?;
        self.write_pasted_instances(&instances)?;
        if !tables.is_empty() {
            self.block_after_a_trailing_table()?;
        }
        Ok(pasted)
    }

    fn fit_to_schema(&self, blocks: &[FragmentBlock]) -> Vec<FragmentBlock> {
        blocks
            .iter()
            .map(|b| FragmentBlock {
                block: if self.config.formatting {
                    self.fit_block(&b.block)
                } else {
                    crate::engine::blocks::aligned(
                        &self.fit_block(&b.block),
                        crate::model::Alignment::Start,
                    )
                },
                runs: b
                    .runs
                    .iter()
                    .map(|run| {
                        let mut run = run.clone();
                        run.formatting = run
                            .formatting
                            .iter()
                            .filter_map(|mark| self.fit_mark(mark))
                            .collect();
                        run
                    })
                    .collect(),
            })
            .collect()
    }

    fn fit_block(&self, block: &Block) -> Block {
        let schema = self.doc.schema();
        if schema.validate_block(block).is_ok() {
            return block.clone();
        }
        let mut fitted = block.clone();
        fitted.parents.retain(|name| {
            schema.parent_spec(name).is_some_and(|spec| {
                spec.can_be_parent && (!spec.instanced || schema.container_instance(name).is_some())
            })
        });
        let in_table = schema.table_container(&fitted).is_some();
        let cell_attr = |key: &str| crate::model::tables::cell_attr_spec(key).filter(|_| in_table);
        let spec = schema.block(&fitted.type_name);
        fitted.attrs.retain(|key, value| {
            spec.and_then(|spec| spec.attr_spec(key).cloned())
                .or_else(|| cell_attr(key))
                .is_some_and(|attr| attr.check(value).is_ok())
        });
        if schema.validate_block(&fitted).is_ok() {
            return fitted;
        }
        let mut default = crate::engine::blocks::default_block(schema);
        default.parents = fitted.parents;
        default.attrs = fitted
            .attrs
            .into_iter()
            .filter(|(key, _)| cell_attr(key).is_some())
            .collect();
        if schema.validate_block(&default).is_ok() {
            default
        } else {
            crate::engine::blocks::default_block(schema)
        }
    }

    fn fit_mark(&self, mark: &Mark) -> Option<Mark> {
        if crate::engine::suggest::PartKind::of_mark(&mark.name).is_some() {
            return None;
        }
        let schema = self.doc.schema();
        let spec = schema.mark(&mark.name)?;
        let mut fitted = mark.clone();
        fitted.attrs.retain(|key, value| {
            spec.attr
                .as_ref()
                .is_some_and(|attr| attr.key == *key && attr.check(value).is_ok())
        });
        (schema.validate_mark(&fitted).is_ok() && is_allowed_mark(&fitted, schema))
            .then_some(fitted)
    }

    pub(crate) fn place_new_table(
        &mut self,
        start: usize,
        cells: &[FragmentBlock],
    ) -> Result<crate::model::TableId> {
        let (blocks, tables) = self.rebase_tables(start, cells);
        let [table] = tables.as_slice() else {
            return Err(crate::model::ModelError::BadTableEdit(
                "a new table is one table".into(),
            ));
        };
        self.doc
            .create_table(&table.id, &table.rows, &table.cols, &table.widths)?;
        self.paste_blocks(start, &blocks, true, Fit::Node)?;
        Ok(table.id.clone())
    }

    fn block_after_a_trailing_table(&mut self) -> Result<()> {
        let last = self.doc.block_count().checked_sub(1);
        let ends_in_a_cell = last
            .and_then(|i| self.doc.block(i))
            .is_some_and(|info| info.block.is_cell());
        if ends_in_a_cell {
            let default = crate::engine::blocks::default_block(self.doc.schema());
            self.doc.split_block(self.doc.len(), default)?;
        }
        Ok(())
    }

    fn rebase_tables(
        &self,
        start: usize,
        blocks: &[FragmentBlock],
    ) -> (Vec<FragmentBlock>, Vec<PastedTable>) {
        use crate::model::tables::WIDTH_ATTR;
        use crate::model::{COL_ATTR, COLSPAN_ATTR, ROW_ATTR, ROWSPAN_ATTR, TABLE_ATTR};

        let schema = self.doc.schema();
        let any = blocks
            .iter()
            .any(|b| schema.table_container(&b.block).is_some());
        if !any {
            return (blocks.to_vec(), Vec::new());
        }
        let container: Option<String> = schema.blocks().find(|s| s.table).map(|s| s.name.clone());
        let flat = |b: &FragmentBlock| {
            let mut block = b.block.clone().without_cell_attrs();
            if let Some(name) = &container {
                block.parents.retain(|p| p != name);
            }
            FragmentBlock {
                block,
                runs: b.runs.clone(),
            }
        };
        if !self.config.tables || self.cell_at(start).is_some() {
            return (blocks.iter().map(flat).collect(), Vec::new());
        }
        let mut cells: BTreeMap<&str, Vec<crate::model::tablemap::StoredCell>> = BTreeMap::new();
        for (index, b) in blocks.iter().enumerate() {
            let (Some(table), Some(row), Some(col)) =
                (b.block.cell_table(), b.block.cell_row(), b.block.cell_col())
            else {
                continue;
            };
            cells
                .entry(table)
                .or_default()
                .push(crate::model::tablemap::StoredCell {
                    row: row.to_owned(),
                    col: col.to_owned(),
                    rowspan: b.block.cell_rowspan(),
                    colspan: b.block.cell_colspan(),
                    header: b.block.cell_header(),
                    blocks: vec![index],
                });
        }
        let mut tables = Vec::new();
        let mut rewritten: Vec<Option<Block>> = vec![None; blocks.len()];
        let mut fill_after: BTreeMap<usize, Vec<Block>> = BTreeMap::new();
        for cells in cells.values() {
            let Some(grid) =
                crate::model::tablemap::place_cells(cells, crate::model::MAX_TABLE_CELLS)
            else {
                for &index in cells.iter().flat_map(|c| &c.blocks) {
                    rewritten[index] = Some(flat(&blocks[index]).block);
                }
                continue;
            };
            let id = crate::model::TableId::new();
            let rows: Vec<String> = (0..grid.height())
                .map(|_| crate::model::tables::new_axis_id())
                .collect();
            let cols: Vec<String> = (0..grid.width)
                .map(|_| crate::model::tables::new_axis_id())
                .collect();
            let mut widths = BTreeMap::new();
            let mut row_end: Vec<usize> = vec![0; grid.height()];
            let mut row_first: Vec<Option<(usize, bool)>> = vec![None; grid.height()];
            for cell in &grid.cells {
                let mut before: Option<Block> = None;
                for (n, &index) in cell.blocks.iter().enumerate() {
                    let mut block = blocks[index].block.clone();
                    let inside = container
                        .as_ref()
                        .and_then(|name| block.parents.iter().position(|p| p == name))
                        .map_or(0, |i| i + 1);
                    let mut level = inside;
                    while level < block.parents.len() {
                        let owned = schema
                            .parent_spec(&block.parents[level])
                            .is_some_and(|spec| spec.content != BlockContent::Container);
                        let owner = before.as_ref().is_some_and(|b| {
                            let path = b.parents.iter().chain(std::iter::once(&b.type_name));
                            path.take(level + 1).eq(block.parents[..=level].iter())
                        });
                        if owned && !owner {
                            block.parents.remove(level);
                        } else {
                            level += 1;
                        }
                    }
                    block
                        .attrs
                        .insert(TABLE_ATTR.to_owned(), id.as_str().into());
                    block
                        .attrs
                        .insert(ROW_ATTR.to_owned(), rows[cell.row].as_str().into());
                    block
                        .attrs
                        .insert(COL_ATTR.to_owned(), cols[cell.col].as_str().into());
                    block.attrs.remove(ROWSPAN_ATTR);
                    block.attrs.remove(COLSPAN_ATTR);
                    if let Some(width) = block.attrs.remove(WIDTH_ATTR).and_then(|w| w.as_int()) {
                        widths.entry(cols[cell.col].clone()).or_insert(width);
                    }
                    if n == 0 {
                        if cell.rowspan > 1 {
                            block = block.with_attr(ROWSPAN_ATTR, cell.rowspan as i64);
                        }
                        if cell.colspan > 1 {
                            block = block.with_attr(COLSPAN_ATTR, cell.colspan as i64);
                        }
                    }
                    before = Some(block.clone());
                    rewritten[index] = Some(block);
                    row_end[cell.row] = row_end[cell.row].max(index);
                }
                let first = &mut row_first[cell.row];
                if first.is_none_or(|(col, _)| cell.col < col) {
                    *first = Some((cell.col, cell.header));
                }
            }
            let chain = grid
                .cells
                .first()
                .and_then(|c| c.blocks.first())
                .map(|&index| {
                    let parents = &blocks[index].block.parents;
                    let upto = container
                        .as_ref()
                        .and_then(|name| parents.iter().rposition(|p| p == name))
                        .map_or(parents.len(), |i| i + 1);
                    parents[..upto].to_vec()
                })
                .unwrap_or_default();
            for (row, col) in grid.holes() {
                let mut block = Block::new(schema.default_block_name())
                    .with_parents(chain.clone())
                    .with_attr(TABLE_ATTR, id.as_str())
                    .with_attr(ROW_ATTR, rows[row].as_str())
                    .with_attr(COL_ATTR, cols[col].as_str());
                if row_first[row].is_some_and(|(_, header)| header) {
                    block = block.with_attr(crate::model::HEADER_ATTR, true);
                }
                fill_after.entry(row_end[row]).or_default().push(block);
            }
            tables.push(PastedTable {
                id,
                rows,
                cols,
                widths,
            });
        }
        let mut out = Vec::with_capacity(blocks.len());
        for (index, b) in blocks.iter().enumerate() {
            let block = rewritten[index].take().unwrap_or_else(|| {
                let mut block = b.block.clone();
                block.attrs.remove(WIDTH_ATTR);
                block
            });
            out.push(FragmentBlock {
                block,
                runs: b.runs.clone(),
            });
            for block in fill_after.remove(&index).into_iter().flatten() {
                out.push(FragmentBlock {
                    block,
                    runs: Vec::new(),
                });
            }
        }
        (out, tables)
    }

    fn spine_start(&self, block: &Block, reference: Option<&str>) -> Option<usize> {
        let schema = self.doc.schema();
        let default = schema.default_block_name();
        let spine: Vec<&str> = block
            .parents
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(block.type_name.as_str()))
            .collect();
        let mut take = None;
        for (d, name) in spine.iter().enumerate().rev() {
            if *name == default {
                continue;
            }
            if Some(*name) == reference {
                break;
            }
            if schema
                .parent_spec(name)
                .is_some_and(|spec| spec.instanced && !spec.defining)
            {
                break;
            }
            take = Some(d);
            if crate::engine::blocks::is_list_item_name(schema, name) {
                break;
            }
        }
        take
    }

    fn adoption(
        &self,
        pos: usize,
        info: &PositionedBlock,
        wanted: &Block,
        whole: bool,
    ) -> Option<Block> {
        let schema = self.doc.schema();
        let text = info.text_range();
        if pos != text.start {
            return None;
        }
        let target = &info.block;
        let reference = if text.is_empty() {
            target.parents.last().map(String::as_str)
        } else if crate::engine::blocks::is_list_item(schema, target) {
            Some(schema.default_block_name())
        } else {
            Some(target.type_name.as_str())
        };
        let take = if wanted.is_cell() || whole {
            0
        } else {
            match self.spine_start(wanted, reference) {
                Some(take) => take,
                None if text.is_empty() => {
                    let alignment = crate::model::Alignment::of(wanted);
                    return Some(crate::engine::blocks::aligned(target, alignment));
                }
                None => return None,
            }
        };
        if crate::engine::blocks::is_list_item(schema, target)
            && !crate::engine::blocks::is_list_item(schema, wanted)
        {
            return None;
        }
        let mut next = wanted.clone();
        let mut parents = target.parents.clone();
        parents.extend(wanted.parents.iter().skip(take).cloned());
        next.parents = parents;
        if crate::engine::blocks::is_list_item(schema, target)
            && crate::engine::blocks::is_list_item(schema, &next)
            && next.parents == target.parents
            && crate::engine::fitter::retypes_to(schema, &next, &target.type_name)
        {
            next.type_name = target.type_name.clone();
        }
        let before = info
            .index
            .checked_sub(1)
            .and_then(|i| self.doc.block(i))
            .map(|i| i.block);
        while let Some(level) =
            crate::model::validate::orphaned_level(schema, before.as_ref(), &next)
        {
            next.parents.remove(level);
        }
        Some(next)
    }

    fn landing(&self, pos: usize, info: &PositionedBlock, stands: bool, fit: Fit) -> Landing {
        let schema = self.doc.schema();
        if !stands {
            return Landing::Merged;
        }
        let text = info.text_range();
        if text.is_empty() {
            return if crate::engine::blocks::is_list_item(schema, &info.block) {
                Landing::After
            } else {
                Landing::Merged
            };
        }
        if pos >= text.end {
            return Landing::After;
        }
        if pos > text.start {
            return Landing::Between;
        }
        if crate::engine::blocks::is_list_item(schema, &info.block) {
            return if fit == Fit::Node && self.opens_its_list(info.index) {
                Landing::Before
            } else {
                Landing::Between
            };
        }
        if fit == Fit::Slice && info.block.type_name != schema.default_block_name() {
            return Landing::Between;
        }
        Landing::Before
    }

    fn opens_its_list(&self, index: usize) -> bool {
        self.tree()
            .ancestors(index)
            .iter()
            .rev()
            .find(|node| matches!(node.kind, crate::engine::tree::Kind::List { .. }))
            .is_none_or(|list| list.start == index)
    }

    fn context_at(&self, target: &Block) -> Vec<String> {
        let schema = self.doc.schema();
        let mut parents = target.parents.clone();
        if schema
            .block(&target.type_name)
            .is_some_and(|spec| spec.can_be_parent && spec.content == BlockContent::Text)
        {
            parents.push(target.type_name.clone());
        }
        parents
    }

    fn standing_block(
        &self,
        mut block: Block,
        context: &[String],
        target: &Block,
        cells: Option<&[String]>,
        first_in_cell: bool,
    ) -> Block {
        let mut parents = context.to_vec();
        if let Some(source) = cells {
            let own = block.parents.strip_prefix(source).unwrap_or(&block.parents);
            parents.extend(own.iter().cloned());
            block.parents = parents;
            return block;
        }
        block.parents = parents;
        let block = crate::engine::blocks::keep_cell(self.doc.schema(), target, block);
        if first_in_cell {
            block
        } else {
            crate::engine::blocks::not_cell_start(block)
        }
    }

    fn open_tail(&mut self, pos: usize, target: &Block) -> Result<()> {
        let schema = self.doc.schema();
        let tail = if crate::engine::blocks::is_list_item(schema, target) {
            crate::engine::blocks::default_block(schema)
        } else {
            crate::engine::blocks::continuation(target)
        };
        let tail = self.standing_block(tail, &self.context_at(target), target, None, false);
        self.doc.split_block(pos, tail)
    }

    fn starts_a_cell(&self, index: usize) -> bool {
        let Some(info) = self.doc.block(index) else {
            return false;
        };
        if !info.block.is_cell() {
            return false;
        }
        let before = index.checked_sub(1).and_then(|i| self.doc.block(i));
        before.is_none_or(|b| {
            (b.block.cell_table(), b.block.cell_row(), b.block.cell_col())
                != (
                    info.block.cell_table(),
                    info.block.cell_row(),
                    info.block.cell_col(),
                )
        })
    }

    fn demote_cell_start(&mut self, index: usize) -> Result<()> {
        let Some(info) = self.doc.block(index) else {
            return Ok(());
        };
        let next = crate::engine::blocks::not_cell_start(info.block.clone());
        if next == info.block {
            return Ok(());
        }
        self.doc.set_block_type(index, next)
    }

    fn below_floor<'a>(&self, original: &Block, chain: &'a [String]) -> &'a [String] {
        let schema = self.doc.schema();
        match schema.table_container(original) {
            Some(table) if original.is_cell() => {
                let upto = chain.iter().position(|name| name == table);
                &chain[upto.map_or(0, |i| i + 1)..]
            }
            _ => chain,
        }
    }

    fn slice_chain(&self, original: &Block, block: &Block) -> Vec<String> {
        let schema = self.doc.schema();
        match schema.table_container(original) {
            Some(table) if block.is_cell() => {
                let upto = block.parents.iter().position(|n| n == table);
                block.parents[upto.map_or(0, |i| i + 1)..].to_vec()
            }
            _ => block.parents.clone(),
        }
    }

    fn pasted_table_level(&self, block: &Block, original: &Block) -> Option<usize> {
        if !block.is_cell() || block.cell_table() == original.cell_table() {
            return None;
        }
        self.doc.schema().table_level(block)
    }

    fn frontier_after_closed(
        &self,
        first: &Block,
        stand_in: &[String],
        original: &Block,
        wrapped: usize,
    ) -> Frontier {
        let schema = self.doc.schema();
        let chain = self.below_floor(original, stand_in);
        match (self.pasted_table_level(first, original), first.cell_table()) {
            (Some(at), Some(table)) => {
                let mut frontier =
                    Frontier::after_closed(schema, chain, &first.parents[..at], wrapped);
                frontier.stands_beside(table, chain);
                frontier
            }
            _ => Frontier::after_closed(schema, chain, &self.slice_chain(original, first), wrapped),
        }
    }

    fn frontier_after_merge(
        &self,
        first: &Block,
        target: &Block,
        original: &Block,
        adopted: bool,
    ) -> Frontier {
        let schema = self.doc.schema();
        if let (Some(at), Some(table)) =
            (self.pasted_table_level(first, original), first.cell_table())
        {
            let outside = match schema.table_level(target) {
                Some(level) if target.cell_table() == Some(table) => &target.parents[..level],
                _ => self.below_floor(original, &target.parents),
            };
            let mut frontier =
                Frontier::after_merge(schema, outside, None, &first.parents[..at], None, adopted);
            frontier.stands_beside(table, outside);
            return frontier;
        }
        Frontier::after_merge(
            schema,
            self.below_floor(original, &target.parents),
            Some(&target.type_name),
            &self.slice_chain(original, first),
            Some(&first.type_name),
            adopted,
        )
    }

    fn fitted(&self, pos: usize, frontier: &mut Frontier, raw: Block, original: &Block) -> Block {
        let schema = self.doc.schema();
        let table = self.pasted_table_level(&raw, original);
        let mut slice = raw;
        if table.is_none() {
            slice.parents = self.slice_chain(original, &slice);
        }
        let placed = frontier.place(schema, slice, table);
        let before = self.caret_block(pos).block;
        let drop_orphaned = |mut block: Block| {
            while let Some(level) =
                crate::model::validate::orphaned_level(schema, Some(&before), &block)
            {
                block.parents.remove(level);
            }
            block
        };
        if table.is_some() {
            let at = schema.table_level(&placed).unwrap_or(0);
            let mut outside = Block::new(placed.type_name.clone());
            outside.parents = placed.parents[..at].to_vec();
            let outside = drop_orphaned(outside);
            let mut block = placed;
            block.parents.splice(..at, outside.parents);
            return block;
        }
        drop_orphaned(crate::engine::blocks::not_cell_start(
            self.in_cell_of(original, placed),
        ))
    }

    fn pasted_block(&self, block: &FragmentBlock, target: &Block) -> Block {
        self.in_cell_of(target, self.wanted_block(block))
    }

    fn wanted_block(&self, block: &FragmentBlock) -> Block {
        let schema = self.doc.schema();
        let is_atom = crate::engine::blocks::is_atom(schema, &block.block);
        if !self.config.allows_block(&block.block) || (is_atom && !block.is_empty()) {
            crate::engine::blocks::default_block(schema)
        } else {
            block.block.clone()
        }
    }

    fn in_cell_of(&self, target: &Block, wanted: Block) -> Block {
        if wanted.is_cell() {
            return wanted;
        }
        crate::engine::blocks::keep_cell(self.doc.schema(), target, wanted)
    }

    fn paste_annotations(
        &mut self,
        spans: &BTreeMap<String, Vec<Range>>,
        annotations: &[FragmentAnnotation],
    ) -> Result<()> {
        for annotation in annotations {
            let Some(ranges) = spans.get(&annotation.id) else {
                continue;
            };
            if !self.config.allows_annotation(&annotation.kind) {
                continue;
            }
            if self
                .doc
                .schema()
                .annotation_mark(&annotation.kind)
                .is_none()
            {
                continue;
            }
            for range in ranges {
                if range.is_empty() {
                    continue;
                }
                self.doc.annotate(
                    *range,
                    &Annotation::new(annotation.kind.clone(), annotation.payload.clone()),
                )?;
            }
        }
        Ok(())
    }

    fn paste_blocks(
        &mut self,
        start: usize,
        blocks: &[FragmentBlock],
        adopt: bool,
        fit: Fit,
    ) -> Result<(Pasted, BTreeMap<String, Vec<Range>>)> {
        let mut target = self.caret_block(start).block.clone();
        let original = target.clone();
        let mut pos = start;
        let mut standing = false;
        let mut stand_in: Vec<String> = Vec::new();
        let mut join_tail = false;
        let mut wrapped = 0;
        let mut adopted = false;
        let mut replaced: Option<crate::model::Cursor> = None;
        let mut demote: Option<usize> = None;
        let cells = blocks.first().is_some_and(|b| b.block.is_cell());
        let rebase: Vec<String> = match blocks.first() {
            Some(first) if cells => {
                let mut source = first.block.parents.clone();
                source.truncate(self.doc.schema().table_level(&first.block).unwrap_or(0));
                source
            }
            _ => Vec::new(),
        };
        let ends_open = blocks.last().is_some_and(|last| {
            !last.block.is_cell()
                && !crate::engine::blocks::is_atom(self.doc.schema(), &self.wanted_block(last))
        });
        if let Some(first) = blocks.first() {
            let wanted = self.pasted_block(first, &target);
            let block = self.caret_block(start);
            let stands = cells
                || fit == Fit::Node
                || crate::engine::blocks::is_atom(self.doc.schema(), &wanted);
            let landing = self.landing(start, &block, stands, fit);
            match landing {
                Landing::Merged => {
                    if adopt
                        && let Some(next) = self.adoption(
                            start,
                            &block,
                            &self.wanted_block(first),
                            fit == Fit::Node,
                        )
                        && let next = self.in_cell_of(&target, next)
                        && next != block.block
                    {
                        if next.is_cell() {
                            self.doc.open_block_before_tail(block.range.start, next)?;
                            replaced = Some(self.doc.cursor_at(start)?);
                        } else {
                            self.retype_block(block.index, next)?;
                        }
                        target = self.caret_block(start).block.clone();
                        adopted = true;
                    }
                }
                Landing::Before => {
                    standing = true;
                    let opening = if cells {
                        rebase.clone()
                    } else {
                        self.slice_chain(&original, &self.wanted_block(first))
                    };
                    let schema = self.doc.schema();
                    wrapped = opening
                        .iter()
                        .take_while(|name| {
                            schema
                                .parent_spec(name)
                                .is_some_and(|spec| spec.content == BlockContent::Container)
                        })
                        .count();
                    stand_in = target.parents.clone();
                    stand_in.extend(opening[..wrapped].iter().cloned());
                    join_tail = ends_open;
                    pos = block.range.start;
                    if self.starts_a_cell(block.index) {
                        demote = Some(block.index + 1);
                    }
                }
                Landing::After => {
                    standing = true;
                    stand_in = self.context_at(&target);
                    pos = block.text_range().end;
                }
                Landing::Between => {
                    standing = true;
                    stand_in = self.context_at(&target);
                    if !ends_open {
                        self.open_tail(start, &target)?;
                    }
                }
            }
            if fit == Fit::Node && !cells && !matches!(landing, Landing::Before) {
                let schema = self.doc.schema();
                let chain = self.wanted_block(first).parents;
                wrapped = chain
                    .iter()
                    .take_while(|name| {
                        schema
                            .parent_spec(name)
                            .is_some_and(|spec| spec.content == BlockContent::Container)
                    })
                    .count();
                stand_in.extend(chain[..wrapped].iter().cloned());
            }
        }
        let mut frontier = blocks.first().map(|first| {
            let first = self.wanted_block(first);
            if standing {
                self.frontier_after_closed(&first, &stand_in, &original, wrapped)
            } else {
                self.frontier_after_merge(&first, &target, &original, adopted)
            }
        });
        let mut spans_by_annotation: BTreeMap<String, Vec<Range>> = BTreeMap::new();
        let mut markers: Vec<usize> = Vec::new();
        for (i, block) in blocks.iter().enumerate() {
            if i > 0 || standing {
                let next = self.wanted_block(block);
                let next = if i == 0 {
                    let next = self.in_cell_of(&target, next);
                    let cells = cells.then_some(rebase.as_slice());
                    let first_in_cell = demote.is_some();
                    self.standing_block(next, &stand_in, &target, cells, first_in_cell)
                } else {
                    let frontier = frontier.as_mut().expect("made from the first block");
                    self.fitted(pos, frontier, next, &original)
                };
                self.doc.open_block_before_tail(pos, next)?;
                if i == 0
                    && let Some(index) = demote.take()
                {
                    self.demote_cell_start(index)?;
                }
                markers.push(pos);
                pos += 1;
            }
            let start = pos;
            let mut spans: Vec<(Range, &FragmentRun)> = Vec::new();
            if block.has_tokens() {
                let tree = crate::engine::clipboard::inline_tree(&block.runs);
                pos = self.paste_inline(pos, &block.runs, &tree, &mut spans)?;
            } else {
                for run in &block.runs {
                    pos = self.paste_run(pos, run, &mut spans)?;
                }
            }
            for (r, run) in &spans {
                for id in &run.annotations {
                    let stretches = spans_by_annotation.entry(id.clone()).or_default();
                    match stretches.last_mut() {
                        Some(last) if (last.end..r.start).all(|p| markers.contains(&p)) => {
                            last.end = r.end;
                        }
                        _ => stretches.push(*r),
                    }
                }
            }
            if pos == start {
                continue;
            }
            if self.config.formatting {
                let inserted = Range::new(start, pos);
                let inherited = self.doc.marks_at(start);
                for mark in &inherited {
                    self.doc.set_mark(inserted, mark, false)?;
                }
                for (r, run) in &spans {
                    for mark in &run.formatting {
                        self.doc.set_mark(*r, mark, true)?;
                    }
                }
            }
        }
        if join_tail {
            self.doc.join_block(pos)?;
        }
        if let Some(cursor) = replaced {
            let marker = self.doc.position(&cursor)?;
            let before = self.caret_block(marker);
            if crate::engine::blocks::is_atom(self.doc.schema(), &before.block) {
                self.demote_cell_start(before.index + 1)?;
            } else {
                self.doc.join_block(marker)?;
            }
        }
        let ends_closed = self.close_after_paste(pos, &original)?;
        if !ends_closed {
            self.continue_the_pasted_list(pos, &original)?;
        }
        self.doc.adopt_orphans(pos)?;
        let last = self.caret_block(pos);
        if ends_closed
            && pos < self.doc.len()
            && !crate::engine::blocks::is_atom(self.doc.schema(), &last.block)
        {
            pos += 1;
        }
        let last = last.index;
        Ok((Pasted { caret: pos, last }, spans_by_annotation))
    }

    fn close_after_paste(&mut self, pos: usize, original: &Block) -> Result<bool> {
        let schema = self.doc.schema();
        let last = self.caret_block(pos);
        let closed = crate::engine::blocks::is_atom(schema, &last.block)
            || (last.block.is_cell() && last.block.cell_table() != original.cell_table());
        if !closed || last.text_range().end <= pos {
            return Ok(closed);
        }
        let inside = self.context_at(original);
        let in_item =
            inside.len() > original.parents.len() && last.block.parents.starts_with(&inside);
        let mut tail = if in_item {
            let mut paragraph = crate::engine::blocks::default_block(schema);
            paragraph.parents = inside;
            paragraph
        } else {
            crate::engine::blocks::continuation(original)
        };
        tail = crate::engine::blocks::keep_cell(schema, original, tail);
        tail = crate::engine::blocks::not_cell_start(tail);
        while let Some(level) =
            crate::model::validate::orphaned_level(schema, Some(&last.block), &tail)
        {
            tail.parents.remove(level);
        }
        self.doc.split_block(pos, tail)?;
        Ok(true)
    }

    fn continue_the_pasted_list(&mut self, pos: usize, original: &Block) -> Result<()> {
        let last = self.caret_block(pos);
        let (from, to) = (original.type_name.clone(), last.block.type_name.clone());
        let schema = self.doc.schema();
        if from == to
            || last.block.parents != original.parents
            || !crate::engine::blocks::is_list_item(schema, original)
            || !crate::engine::blocks::is_list_item(schema, &last.block)
        {
            return Ok(());
        }
        let in_its_cell = |b: &Block| {
            (b.cell_table(), b.cell_row(), b.cell_col())
                == (
                    original.cell_table(),
                    original.cell_row(),
                    original.cell_col(),
                )
        };
        let depth = original.parents.len();
        let mut index = last.index + 1;
        while let Some(info) = self.doc.block(index) {
            let mut block = info.block.clone();
            if !in_its_cell(&block) {
                break;
            }
            if block.parents.len() > depth
                && block.parents[..depth] == original.parents[..]
                && block.parents[depth] == from
            {
                block.parents[depth] = to.clone();
            } else if block.type_name == from
                && block.parents == original.parents
                && crate::engine::fitter::retypes_to(self.doc.schema(), &block, &to)
            {
                block.type_name = to.clone();
            } else {
                break;
            }
            self.doc.set_block_type(index, block)?;
            index += 1;
        }
        Ok(())
    }

    fn paste_run<'r>(
        &mut self,
        pos: usize,
        run: &'r FragmentRun,
        spans: &mut Vec<(Range, &'r FragmentRun)>,
    ) -> Result<usize> {
        if let Some(atom) = self
            .atom_to_paste(run)
            .filter(|atom| self.doc.inline_content_allows(pos, &atom.family))
        {
            self.doc.insert_atom(pos, &atom.family, &atom.meta)?;
            spans.push((Range::new(pos, pos + 1), run));
            return Ok(pos + 1);
        }
        let text = run.plain_text();
        if text.is_empty() {
            return Ok(pos);
        }
        let n = text.chars().count();
        self.doc.insert(pos, &text)?;
        spans.push((Range::new(pos, pos + n), run));
        Ok(pos + n)
    }

    fn paste_inline<'r>(
        &mut self,
        mut pos: usize,
        runs: &'r [FragmentRun],
        level: &[crate::engine::clipboard::RunNode<'r>],
        spans: &mut Vec<(Range, &'r FragmentRun)>,
    ) -> Result<usize> {
        use crate::engine::clipboard::RunNode;
        for node in level {
            match node {
                RunNode::Run(i) => pos = self.paste_run(pos, &runs[*i], spans)?,
                RunNode::Inline { children, .. } => match self.kept_node(pos, runs, node) {
                    Some((content, layout)) => {
                        let end = self.doc.insert_inline_fragment(pos, &content)?;
                        for (offset, i) in layout {
                            let run = &runs[i];
                            let len = if run.atom.is_some() || run.token.is_some() {
                                1
                            } else {
                                run.plain_text().chars().count()
                            };
                            spans.push((Range::new(pos + offset, pos + offset + len), run));
                        }
                        pos = end;
                    }
                    None => pos = self.paste_inline(pos, runs, children, spans)?,
                },
            }
        }
        Ok(pos)
    }

    fn kept_node(
        &self,
        pos: usize,
        runs: &[FragmentRun],
        node: &crate::engine::clipboard::RunNode<'_>,
    ) -> Option<(crate::model::InlineFragment, Vec<(usize, usize)>)> {
        let crate::engine::clipboard::RunNode::Inline {
            token, open, close, ..
        } = node
        else {
            return None;
        };
        let whole = open.is_some() && close.is_some();
        if !whole {
            let joins = self
                .doc
                .inline_at(pos)
                .first()
                .is_some_and(|holding| holding.family() == token.family);
            if joins || !self.keeps_cut(node) {
                return None;
            }
        }
        let mut layout = Vec::new();
        let item = self.pasted_item(runs, node, 0, &mut layout)?;
        let content = crate::model::InlineFragment::new().item(item);
        self.doc.check_inline_fragment(pos, &content).ok()?;
        Some((content, layout))
    }

    fn keeps_cut(&self, node: &crate::engine::clipboard::RunNode<'_>) -> bool {
        let crate::engine::clipboard::RunNode::Inline { token, open, .. } = node else {
            return false;
        };
        let Some(spec) = self.doc.schema().inline(&token.family) else {
            return false;
        };
        match spec.paste_open {
            crate::model::PasteOpen::Unwrap => false,
            crate::model::PasteOpen::Close => true,
            _ => open.is_some(),
        }
    }

    fn pasted_item(
        &self,
        runs: &[FragmentRun],
        node: &crate::engine::clipboard::RunNode<'_>,
        base: usize,
        layout: &mut Vec<(usize, usize)>,
    ) -> Option<crate::model::InlineItem> {
        let crate::engine::clipboard::RunNode::Inline {
            token,
            open,
            close,
            children,
        } = node
        else {
            return None;
        };
        self.doc.schema().inline(&token.family)?;
        if let Some(i) = open {
            layout.push((base, *i));
        }
        let mut content = crate::model::InlineFragment::new();
        let mut at = base + 1;
        self.pasted_content(runs, children, &mut content, &mut at, layout);
        if let Some(i) = close {
            layout.push((at, *i));
        }
        Some(crate::model::InlineItem::Inline {
            family: token.family.clone(),
            attrs: token.attrs.clone(),
            content,
            id: Some(token.id.clone()),
        })
    }

    fn pasted_content(
        &self,
        runs: &[FragmentRun],
        level: &[crate::engine::clipboard::RunNode<'_>],
        content: &mut crate::model::InlineFragment,
        at: &mut usize,
        layout: &mut Vec<(usize, usize)>,
    ) {
        use crate::engine::clipboard::RunNode;
        for node in level {
            match node {
                RunNode::Run(i) => {
                    let run = &runs[*i];
                    if let Some(atom) = self.atom_to_paste(run) {
                        *content = std::mem::take(content).atom(&atom.family, atom.meta.clone());
                        layout.push((*at, *i));
                        *at += 1;
                        continue;
                    }
                    let text = run.plain_text();
                    if text.is_empty() {
                        continue;
                    }
                    layout.push((*at, *i));
                    *at += text.chars().count();
                    *content = std::mem::take(content).text(text);
                }
                RunNode::Inline {
                    open,
                    close,
                    children,
                    ..
                } => {
                    let whole = open.is_some() && close.is_some();
                    let mut sub = Vec::new();
                    let item = (whole || self.keeps_cut(node))
                        .then(|| self.pasted_item(runs, node, *at, &mut sub))
                        .flatten();
                    match item {
                        Some(item) => {
                            let len = crate::model::InlineFragment::new().item(item.clone()).len();
                            *content = std::mem::take(content).item(item);
                            layout.extend(sub);
                            *at += len;
                        }
                        None => self.pasted_content(runs, children, content, at, layout),
                    }
                }
            }
        }
    }

    pub(crate) fn refuse_unfit(&self, fragment: &Fragment) -> Result<()> {
        self.refuse(fragment, true)
    }

    fn refuse(&self, fragment: &Fragment, surface: bool) -> Result<()> {
        use crate::model::ModelError;
        let schema = self.doc.schema();
        let unfit = |what: String| Err(ModelError::DoesNotFit(what));
        for block in &fragment.blocks {
            schema
                .validate_block(&block.block)
                .map_err(ModelError::Schema)?;
            if surface && !self.config.allows_block(&block.block) {
                return unfit(format!("{:?} blocks here", block.block.type_name));
            }
            if surface
                && !self.config.tables
                && (block.block.is_cell() || schema.table_container(&block.block).is_some())
            {
                return unfit("tables here".into());
            }
            for run in &block.runs {
                for mark in &run.formatting {
                    schema.validate_mark(mark).map_err(ModelError::Schema)?;
                    let fits = self.config.formatting && self.fit_mark(mark).as_ref() == Some(mark);
                    if surface && !fits {
                        return unfit(format!("the {:?} mark here", mark.name));
                    }
                }
                if let Some(atom) = &run.atom {
                    if schema.atomic_mark(&atom.family).is_none() {
                        return Err(ModelError::NotAnAtomFamily(atom.family.clone()));
                    }
                    if surface && !self.config.atoms {
                        return unfit(format!("{:?} atoms here", atom.family));
                    }
                }
                if let Some(token) = &run.token
                    && schema.inline(&token.family).is_none()
                {
                    return Err(ModelError::NotAnInlineFamily(token.family.clone()));
                }
            }
        }
        for annotation in &fragment.annotations {
            if schema.annotation_mark(&annotation.kind).is_none() {
                return Err(ModelError::NotAnAnnotationFamily(annotation.kind.clone()));
            }
            if surface && !self.config.allows_annotation(&annotation.kind) {
                return unfit(format!("{:?} annotations here", annotation.kind));
            }
        }
        if surface && self.fit_to_schema(&fragment.blocks) != fragment.blocks {
            return unfit("these blocks as they are".into());
        }
        Ok(())
    }

    pub(crate) fn insert_fragment_at(&mut self, pos: usize, fragment: &Fragment) -> Result<()> {
        self.refuse_unfit(fragment)?;
        let fit = self.fit_of(&fragment.blocks, false, fragment.closed);
        self.paste_typed_content(
            pos,
            &fragment.blocks,
            &fragment.annotations,
            &fragment.containers,
            true,
            fit,
        )?;
        Ok(())
    }

    pub(crate) fn insert_whole_blocks(
        &mut self,
        at: usize,
        retype: Option<usize>,
        fragment: &Fragment,
        surface: bool,
    ) -> Result<Vec<usize>> {
        self.refuse(fragment, surface)?;
        let (blocks, instances) = self.adopt_instances(&fragment.blocks, &fragment.containers);
        let (blocks, tables) = self.rebase_tables(at, &blocks);
        for table in &tables {
            self.doc
                .create_table(&table.id, &table.rows, &table.cols, &table.widths)?;
        }
        let mut pos = at;
        let mut opened = Vec::with_capacity(blocks.len());
        let mut markers: Vec<usize> = Vec::new();
        let mut spans_by_annotation: BTreeMap<String, Vec<Range>> = BTreeMap::new();
        for (i, block) in blocks.iter().enumerate() {
            match retype.filter(|_| i == 0) {
                Some(index) => {
                    self.doc.set_block_type(index, block.block.clone())?;
                    pos = self.doc.cache.block_start(index) + 1;
                }
                None => {
                    self.doc.open_block_at(pos, block.block.clone())?;
                    markers.push(pos);
                    pos += 1;
                }
            }
            opened.push(pos);
            let start = pos;
            let mut spans: Vec<(Range, &FragmentRun)> = Vec::new();
            if block.has_tokens() {
                let tree = crate::engine::clipboard::inline_tree(&block.runs);
                pos = self.paste_inline(pos, &block.runs, &tree, &mut spans)?;
            } else {
                for run in &block.runs {
                    pos = self.paste_run(pos, run, &mut spans)?;
                }
            }
            for (r, run) in &spans {
                for id in &run.annotations {
                    let stretches = spans_by_annotation.entry(id.clone()).or_default();
                    match stretches.last_mut() {
                        Some(last) if (last.end..r.start).all(|p| markers.contains(&p)) => {
                            last.end = r.end;
                        }
                        _ => stretches.push(*r),
                    }
                }
            }
            if pos > start {
                let inserted = Range::new(start, pos);
                for mark in &self.doc.marks_at(start) {
                    self.doc.set_mark(inserted, mark, false)?;
                }
                for (r, run) in &spans {
                    for mark in &run.formatting {
                        self.doc.set_mark(*r, mark, true)?;
                    }
                }
            }
        }
        self.paste_annotations(&spans_by_annotation, &fragment.annotations)?;
        self.write_pasted_instances(&instances)?;
        Ok(opened
            .into_iter()
            .map(|text| self.doc.cache.block_index_at(text - 1))
            .collect())
    }

    fn atom_to_paste<'a>(&self, run: &'a FragmentRun) -> Option<&'a FragmentAtom> {
        let atom = run.atom.as_ref()?;
        if !self.config.atoms {
            return None;
        }
        self.doc.schema().atomic_mark(&atom.family).map(|_| atom)
    }
}

fn omitted_whole(hidden: &crate::engine::hidden::Hidden, block: &PositionedBlock) -> bool {
    if !hidden.hides_block(block.index) {
        return false;
    }
    let text = block.text_range();
    let probe = if text.is_empty() {
        block.range.start
    } else {
        text.start
    };
    let omitted = hidden.omitted();
    let i = omitted.partition_point(|span| span.end <= probe);
    omitted
        .get(i)
        .is_some_and(|span| span.start <= probe && span.end >= text.end.max(probe + 1))
}

fn with_shown_letters(
    pieces: &[(Range, FragmentRun)],
    shown: &[crate::engine::drawn::DrawnRun],
) -> Option<Vec<(Range, FragmentRun)>> {
    let over = |at: &Range| {
        let first = shown.partition_point(|run| run.pos + run.replaces <= at.start);
        shown[first..]
            .iter()
            .take_while(|run| run.pos < at.end)
            .collect::<Vec<_>>()
    };
    if pieces.iter().all(|(at, _)| over(at).is_empty()) {
        return None;
    }
    Some(
        pieces
            .iter()
            .map(|(at, run)| {
                let runs = over(at);
                if runs.is_empty() || run.atom.is_some() || run.token.is_some() {
                    return (*at, run.clone());
                }
                let text = (at.start..)
                    .zip(run.text.chars())
                    .map(|(pos, c)| {
                        runs.iter()
                            .find(|shown| shown.pos <= pos && pos < shown.pos + shown.replaces)
                            .and_then(|shown| shown.text.chars().nth(pos - shown.pos))
                            .unwrap_or(c)
                    })
                    .collect();
                (
                    *at,
                    FragmentRun {
                        text,
                        ..run.clone()
                    },
                )
            })
            .collect(),
    )
}

fn with_drawn(
    pieces: &[(Range, FragmentRun)],
    here: &[&crate::engine::drawn::DrawnRun],
) -> Vec<FragmentRun> {
    let drawn_runs = |run: &crate::engine::drawn::DrawnRun| -> Vec<FragmentRun> {
        run.mark_pieces()
            .into_iter()
            .map(|(chars, marks)| {
                let text: String = run
                    .text
                    .chars()
                    .skip(chars.start)
                    .take(chars.len())
                    .collect();
                FragmentRun::new(text, marks.clone())
                    .annotated([crate::engine::clipboard::DRAWN_RUN])
            })
            .collect()
    };
    let mut out = Vec::with_capacity(pieces.len() + here.len());
    let mut next = here.iter().peekable();
    for (at, run) in pieces {
        let plain = run.atom.is_none() && run.token.is_none();
        let mut rest = run.clone();
        let mut from = at.start;
        while let Some(drawn) = next.peek() {
            if drawn.pos > at.start && (drawn.pos >= at.end || !plain) {
                break;
            }
            if drawn.pos > from {
                let cut = rest
                    .text
                    .char_indices()
                    .nth(drawn.pos - from)
                    .map_or(rest.text.len(), |(byte, _)| byte);
                let mut head = rest.clone();
                head.text.truncate(cut);
                rest.text.drain(..cut);
                out.push(head);
                from = drawn.pos;
            }
            out.extend(drawn_runs(drawn));
            next.next();
        }
        if !rest.text.is_empty() || !plain {
            out.push(rest);
        }
    }
    out.extend(next.flat_map(|drawn| drawn_runs(drawn)));
    out
}
