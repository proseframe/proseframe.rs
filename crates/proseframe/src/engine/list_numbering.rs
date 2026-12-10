use crate::engine::blocks;
use crate::engine::command::CommandStep;
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::model::fragment::{Fragment, FragmentRun};
use crate::model::list::{CountedItem, ListCounters};
use crate::model::schema::AttrValue;
use crate::model::{Block, ListMarker, ListNumbering, ListStyle, Result, builtin};

impl Editor {
    pub(crate) fn set_list_numbering(&mut self, numbering: ListNumbering) -> Result<CommandStep> {
        let targets = match self.decide_list_numbering(numbering) {
            Ok(targets) => targets,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        self.rewrite_blocks(&targets, |block| numbering.numbered(block))
    }

    pub(crate) fn decide_list_numbering(
        &self,
        numbering: ListNumbering,
    ) -> std::result::Result<Vec<usize>, Rejection> {
        let schema = self.doc.schema();
        let numbered = self
            .blocks_touched(self.selection.range())
            .into_iter()
            .filter(|b| takes_numbering(schema, &b.block))
            .map(|b| b.index);
        let targets: Vec<usize> = match numbering {
            ListNumbering::Counted => numbered.collect(),
            _ => numbered.take(1).collect(),
        };
        if targets.is_empty() {
            return Err(Rejection::NotThisHandler);
        }
        Ok(targets)
    }

    pub(crate) fn set_list_marker(&mut self, marker: Option<ListMarker>) -> Result<CommandStep> {
        let targets = match self.decide_list_marker(marker) {
            Ok(targets) => targets,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        self.rewrite_blocks(&targets, |block| {
            let mut next = block.clone();
            match marker {
                Some(marker) => next.attrs.insert(builtin::MARKER.to_owned(), marker.into()),
                None => next.attrs.remove(builtin::MARKER),
            };
            next
        })
    }

    pub(crate) fn decide_list_marker(
        &self,
        marker: Option<ListMarker>,
    ) -> std::result::Result<Vec<usize>, Rejection> {
        let schema = self.doc.schema();
        let takes = |block: &Block| match marker {
            Some(marker) => {
                blocks::takes_attr(schema, block, builtin::MARKER, &AttrValue::from(marker))
            }
            None => blocks::spec(schema, block)
                .is_some_and(|spec| spec.attr_spec(builtin::MARKER).is_some()),
        };
        let mut targets: Vec<usize> = Vec::new();
        for touched in self.blocks_touched(self.selection.range()) {
            if targets.contains(&touched.index) || !takes(&touched.block) {
                continue;
            }
            targets.extend(self.list_around(touched.index));
        }
        targets.sort_unstable();
        targets.dedup();
        if targets.is_empty() {
            return Err(Rejection::NotThisHandler);
        }
        Ok(targets)
    }

    fn list_around(&self, index: usize) -> Vec<usize> {
        let schema = self.doc.schema();
        let Some(item) = self.doc.block(index) else {
            return Vec::new();
        };
        let depth = schema.list_depth(&item.block);
        let sibling = |at: usize| -> Option<bool> {
            let block = self.doc.block(at)?.block;
            if !blocks::is_list_item(schema, &block) {
                return None;
            }
            let other = schema.list_depth(&block);
            match other.cmp(&depth) {
                std::cmp::Ordering::Greater => Some(false),
                std::cmp::Ordering::Less => None,
                std::cmp::Ordering::Equal => {
                    (block.type_name == item.block.type_name).then_some(true)
                }
            }
        };
        let mut first = index;
        while let Some(before) = first.checked_sub(1) {
            if sibling(before).is_none() {
                break;
            }
            first = before;
        }
        let mut list = Vec::new();
        let mut at = first;
        while at < self.doc.block_count() {
            match sibling(at) {
                None => break,
                Some(true) => list.push(at),
                Some(false) => {}
            }
            at += 1;
        }
        list
    }

    fn rewrite_blocks(
        &mut self,
        targets: &[usize],
        next: impl Fn(&Block) -> Block,
    ) -> Result<CommandStep> {
        self.grouped(|ed| {
            for &index in targets {
                let Some(info) = ed.doc.block(index) else {
                    continue;
                };
                let wanted = next(&info.block);
                if wanted != info.block {
                    ed.doc.set_block_type(index, wanted)?;
                }
            }
            Ok(CommandStep::done())
        })
    }
}

fn takes_numbering(schema: &crate::model::Schema, block: &Block) -> bool {
    blocks::spec(schema, block).is_some_and(|spec| {
        spec.attr_spec(builtin::START).is_some() && spec.attr_spec(builtin::CONTINUE).is_some()
    })
}

pub(crate) struct CopiedItem {
    pub(crate) index: usize,
    pub(crate) whole: bool,
}

pub(crate) fn shown_numbers(doc: &crate::model::Document, last: usize) -> Vec<u32> {
    let schema = doc.schema();
    let mut counters = ListCounters::default();
    let mut numbered: Vec<Option<u32>> = Vec::new();
    (0..doc.block_count().min(last + 1))
        .map(|index| {
            let Some(block) = doc.block(index).map(|info| info.block) else {
                return 0;
            };
            let Some(style) = blocks::list_style(schema, &block) else {
                counters.clear();
                return 0;
            };
            let depth = schema.list_depth(&block);
            let item = CountedItem {
                style,
                depth,
                numbering: ListNumbering::of(&block),
            };
            let count = counters.count(item, || numbered.get(depth).copied().flatten());
            if style == ListStyle::Number {
                if numbered.len() <= depth {
                    numbered.resize(depth + 1, None);
                }
                numbered[depth] = Some(count);
            }
            count
        })
        .collect()
}

pub(crate) fn numbered_for_copy(
    doc: &crate::model::Document,
    fragment: &Fragment,
    copied: &[CopiedItem],
) -> (Fragment, Fragment) {
    let schema = doc.schema();
    let mut html = fragment.clone();
    let mut text = fragment.clone();
    let listed = fragment
        .blocks
        .iter()
        .any(|b| blocks::is_list_item(schema, &b.block));
    if !listed || copied.len() != fragment.blocks.len() {
        return (html, text);
    }
    let last = copied.iter().map(|c| c.index).max().unwrap_or(0);
    let numbers = shown_numbers(doc, last);
    for (k, item) in copied.iter().enumerate() {
        let block = &fragment.blocks[k].block;
        let Some(style) = blocks::list_style(schema, block) else {
            continue;
        };
        let number = numbers.get(item.index).copied().unwrap_or(1);
        if ListNumbering::of(block) == ListNumbering::Continue {
            html.blocks[k]
                .block
                .attrs
                .insert(builtin::START.to_owned(), AttrValue::Int(i64::from(number)));
        } else if block.attrs.contains_key(builtin::START) {
            html.blocks[k].block.attrs.remove(builtin::CONTINUE);
        }
        if item.whole && fragment.blocks.len() > 1 {
            let marker = ListMarker::shown(style, cell_depth(schema, block), block).text(number);
            text.blocks[k].runs.insert(
                0,
                FragmentRun::new(format!("{marker} "), Default::default()),
            );
        }
    }
    (html, text)
}

fn cell_depth(schema: &crate::model::Schema, block: &Block) -> usize {
    let inside = match block.parents.iter().rposition(|p| p == builtin::TABLE) {
        Some(table) => &block.parents[table + 1..],
        None => &block.parents[..],
    };
    inside
        .iter()
        .filter(|name| blocks::is_list_item_name(schema, name))
        .count()
}
