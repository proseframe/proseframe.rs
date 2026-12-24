use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use crate::store::{At, Element, Entry, Map, Scalar, Store, Value};

use crate::model::blocks::Block;
use crate::model::document::{Change, Document};
use crate::model::error::{ModelError, Result};
use crate::model::instances::InstanceId;
use crate::model::schema::Schema;
use crate::model::tablemap::{Problem, TableMap};
use crate::model::tables::{CELL_ATTRS, COLS_KEY, REQUIRED_CELL_ATTRS, ROWS_KEY, TableId};
use crate::model::undo::Step;
use crate::model::validate::orphaned_level;

#[derive(Debug)]
pub(crate) enum Scope {
    Everywhere,
    Blocks(Range<usize>),
}

const GIVEN_TO: &str = "givenTo";

pub(crate) fn leading_text_block(schema: &Schema) -> Map {
    Block::new(schema.default_block_name()).to_map()
}

pub(crate) fn give_leading_text_a_block(store: &mut dyn Store, schema: &Schema) -> Result<bool> {
    if matches!(store.element_at(0), Some((Element::Block(_), _))) {
        return Ok(false);
    }
    let mut block = leading_text_block(schema);
    if let Some((_, letter)) = store.element_at(0) {
        block.insert(GIVEN_TO.to_owned(), Value::from(letter.as_str()));
    }
    store.insert_block(0, &block)?;
    Ok(true)
}

pub(crate) fn drop_a_block_given_twice(store: &mut dyn Store, schema: &Schema) -> Result<bool> {
    let given = |store: &dyn Store, pos: usize| -> Option<(Scalar, bool)> {
        let Some((Element::Block(marker), _)) = store.element_at(pos) else {
            return None;
        };
        let Some(Entry::Scalar(letter)) = store.get(&marker, At::Key(GIVEN_TO)) else {
            return None;
        };
        let Ok(Value::Map(mut now)) = store.hydrate(&marker) else {
            return None;
        };
        now.remove(GIVEN_TO);
        Some((letter, now == leading_text_block(schema)))
    };
    let mut dropped = false;
    while let Some((letter, first_plain)) = given(store, 0) {
        let next = (1..store.len())
            .find(|&pos| matches!(store.element_at(pos), Some((Element::Block(_), _))));
        let Some((next, (_, next_plain))) = next.and_then(|next| {
            let twice = given(store, next).filter(|(of, _)| *of == letter)?;
            Some((next, twice))
        }) else {
            break;
        };
        if next_plain {
            store.delete(next, 1)?;
        } else if first_plain && next == 1 {
            store.delete(0, 1)?;
        } else {
            break;
        }
        dropped = true;
    }
    Ok(dropped)
}

fn table_of<'a>(schema: &Schema, block: &'a Block) -> Option<&'a str> {
    block
        .cell_table()
        .filter(|_| schema.table_level(block).is_some())
}

fn runs_of(schema: &Schema, blocks: &[Block], id: &str) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut start = 0;
    for run in blocks.chunk_by(|a, b| table_of(schema, a) == table_of(schema, b)) {
        if table_of(schema, &run[0]) == Some(id) {
            runs.push(start..start + run.len());
        }
        start += run.len();
    }
    runs
}

fn cells_of(blocks: &[Block]) -> BTreeSet<(Option<&str>, Option<&str>)> {
    blocks
        .iter()
        .map(|block| (block.cell_row(), block.cell_col()))
        .collect()
}

fn run_to_keep(blocks: &[Block], runs: &[Range<usize>]) -> usize {
    let weight = |run: &Range<usize>| (cells_of(&blocks[run.clone()]).len(), run.len());
    let mut keep = 0;
    for (n, run) in runs.iter().enumerate() {
        if weight(run) > weight(&runs[keep]) {
            keep = n;
        }
    }
    keep
}

fn cell_key<'a>(schema: &Schema, block: &'a Block) -> Option<(&'a str, &'a str, &'a str)> {
    Some((
        table_of(schema, block)?,
        block.cell_row()?,
        block.cell_col()?,
    ))
}

fn out_of_its_table(schema: &Schema, block: &Block) -> Option<Block> {
    let level = schema.table_level(block)?;
    let mut out = block.clone().without_cell_attrs();
    out.parents.remove(level);
    Some(out)
}

