//! # Attribution
//!
//! [`Tree::lift_target`] is `liftTarget` and `canCut` from
//! prosemirror-transform's `src/structure.ts`, [`Tree::delete_range`] is
//! `deleteRange` and its `coveredDepths` (`src/replace.ts`), and
//! [`Tree::find_cut_before`] / [`Tree::find_cut_after`] /
//! [`Tree::textblock_at`] are the helpers of
//! the same names in prosemirror-commands' `src/commands.ts`
//! (MIT, Copyright (C) 2015-2017 by Marijn Haverbeke
//! <marijn@haverbeke.berlin> and others).
use std::cell::RefCell;
use std::collections::HashMap;

use crate::model::{Block, BlockContent, PositionedBlock, Range, Schema};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Doc,
    Container {
        level: usize,
        table: bool,
        isolating: bool,
    },
    Cell {
        level: usize,
    },
    List {
        level: usize,
    },
    Item {
        level: usize,
    },
    Textblock,
    Atom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Node {
    pub(crate) kind: Kind,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

impl Node {
    pub(crate) fn is_leaf(&self) -> bool {
        matches!(self.kind, Kind::Textblock | Kind::Atom)
    }

    pub(crate) fn isolating(&self) -> bool {
        matches!(
            self.kind,
            Kind::Container { table: true, .. }
                | Kind::Container {
                    isolating: true,
                    ..
                }
                | Kind::Cell { .. }
        )
    }

    fn chain_level(&self) -> Option<usize> {
        match self.kind {
            Kind::Container { level, .. } | Kind::Item { level } => Some(level),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RangeDelete {
    Plain,
    Node(Node),
    UpToBlock { first: usize, last: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PmPos {
    Text { block: usize, offset: usize },
    Between { path: Vec<Node>, next: usize },
}

#[derive(Clone, Debug)]
pub(crate) struct NodeRange {
    pub(crate) depth: usize,
    pub(crate) from: Vec<Node>,
    pub(crate) to: Vec<Node>,
}

impl NodeRange {
    pub(crate) fn leaf(ancestors: Vec<Node>) -> NodeRange {
        NodeRange {
            depth: ancestors.len() - 2,
            to: ancestors.clone(),
            from: ancestors,
        }
    }

    pub(crate) fn blocks(&self) -> std::ops::Range<usize> {
        self.from[self.depth + 1].start..self.to[self.depth + 1].end
    }
}

pub(crate) fn is_owner(schema: &Schema, name: &str) -> bool {
    schema
        .parent_spec(name)
        .is_some_and(|spec| spec.can_be_parent && spec.content != BlockContent::Container)
}

pub(crate) struct Tree {
    schema: Schema,
    blocks: Vec<PositionedBlock>,
    runs: RefCell<HashMap<RunKey, (usize, usize)>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RunKey {
    List {
        member: usize,
        lo: usize,
        hi: usize,
    },
    Item {
        member: usize,
    },
    Owner {
        member: usize,
        level: usize,
        lo: usize,
    },
    Container {
        member: usize,
        level: usize,
        lo: usize,
        hi: usize,
    },
    Cell {
        member: usize,
        level: usize,
        lo: usize,
        hi: usize,
    },
}

impl Tree {
    pub(crate) fn new(schema: Schema, blocks: Vec<PositionedBlock>) -> Tree {
        Tree {
            schema,
            blocks,
            runs: RefCell::new(HashMap::new()),
        }
    }

    fn remembered(
        &self,
        key: RunKey,
        measure: impl FnOnce() -> (usize, usize),
        member: impl Fn(usize) -> Option<RunKey>,
    ) -> (usize, usize) {
        if let Some(&run) = self.runs.borrow().get(&key) {
            return run;
        }
        let run = measure();
        let mut runs = self.runs.borrow_mut();
        for j in run.0..run.1 {
            if let Some(k) = member(j) {
                runs.insert(k, run);
            }
        }
        runs.insert(key, run);
        run
    }

    pub(crate) fn block(&self, index: usize) -> &Block {
        &self.blocks[index].block
    }

    pub(crate) fn schema(&self) -> &Schema {
        &self.schema
    }

    pub(crate) fn info(&self, index: usize) -> &PositionedBlock {
        &self.blocks[index]
    }

    pub(crate) fn len(&self) -> usize {
        self.blocks.len()
    }

    fn is_owner_name(&self, name: &str) -> bool {
        is_owner(&self.schema, name)
    }

    fn is_list_name(&self, name: &str) -> bool {
        self.schema
            .parent_spec(name)
            .is_some_and(|spec| spec.list.is_some())
    }

    fn is_table_name(&self, name: &str) -> bool {
        self.schema.parent_spec(name).is_some_and(|spec| spec.table)
    }

    pub(crate) fn is_atom(&self, index: usize) -> bool {
        crate::engine::blocks::is_atom(&self.schema, self.block(index))
    }

    pub(crate) fn container_entry(&self, node: &Node) -> Option<&str> {
        match node.kind {
            Kind::Container { level, .. } => self
                .block(node.start)
                .parents
                .get(level)
                .map(String::as_str),
            _ => None,
        }
    }

    pub(crate) fn instance_name(&self, node: &Node) -> Option<&str> {
        self.schema
            .container_instance(self.container_entry(node)?)
            .map(|(name, _)| name)
    }

    pub(crate) fn is_item_block(&self, index: usize) -> bool {
        self.is_owner_name(&self.block(index).type_name)
    }

    pub(crate) fn is_paragraph(&self, node: &Node) -> bool {
        node.kind == Kind::Textblock
            && (self.block(node.start).type_name == self.schema.default_block_name()
                || self.is_item_block(node.start))
    }

    fn cell_key(&self, index: usize) -> (Option<&str>, Option<&str>, Option<&str>) {
        let b = self.block(index);
        (b.cell_table(), b.cell_row(), b.cell_col())
    }

    fn run(
        &self,
        index: usize,
        lo: usize,
        hi: usize,
        same: impl Fn(usize) -> bool,
    ) -> (usize, usize) {
        let mut start = index;
        while start > lo && same(start - 1) {
            start -= 1;
        }
        let mut end = index + 1;
        while end < hi && same(end) {
            end += 1;
        }
        (start, end)
    }

    fn item_end(&self, index: usize) -> usize {
        let measure = || {
            let owner = self.block(index);
            let mut full = owner.parents.clone();
            full.push(owner.type_name.clone());
            let key = self.cell_key(index);
            let in_table = key.0.is_some();
            let mut end = index + 1;
            while end < self.len()
                && self.block(end).parents.starts_with(&full)
                && (!in_table || self.cell_key(end) == key)
            {
                end += 1;
            }
            (index, end)
        };
        self.remembered(RunKey::Item { member: index }, measure, |_| None)
            .1
    }

    fn list_run(&self, index: usize, lo: usize, hi: usize) -> (usize, usize) {
        let item = self.block(index);
        let measure = || {
            let mut full = item.parents.clone();
            full.push(item.type_name.clone());
            self.run(index, lo, hi, |j| {
                let b = self.block(j);
                b.parents.starts_with(&full)
                    || (b.parents == item.parents && b.type_name == item.type_name)
            })
        };
        let sibling =
            |j: usize| {
                let b = self.block(j);
                (b.parents == item.parents && b.type_name == item.type_name)
                    .then_some(RunKey::List { member: j, lo, hi })
            };
        self.remembered(
            RunKey::List {
                member: index,
                lo,
                hi,
            },
            measure,
            sibling,
        )
    }

    pub(crate) fn ancestors(&self, index: usize) -> Vec<Node> {
        let block = self.block(index).clone();
        let mut out = vec![Node {
            kind: Kind::Doc,
            start: 0,
            end: self.len(),
        }];
        for (k, name) in block.parents.iter().enumerate() {
            let (lo, hi) = {
                let parent = out.last().expect("the document");
                (parent.start, parent.end)
            };
            if self.is_owner_name(name) {
                let prefix = &block.parents[..k];
                let key = RunKey::Owner {
                    member: index,
                    level: k,
                    lo,
                };
                let measure = || {
                    (lo..index)
                        .rev()
                        .find(|&j| {
                            let b = self.block(j);
                            b.parents == prefix && &b.type_name == name
                        })
                        .map_or((index, index), |owner| (owner, self.item_end(owner)))
                };
                let member = |j: usize| {
                    (self.block(j).parents.len() > k).then_some(RunKey::Owner {
                        member: j,
                        level: k,
                        lo,
                    })
                };
                let owner =
                    Some(self.remembered(key, measure, member)).filter(|&(_, end)| end > index);
                if let Some((owner, end)) = owner {
                    if self.is_list_name(name) {
                        let (start, end) = self.list_run(owner, lo, hi);
                        out.push(Node {
                            kind: Kind::List { level: k },
                            start,
                            end,
                        });
                    }
                    out.push(Node {
                        kind: Kind::Item { level: k },
                        start: owner,
                        end,
                    });
                    continue;
                }
            }
            let prefix = &block.parents[..=k];
            let table = self.is_table_name(name);
            let isolating = self
                .schema
                .parent_spec(name)
                .is_some_and(|spec| spec.isolating);
            let key = self.cell_key(index);
            let same = |j: usize| {
                self.block(j).parents.starts_with(prefix)
                    && (!table || self.block(j).cell_table() == block.cell_table())
            };
            let container = |member: usize| RunKey::Container {
                member,
                level: k,
                lo,
                hi,
            };
            let (start, end) = self.remembered(
                container(index),
                || self.run(index, lo, hi, same),
                |j| Some(container(j)),
            );
            out.push(Node {
                kind: Kind::Container {
                    level: k,
                    table,
                    isolating,
                },
                start,
                end,
            });
            if table {
                let cell = |member: usize| RunKey::Cell {
                    member,
                    level: k,
                    lo: start,
                    hi: end,
                };
                let (start, end) = self.remembered(
                    cell(index),
                    || self.run(index, start, end, |j| self.cell_key(j) == key),
                    |j| Some(cell(j)),
                );
                out.push(Node {
                    kind: Kind::Cell { level: k },
                    start,
                    end,
                });
            }
        }
        let level = block.parents.len();
        if self.is_owner_name(&block.type_name) {
            let (lo, hi) = {
                let parent = out.last().expect("the document");
                (parent.start, parent.end)
            };
            if self.is_list_name(&block.type_name) {
                let (start, end) = self.list_run(index, lo, hi);
                out.push(Node {
                    kind: Kind::List { level },
                    start,
                    end,
                });
            }
            out.push(Node {
                kind: Kind::Item { level },
                start: index,
                end: self.item_end(index),
            });
        }
        out.push(Node {
            kind: if self.is_atom(index) {
                Kind::Atom
            } else {
                Kind::Textblock
            },
            start: index,
            end: index + 1,
        });
        out
    }

    pub(crate) fn child_at(&self, depth: usize, block: usize) -> Node {
        self.ancestors(block)[depth + 1].clone()
    }

    pub(crate) fn children(&self, depth: usize, blocks: std::ops::Range<usize>) -> Vec<Node> {
        let mut out = Vec::new();
        let mut j = blocks.start;
        while j < blocks.end {
            let child = self.child_at(depth, j);
            j = child.end;
            out.push(child);
        }
        out
    }

    pub(crate) fn find_cut_before(&self, ancestors: &[Node]) -> Option<usize> {
        let depth = ancestors.len() - 1;
        for i in (0..depth).rev() {
            if ancestors[i + 1].start > ancestors[i].start {
                return Some(i);
            }
            if ancestors[i].isolating() {
                break;
            }
        }
        None
    }

    pub(crate) fn find_cut_after(&self, ancestors: &[Node]) -> Option<usize> {
        let depth = ancestors.len() - 1;
        for i in (0..depth).rev() {
            if ancestors[i + 1].end < ancestors[i].end {
                return Some(i);
            }
            if ancestors[i].isolating() {
                break;
            }
        }
        None
    }

    pub(crate) fn textblock_at(&self, node: &Node, start: bool, only: bool) -> bool {
        if only && node.end - node.start != 1 {
            return false;
        }
        let leaf = if start { node.start } else { node.end - 1 };
        !self.is_atom(leaf)
    }

    pub(crate) fn can_lose(&self, parent: &Node, child: &Node) -> bool {
        match parent.kind {
            Kind::Item { .. } if child.start == parent.start => {
                child.end < parent.end
                    && self.is_paragraph(&self.child_at_parent(parent, child.end))
            }
            Kind::Textblock | Kind::Atom => false,
            _ => child.start > parent.start || child.end < parent.end,
        }
    }

    fn child_at_parent(&self, parent: &Node, index: usize) -> Node {
        let ancestors = self.ancestors(index);
        let depth = ancestors
            .iter()
            .position(|n| n == parent)
            .expect("the block is inside the parent");
        ancestors[depth + 1].clone()
    }

    fn can_hold(&self, node: &Node, at_start: bool, content: &[Node]) -> bool {
        let no_items = content.iter().all(|c| !matches!(c.kind, Kind::Item { .. }));
        match node.kind {
            Kind::Doc | Kind::Container { table: false, .. } | Kind::Cell { .. } => no_items,
            Kind::List { .. } => content.iter().all(|c| matches!(c.kind, Kind::Item { .. })),
            Kind::Item { .. } => {
                no_items && (!at_start || content.first().is_some_and(|c| self.is_paragraph(c)))
            }
            Kind::Container { table: true, .. } | Kind::Textblock | Kind::Atom => false,
        }
    }

    pub(crate) fn lift_target(&self, range: &NodeRange) -> Option<usize> {
        let content = self.children(range.depth, range.blocks());
        let (mut before, mut after) = (false, false);
        let mut depth = range.depth;
        loop {
            let node = &range.from[depth];
            let first = &range.from[depth + 1];
            let last = &range.to[depth + 1];
            let index_zero = first.start == node.start && !before;
            let end_is_count = last.end == node.end && !after;
            if depth < range.depth && self.can_hold(node, index_zero, &content) {
                return Some(depth);
            }
            if depth == 0
                || node.isolating()
                || !self.can_cut(node, depth, last, end_is_count, after)
            {
                return None;
            }
            before |= !index_zero;
            after |= !end_is_count;
            depth -= 1;
        }
    }

    fn can_cut(
        &self,
        node: &Node,
        depth: usize,
        last: &Node,
        end_is_count: bool,
        after: bool,
    ) -> bool {
        if end_is_count {
            return true;
        }
        match node.kind {
            Kind::Item { .. } => {
                if after {
                    return false;
                }
                self.is_paragraph(&self.child_at(depth, last.end))
            }
            _ => true,
        }
    }

    pub(crate) fn block_range(&self, from: usize, to: usize) -> NodeRange {
        let fa = self.ancestors(from);
        let ta = self.ancestors(to);
        let mut depth = 0;
        while depth + 1 < fa.len()
            && depth + 1 < ta.len()
            && fa[depth + 1] == ta[depth + 1]
            && !fa[depth + 1].is_leaf()
        {
            depth += 1;
        }
        NodeRange {
            depth,
            from: fa,
            to: ta,
        }
    }

    pub(crate) fn lift_plan(&self, range: &NodeRange, target: usize) -> Vec<(usize, Block)> {
        let path = &range.from;
        let removed: Vec<usize> = (target + 1..=range.depth)
            .filter_map(|d| path[d].chain_level())
            .collect();
        let default = self.schema.default_block_name();
        let mut plan = Vec::new();
        for d in (target + 1..=range.depth).rev() {
            let node = &path[d];
            if !matches!(node.kind, Kind::Item { .. }) {
                continue;
            }
            let last = &range.to[d + 1];
            if last.end >= node.end {
                continue;
            }
            let owner = self.block(node.start);
            let mut opened = self.block(last.end).clone();
            opened.type_name = owner.type_name.clone();
            opened
                .attrs
                .retain(|key, _| crate::model::tables::is_cell_attr(key));
            opened.parents = owner.parents.clone();
            plan.push((last.end, opened));
        }
        let into_list = match path[target].kind {
            Kind::List { level } => Some((level, self.block(path[target].start).type_name.clone())),
            _ => None,
        };
        for j in range.blocks() {
            let old = self.block(j);
            let mut next = old.clone();
            next.parents = old
                .parents
                .iter()
                .enumerate()
                .filter(|(k, _)| !removed.contains(k))
                .map(|(_, name)| name.clone())
                .collect();
            if removed.contains(&old.parents.len()) && self.is_owner_name(&old.type_name) {
                next.type_name = default.to_owned();
                next.attrs
                    .retain(|key, _| crate::model::tables::is_cell_attr(key));
            } else if let Some((level, item)) = &into_list
                && next.parents.len() == *level
                && self.is_owner_name(&old.type_name)
                && &old.type_name != item
            {
                next.type_name = item.clone();
            }
            plan.push((j, next));
        }
        plan
    }

    pub(crate) fn delete_range(&self, from: usize, to: usize) -> RangeDelete {
        let first = self.index_at(from);
        let last = self.index_at(to);
        if first == last {
            return RangeDelete::Plain;
        }
        let fa = self.ancestors(first);
        let ta = self.ancestors(last);
        let at_text_start = |index: usize, pos: usize| pos == self.info(index).text_range().start;
        if fa.last().is_some_and(|n| n.kind == Kind::Textblock)
            && ta.last().is_some_and(|n| n.kind == Kind::Textblock)
            && at_text_start(first, from)
            && at_text_start(last, to)
        {
            let shared = (0..fa.len().min(ta.len()))
                .take_while(|&d| fa[d] == ta[d])
                .last()
                .unwrap_or(0);
            let isolated = fa[shared + 1..].iter().any(Node::isolating)
                || ta[shared + 1..].iter().any(Node::isolating);
            if !isolated {
                return RangeDelete::UpToBlock { first, last };
            }
        }
        if let Some(covered) = self.covered(from, to, first, last, &fa, &ta) {
            return covered;
        }
        if !at_text_start(first, from) {
            return RangeDelete::Plain;
        }
        let min_depth = fa.len().min(ta.len()) - 1;
        for d in 1..=min_depth {
            let (x, y) = (&fa[d], &ta[d]);
            let to_at_end = y.end == last + 1 && to == self.info(last).text_range().end;
            if x.start == first
                && last >= x.end
                && !to_at_end
                && fa[d - 1] == ta[d - 1]
                && self.can_lose_run(&fa[d - 1], x, y)
            {
                return RangeDelete::UpToBlock { first, last };
            }
        }
        RangeDelete::Plain
    }

    pub(crate) fn up_to_block_cuts(&self, first: usize, last: usize, to: usize) -> Vec<Range> {
        let ta = self.ancestors(last);
        let reopened: Vec<usize> = ta
            .iter()
            .filter(|n| matches!(n.kind, Kind::Item { .. }) && (first..last).contains(&n.start))
            .map(|n| n.start)
            .collect();
        let parent = &ta[ta.len() - 2];
        let absorbs = (matches!(parent.kind, Kind::Item { .. })
            && reopened.contains(&parent.start)
            && self.is_paragraph(&ta[ta.len() - 1]))
        .then_some(parent.start);
        let mut cuts: Vec<Range> = Vec::new();
        let mut push = |r: Range| {
            if r.is_empty() {
                return;
            }
            match cuts.last_mut() {
                Some(prev) if prev.end == r.start => prev.end = r.end,
                _ => cuts.push(r),
            }
        };
        for j in first..last {
            let info = self.info(j);
            if Some(j) == absorbs {
                push(Range::new(info.text_range().start, to));
                return cuts;
            }
            if reopened.contains(&j) {
                push(info.text_range());
            } else {
                push(info.range);
            }
        }
        push(Range::new(self.info(last).text_range().start, to));
        cuts
    }

    fn covered(
        &self,
        from: usize,
        to: usize,
        first: usize,
        last: usize,
        fa: &[Node],
        ta: &[Node],
    ) -> Option<RangeDelete> {
        let min_depth = fa.len().min(ta.len()) - 1;
        let mut covered = Vec::new();
        for d in (0..=min_depth).rev() {
            let (x, y) = (&fa[d], &ta[d]);
            let from_at_start = x.start == first && from == self.info(first).text_range().start;
            let to_at_end = y.end == last + 1 && to == self.info(last).text_range().end;
            if !from_at_start || !to_at_end || x.isolating() || y.isolating() {
                break;
            }
            let two_textblocks = d == fa.len() - 1
                && d == ta.len() - 1
                && x.kind == Kind::Textblock
                && y.kind == Kind::Textblock
                && d > 0
                && ta[d - 1].start == x.start;
            if x == y || two_textblocks {
                covered.push(d);
            }
        }
        for (i, &d) in covered.iter().enumerate() {
            let is_last = i == covered.len() - 1;
            let node = &fa[d];
            if d == 0 || node.kind == Kind::Textblock {
                return Some(RangeDelete::Plain);
            }
            if is_last || self.can_lose(&fa[d - 1], node) {
                return Some(RangeDelete::Node(node.clone()));
            }
        }
        None
    }

    fn can_lose_run(&self, parent: &Node, a: &Node, b: &Node) -> bool {
        match parent.kind {
            Kind::Item { .. } if a.start == parent.start => self.is_paragraph(b),
            Kind::Container { table: true, .. } | Kind::Textblock | Kind::Atom => false,
            _ => true,
        }
    }

    pub(crate) fn join_point(&self, block: usize, forward: bool) -> Option<(usize, Node, Node)> {
        let ancestors = self.ancestors(block);
        let depth = ancestors.len() - 1;
        for d in (0..depth).rev() {
            let parent = &ancestors[d];
            let on_path = &ancestors[d + 1];
            let (before, after) = if forward {
                if on_path.end >= parent.end {
                    continue;
                }
                (on_path.clone(), self.child_at(d, on_path.end))
            } else {
                if on_path.start <= parent.start {
                    continue;
                }
                (self.child_at(d, on_path.start - 1), on_path.clone())
            };
            if before.kind != Kind::Textblock
                && self.joinable(&before, &after)
                && self.can_lose(parent, &after)
            {
                return Some((d, before, after));
            }
        }
        None
    }

    pub(crate) fn joinable(&self, a: &Node, b: &Node) -> bool {
        let empty = |n: &Node| {
            n.kind == Kind::Atom
                || (n.kind == Kind::Textblock && self.info(n.start).text_range().is_empty())
        };
        match (&a.kind, &b.kind) {
            (Kind::Item { .. }, Kind::Item { .. }) | (Kind::List { .. }, Kind::List { .. }) => true,
            (Kind::Container { .. }, Kind::Container { .. })
                if self.instance_name(a).is_some()
                    && self.instance_name(a) == self.instance_name(b) =>
            {
                true
            }
            (Kind::Container { .. } | Kind::List { .. }, _) => empty(b),
            _ => false,
        }
    }

    pub(crate) fn step(&self, pos: PmPos, forward: bool) -> Option<PmPos> {
        match pos {
            PmPos::Text { block, offset } => {
                let len = self.info(block).text_range().len();
                if forward && offset < len {
                    return Some(PmPos::Text {
                        block,
                        offset: offset + 1,
                    });
                }
                if !forward && offset > 0 {
                    return Some(PmPos::Text {
                        block,
                        offset: offset - 1,
                    });
                }
                let mut path = self.ancestors(block);
                path.pop();
                let next = if forward { block + 1 } else { block };
                Some(PmPos::Between { path, next })
            }
            PmPos::Between { mut path, next } => {
                let depth = path.len() - 1;
                let parent = path[depth].clone();
                let inside = if forward {
                    next < parent.end
                } else {
                    next > parent.start
                };
                if !inside {
                    if depth == 0 {
                        return None;
                    }
                    path.pop();
                    let next = if forward { parent.end } else { parent.start };
                    return Some(PmPos::Between { path, next });
                }
                let child = self.child_at(depth, if forward { next } else { next - 1 });
                Some(match child.kind {
                    Kind::Atom => PmPos::Between {
                        path,
                        next: if forward { child.end } else { child.start },
                    },
                    Kind::Textblock => PmPos::Text {
                        block: child.start,
                        offset: if forward {
                            0
                        } else {
                            self.info(child.start).text_range().len()
                        },
                    },
                    _ => {
                        let next = if forward { child.start } else { child.end };
                        path.push(child);
                        PmPos::Between { path, next }
                    }
                })
            }
        }
    }

    pub(crate) fn walk(&self, mut pos: PmPos, n: isize) -> Option<PmPos> {
        for _ in 0..n.unsigned_abs() {
            pos = self.step(pos, n > 0)?;
        }
        Some(pos)
    }

    pub(crate) fn path_of(&self, pos: &PmPos) -> Vec<Node> {
        match pos {
            PmPos::Text { block, .. } => self.ancestors(*block),
            PmPos::Between { path, .. } => path.clone(),
        }
    }

    fn index_at(&self, pos: usize) -> usize {
        let pos = pos.saturating_sub(1);
        self.blocks
            .partition_point(|info| info.range.start <= pos)
            .saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::builtin;

    fn tree_of(blocks: Vec<Block>) -> Tree {
        let infos = blocks
            .into_iter()
            .enumerate()
            .map(|(index, block)| PositionedBlock {
                index,
                range: Range::new(2 * index, 2 * index + 2),
                block,
            })
            .collect();
        Tree::new(Schema::builtin(), infos)
    }

    fn item(parents: &[&str]) -> Block {
        Block::new(builtin::BULLET_ITEM).with_parents(parents.iter().copied())
    }

    fn cell(parents: &[&str], col: &str) -> Block {
        Block::new(builtin::PARAGRAPH)
            .with_parents(parents.iter().copied())
            .with_attr("table", "t")
            .with_attr("row", "r")
            .with_attr("col", col)
    }

    fn nested() -> Vec<Block> {
        let ul = builtin::BULLET_ITEM;
        let quote = builtin::BLOCKQUOTE;
        vec![
            Block::new(builtin::PARAGRAPH),
            item(&[]),
            item(&[ul]),
            item(&[ul]),
            Block::new(builtin::PARAGRAPH).with_parents([ul]),
            item(&[]),
            cell(&[ul, builtin::TABLE], "a"),
            cell(&[ul, builtin::TABLE], "b"),
            Block::new(builtin::PARAGRAPH).with_parents([quote]),
            item(&[quote]),
            item(&[quote, ul]),
            Block::new(builtin::PARAGRAPH),
        ]
    }

    #[test]
    fn remembered_runs_give_the_paths_a_fresh_tree_gives() {
        let n = nested().len();
        let fresh: Vec<Vec<Node>> = (0..n).map(|i| tree_of(nested()).ancestors(i)).collect();
        for order in [
            (0..n).collect::<Vec<_>>(),
            (0..n).rev().collect(),
            (0..n).map(|i| (i * 5) % n).collect(),
        ] {
            let tree = tree_of(nested());
            for &i in &order {
                assert_eq!(tree.ancestors(i), fresh[i], "block {i}, order {order:?}");
            }
        }
    }

    #[test]
    fn a_walk_over_a_long_lists_items_measures_the_list_once() {
        let n = 2_000;
        let tree = tree_of(vec![item(&[]); n]);
        tree.ancestors(0);
        assert!(
            tree.runs.borrow().contains_key(&RunKey::List {
                member: n - 1,
                lo: 0,
                hi: n
            }),
            "the last item's list was remembered with the first's"
        );
        let items = tree.children(1, 0..n);
        assert_eq!(items.len(), n);
        assert!(
            items
                .iter()
                .enumerate()
                .all(|(i, node)| node.kind == Kind::Item { level: 0 } && node.start == i)
        );
    }
}