enum Lines {
    Grid(Arc<TableMap>),
    Read {
        rows: BTreeSet<String>,
        cols: BTreeSet<String>,
    },
}

impl Lines {
    fn of_grid(doc: &Document, id: &TableId) -> Option<Lines> {
        doc.table(id).map(Lines::Grid)
    }

    fn read(doc: &Document, id: &TableId) -> Lines {
        let (rows, cols) = doc.table_lines(id);
        Lines::Read {
            rows: rows.into_iter().collect(),
            cols: cols.into_iter().collect(),
        }
    }

    fn lack_the_cell_of(&self, block: &Block) -> bool {
        let (Some(row), Some(col)) = (block.cell_row(), block.cell_col()) else {
            return false;
        };
        match self {
            Lines::Grid(map) => {
                !map.problems()
                    .iter()
                    .any(|p| matches!(p, Problem::Oversized { .. }))
                    && (map.row_index(row).is_none() || map.col_index(col).is_none())
            }
            Lines::Read { rows, cols } => !rows.contains(row) || !cols.contains(col),
        }
    }
}

fn out_of_a_gone_cell(
    schema: &Schema,
    tables: &BTreeMap<String, Lines>,
    block: &Block,
) -> Option<Block> {
    if lacks_its_cell_attrs(schema, block) {
        return out_of_its_table(schema, block);
    }
    let id = block.cell_table()?;
    if tables
        .get(id)
        .is_some_and(|lines| !lines.lack_the_cell_of(block))
    {
        return None;
    }
    out_of_its_table(schema, block)
}

fn lacks_its_cell_attrs(schema: &Schema, block: &Block) -> bool {
    schema.table_level(block).is_some() && !block.is_cell()
}

fn into_cell(schema: &Schema, cell: &Block, block: &Block) -> Option<Block> {
    if schema.table_level(block).is_some() {
        return None;
    }
    let level = schema.table_level(cell)?;
    let outer = &cell.parents[..level];
    let shared = outer
        .iter()
        .zip(&block.parents)
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = block.clone();
    out.parents = cell.parents[..=level]
        .iter()
        .chain(&block.parents[shared..])
        .cloned()
        .collect();
    for key in REQUIRED_CELL_ATTRS {
        out.attrs.insert(key.to_owned(), cell.attr(key)?.clone());
    }
    Some(out)
}

impl Document {
    pub(crate) fn scope_to_check(&self) -> Option<Scope> {
        let Some(changes) = self.checked.and_then(|mark| self.changes_since(mark)) else {
            return Some(Scope::Everywhere);
        };
        self.scope_of(changes, None, false)
    }

    fn scope_of_local_repair(&self, lists_moved: bool) -> Option<Scope> {
        let window = self
            .repaired
            .and_then(|(mark, count)| Some((self.changes_since(mark)?, count)));
        let Some((changes, count)) = window.filter(|_| !lists_moved) else {
            return Some(Scope::Everywhere);
        };
        let pending = self.pending_change();
        self.scope_of(changes.iter().chain(pending.as_ref()), Some(count), true)
    }

    fn scope_of<'a>(
        &self,
        changes: impl IntoIterator<Item = &'a Change>,
        mut count: Option<usize>,
        tables_everywhere: bool,
    ) -> Option<Scope> {
        let mut touched: Option<Range<usize>> = None;
        for change in changes {
            let removed_table = change
                .objects
                .named()
                .iter()
                .any(|name| TableId::parse(name).is_some() && !self.has_object(name));
            let named_table = tables_everywhere
                && (change.objects.is_unknown()
                    || change
                        .objects
                        .named()
                        .iter()
                        .any(|name| TableId::parse(name).is_some()));
            let moved = count.map_or(0, |before| change.block_count as isize - before as isize);
            if removed_table || named_table || (change.blocks.is_empty() && moved != 0) {
                return Some(Scope::Everywhere);
            }
            count = Some(change.block_count);
            let (start, end) = (change.blocks.start, change.blocks.end);
            if start == end {
                continue;
            }
            let after = end.saturating_add_signed(-moved).max(start);
            let across = |index: usize| match index {
                index if index < start => index,
                index if index >= after => index.saturating_add_signed(moved),
                _ => start,
            };
            touched = Some(match touched {
                None => start..end,
                Some(range) => range.start.min(start)..(across(range.end - 1) + 1).max(end),
            });
        }
        touched.map(Scope::Blocks)
    }

    pub(crate) fn repair_merged_structure(&mut self, scope: Option<Scope>, after_merge: bool) {
        let merged_marks = std::mem::take(&mut self.merged_marks);
        let bodyless = if after_merge {
            let mut bodyless = self.bodyless_marks(true);
            for id in merged_marks
                .iter()
                .filter_map(|name| self.schema.instance_id_of(name))
            {
                if !bodyless.contains(&id) && self.is_bodyless(&id) {
                    bodyless.push(id);
                }
            }
            bodyless
        } else {
            Vec::new()
        };
        if bodyless.is_empty() && !scope.is_some_and(|scope| self.has_merge_damage(&scope, false)) {
            self.checked = Some(self.change_mark());
            return;
        }
        let wrote = self.write_aside(|d| {
            d.write_structure_repair()?;
            d.remove_marks(&bodyless)
        });
        self.checked = wrote.then(|| self.change_mark());
    }

    pub(crate) fn write_aside(&mut self, write: impl FnOnce(&mut Self) -> Result<()>) -> bool {
        let journal = std::mem::take(&mut self.journal);
        let maps = std::mem::take(&mut self.step_maps);
        let new_markers = std::mem::take(&mut self.new_markers);
        self.begin_edit();
        let wrote = write(self).is_ok();
        if wrote {
            self.commit_edit();
        } else {
            self.abandon_transaction();
        }
        self.journal = journal;
        self.step_maps = maps;
        self.new_markers = new_markers;
        wrote
    }

    pub(crate) fn repair_structure(&mut self) -> Result<()> {
        self.ensure_mirrored();
        let bodyless = self.bodyless_marks(false);
        let lists_moved = self.wrote_table_lines();
        let scope = self.scope_of_local_repair(lists_moved);
        let checked = (self.change_mark(), self.cache.block_count());
        self.repaired = None;
        if scope.is_some_and(|scope| self.has_merge_damage(&scope, lists_moved)) {
            self.write_structure_repair()?;
        }
        self.remove_marks(&bodyless)?;
        self.repaired = Some(checked);
        Ok(())
    }

    fn bodyless_marks(&self, only_what_changed: bool) -> Vec<InstanceId> {
        let touched: Option<BTreeSet<InstanceId>> = only_what_changed
            .then(|| self.checked.and_then(|mark| self.changes_since(mark)))
            .flatten()
            .filter(|changes| {
                changes
                    .iter()
                    .all(|c| !c.objects.is_unknown() && !c.annotations.is_unknown())
            })
            .map(|changes| {
                changes
                    .iter()
                    .flat_map(|c| {
                        let objects = c
                            .objects
                            .named()
                            .iter()
                            .filter_map(|name| self.schema.instance_id_of(name));
                        objects.chain(c.annotations.named().iter().cloned())
                    })
                    .collect()
            });
        let bodyless = |id: &InstanceId| {
            self.schema.annotation_mark(id.family()).is_some()
                && !self.has_object(&id.stored_name())
        };
        match touched {
            Some(ids) => ids.into_iter().filter(|id| self.is_bodyless(id)).collect(),
            None => self
                .cache
                .instance_ranges()
                .iter()
                .filter(|(id, (kind, _))| kind.is_range() && bodyless(id))
                .map(|(id, _)| id.clone())
                .collect(),
        }
    }

    fn is_bodyless(&self, id: &InstanceId) -> bool {
        self.schema.annotation_mark(id.family()).is_some()
            && !self.has_object(&id.stored_name())
            && self.cache.range_instance(id).is_some()
    }

    fn remove_marks(&mut self, ids: &[InstanceId]) -> Result<()> {
        self.ensure_mirrored();
        for id in ids {
            let name = id.stored_name();
            if let Some(extent) = self.cache.stored_extent(&name, &self.schema) {
                self.p_mark(extent, &name, None)?;
            }
        }
        Ok(())
    }

    fn has_merge_damage(&self, scope: &Scope, lists_moved: bool) -> bool {
        let count = self.cache.block_count();
        let range = match scope {
            Scope::Everywhere => 0..count,
            Scope::Blocks(blocks) => {
                blocks.start.min(count)..blocks.end.saturating_add(1).min(count)
            }
        };
        let mut present: Vec<(&str, Lines)> = Vec::new();
        let mut near_a_table = false;
        for index in range {
            let (block, len) = self.cache.block_parts(index);
            if len > 0 && self.is_atom_block(block) {
                return true;
            }
            let before = index.checked_sub(1).map(|i| self.cache.block_parts(i).0);
            if orphaned_level(&self.schema, before, block).is_some()
                || lacks_its_cell_attrs(&self.schema, block)
            {
                return true;
            }
            if let Some(id) = table_of(&self.schema, block) {
                let at = match present.iter().position(|(table, _)| *table == id) {
                    Some(at) => at,
                    None => {
                        let table = TableId::from_string(id);
                        if !self.has_object(&table.object_name()) {
                            return true;
                        }
                        let grid = (!lists_moved).then(|| Lines::of_grid(self, &table));
                        let lines = grid.flatten().unwrap_or_else(|| Lines::read(self, &table));
                        present.push((id, lines));
                        present.len() - 1
                    }
                };
                if present[at].1.lack_the_cell_of(block) {
                    return true;
                }
                near_a_table = true;
            }
        }
        near_a_table && !self.tables_are_runs()
    }

    fn wrote_table_lines(&self) -> bool {
        self.journal.iter().any(|step| match step {
            Step::ListInsert { .. } | Step::ListDelete { .. } => true,
            Step::Put { key, .. } => {
                TableId::parse(key).is_some() || key == ROWS_KEY || key == COLS_KEY
            }
            _ => false,
        })
    }

    fn tables_are_runs(&self) -> bool {
        let mut last: Option<&str> = None;
        let mut ended: Vec<&str> = Vec::new();
        for index in 0..self.cache.block_count() {
            let table = table_of(&self.schema, self.cache.block_parts(index).0);
            if table == last {
                continue;
            }
            if table.is_some_and(|id| ended.contains(&id)) {
                return false;
            }
            ended.extend(last);
            last = table;
        }
        true
    }

    fn write_structure_repair(&mut self) -> Result<()> {
        let count = self.cache.block_count();
        let mut writes: Vec<(usize, Block)> = Vec::new();
        let emptied;
        {
            let tables: BTreeMap<String, Lines> = self
                .tables()
                .into_iter()
                .map(|id| {
                    let lines = Lines::read(self, &id);
                    (id.as_str().to_owned(), lines)
                })
                .collect();
            let mut repaired: Vec<Block> = (0..count)
                .map(|index| {
                    let (stored, _) = self.cache.block_parts(index);
                    out_of_a_gone_cell(&self.schema, &tables, stored)
                        .unwrap_or_else(|| stored.clone())
                })
                .collect();
            self.keep_tables_in_one_run(&mut repaired);
            let mut before: Option<&Block> = None;
            for (index, block) in repaired.iter_mut().enumerate() {
                let (stored, _) = self.cache.block_parts(index);
                while let Some(level) = orphaned_level(&self.schema, before, block) {
                    block.parents.remove(level);
                }
                if *block != *stored && self.validate_block(block).is_ok() {
                    writes.push((index, block.clone()));
                } else {
                    block.clone_from(stored);
                }
                before = Some(block);
            }
            emptied = self.give_emptied_cells_a_block(&tables, &repaired);
        }
        for (index, block) in writes {
            let marker = self
                .cache
                .block_id(index)
                .cloned()
                .ok_or(ModelError::UnknownBlock(index))?;
            self.write_block(&marker, &block)?;
        }
        self.ensure_mirrored();
        for (after, block) in emptied.into_iter().rev() {
            let end = self.cache.block_info(after).range.end;
            self.p_split_block(end, &block.to_map())?;
        }
        self.ensure_mirrored();
        for index in (0..self.cache.block_count()).rev() {
            let (block, len) = self.cache.block_parts(index);
            if len > 0 && self.is_atom_block(block) {
                self.give_atom_text_a_block(index)?;
            }
        }
        Ok(())
    }

    fn keep_tables_in_one_run(&self, blocks: &mut [Block]) {
        let schema = &*self.schema;
        let cut: BTreeSet<String> = {
            let mut seen: Vec<&str> = Vec::new();
            let mut cut = BTreeSet::new();
            for run in blocks.chunk_by(|a, b| table_of(schema, a) == table_of(schema, b)) {
                if let Some(id) = table_of(schema, &run[0]) {
                    if seen.contains(&id) {
                        cut.insert(id.to_owned());
                    }
                    seen.push(id);
                }
            }
            cut
        };
        for id in &cut {
            for pair in runs_of(schema, blocks, id).windows(2) {
                let (before, after) = (&pair[0], &pair[1]);
                let gap = before.end..after.start;
                if gap.len() <= before.len().min(after.len()) {
                    self.join_cell_before(blocks, gap);
                }
            }
            let runs = runs_of(schema, blocks, id);
            let keep = run_to_keep(blocks, &runs);
            let kept = cells_of(&blocks[runs[keep].clone()]);
            let holding_more: Vec<usize> = (0..runs.len())
                .filter(|&n| n != keep && !cells_of(&blocks[runs[n].clone()]).is_subset(&kept))
                .collect();
            if let (Some(&first), Some(&last)) = (holding_more.first(), holding_more.last()) {
                for pair in runs[first.min(keep)..=last.max(keep)].windows(2) {
                    self.join_cell_before(blocks, pair[0].end..pair[1].start);
                }
            }
            let runs = runs_of(schema, blocks, id);
            let keep = run_to_keep(blocks, &runs);
            for (n, run) in runs.into_iter().enumerate() {
                for index in run.filter(|_| n != keep) {
                    if let Some(out) = out_of_its_table(schema, &blocks[index])
                        && self.validate_block(&out).is_ok()
                    {
                        blocks[index] = out;
                    }
                }
            }
        }
    }

    fn join_cell_before(&self, blocks: &mut [Block], gap: Range<usize>) {
        let mut joined: Vec<Block> = Vec::with_capacity(gap.len());
        for index in gap.clone() {
            let cell = joined.last().unwrap_or(&blocks[index - 1]);
            match into_cell(&self.schema, cell, &blocks[index])
                .filter(|block| self.validate_block(block).is_ok())
            {
                Some(block) => joined.push(block),
                None => return,
            }
        }
        blocks[gap].clone_from_slice(&joined);
    }

    fn give_emptied_cells_a_block(
        &self,
        tables: &BTreeMap<String, Lines>,
        repaired: &[Block],
    ) -> Vec<(usize, Block)> {
        let held: BTreeSet<(&str, &str, &str)> = repaired
            .iter()
            .filter_map(|block| cell_key(&self.schema, block))
            .collect();
        let mut emptied: Vec<(&str, &str, &str)> = Vec::new();
        let mut inserts: Vec<(usize, Block)> = Vec::new();
        for index in 0..repaired.len() {
            let (stored, _) = self.cache.block_parts(index);
            let Some(key @ (table, _, _)) = cell_key(&self.schema, stored) else {
                continue;
            };
            if held.contains(&key) || emptied.contains(&key) {
                continue;
            }
            if tables
                .get(table)
                .is_none_or(|lines| lines.lack_the_cell_of(stored))
            {
                continue;
            }
            let Some((last, cell)) = repaired
                .iter()
                .enumerate()
                .rfind(|(_, block)| table_of(&self.schema, block) == Some(table))
            else {
                continue;
            };
            let Some(level) = self.schema.table_level(cell) else {
                continue;
            };
            let mut block = Block::new(self.schema.default_block_name())
                .with_parents(cell.parents[..=level].to_vec());
            for key in CELL_ATTRS {
                if let Some(value) = stored.attr(key) {
                    block.attrs.insert(key.to_owned(), value.clone());
                }
            }
            if self.validate_block(&block).is_ok() {
                emptied.push(key);
                inserts.push((last, block));
            }
        }
        inserts.sort_by_key(|(after, _)| *after);
        inserts
    }

    fn give_atom_text_a_block(&mut self, index: usize) -> Result<()> {
        let info = self.cache.block_info(index);
        let mut block =
            Block::new(self.schema.default_block_name()).with_parents(info.block.parents.clone());
        for key in REQUIRED_CELL_ATTRS {
            if let Some(value) = info.block.attr(key) {
                block.attrs.insert(key.to_owned(), value.clone());
            }
        }
        self.p_split_block(info.range.start + 1, &block.to_map())?;
        Ok(())
    }
}
