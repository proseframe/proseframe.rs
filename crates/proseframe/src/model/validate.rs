//! [`Contents::validate`](crate::model::Contents::validate): everything about a document that is
//! **malformed**, as opposed to unusual. A command that leaves one of
//! these behind has corrupted the document, whatever it meant to do.
//!
//! # The parent-chain invariant
//!
//! The model is flat: a block's nesting is only its `parents` chain, a
//! list of *names*, outermost first. Two kinds of name can stand in a
//! chain, and they mean different things:
//!
//! - a **container** (`blockquote`, `table`) has no marker of its own. It
//!   exists exactly where blocks name it, so a chain can never name a
//!   container "that is not there";
//! - a **block type that may be a parent** (a list item) *does* have a
//!   marker: the item is a block of the document, and the blocks nested
//!   under it are the ones standing after it. A chain that names one is a
//!   claim about a particular block earlier in the text, the **owner**.
//!
//! **The rule.** Let block `i` have parents `P`. For every level `k` where
//! `P[k]` is not a container, block `i` must have an owner at level `k`:
//! a block `j < i` of type `P[k]` whose own parents are exactly `P[..k]`,
//! with every block strictly between `j` and `i` also nested under it
//! (its parents start with `P[..=k]`). Inside a table the owner must be in
//! the same cell.
//!
//! Because the blocks under an owner are one unbroken run directly after
//! it, this is a condition on **adjacent** blocks. Write `full(b)` for
//! `b.parents + [b.type]`. Then block `i` is well nested at level `k` if
//! and only if `full(i - 1)` starts with `P[..=k]`: either the block
//! before is the owner itself (`full` ends there) or it is nested under
//! the same owner (its parents run through it). The first block of a
//! document can name containers only.
//!
//! What follows from the rule, and what every structural edit has to keep: **whatever changes a
//! block's type, its parents or its existence changes what the blocks after it may say.** Retyping
//! an item, moving it a level, or deleting its marker leaves the run under it naming an owner that
//! is gone unless that run is re-parented in the same edit. [`crate::document::Edit::set_block`]
//! does so for a retype ([`Contents::subtree`](crate::model::Contents::subtree)); a deletion is
//! repaired by whoever deletes ([`Contents::orphans`](crate::model::Contents::orphans)).

use std::fmt;

use crate::model::blocks::Block;
use crate::model::document::Document;
use crate::model::error::Result;
use crate::model::schema::{BlockContent, Schema, SchemaError};
use crate::model::tablemap::Problem;

/// One way a document is malformed. `Display` names blocks and tables by
/// index, never by id, so the text is stable from run to run.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Malformed {
    /// The schema refuses the block (unknown type, a parent that may not
    /// be one, an attribute out of range, a cell attribute outside a
    /// table, a block in a table container without its cell attributes).
    Block {
        /// The block's index.
        index: usize,
        /// What the schema said.
        error: SchemaError,
    },
    /// A cell block names a table that has no side object.
    UnknownTable {
        /// The block's index.
        index: usize,
    },
    /// A table whose grid is not consistent.
    Table {
        /// The table's place in [`Contents::tables`](crate::model::Contents::tables).
        table: usize,
        /// The problem.
        problem: Problem,
        /// The problem in words, with the cell as `row r column c`.
        message: String,
    },
    /// A table's blocks are not one run of the text: something else
    /// stands between two of its cells.
    TableNotContiguous {
        /// The table's place in [`Contents::tables`](crate::model::Contents::tables).
        table: usize,
        /// Its blocks.
        blocks: Vec<usize>,
    },
    /// A block whose type holds no text ([`BlockContent::Atom`]) holds
    /// some: a rule or an image with words inside it, which nothing can
    /// show and no edit means.
    TextInAtom {
        /// The block's index.
        index: usize,
        /// Its type.
        type_name: String,
        /// How many code points it holds.
        chars: usize,
    },
    /// The parent-chain invariant (module docs): the block's chain names,
    /// at `level`, a block type with a marker of its own, and no such
    /// block owns it.
    Orphan {
        /// The block's index.
        index: usize,
        /// The level of its chain that has no owner.
        level: usize,
        /// The type named there.
        owner: String,
    },
}

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Malformed::Block { index, error } => write!(f, "block {index}: {error}"),
            Malformed::UnknownTable { index } => {
                write!(f, "block {index} names a table that does not exist")
            }
            Malformed::Table { message, .. } => f.write_str(message),
            Malformed::TableNotContiguous { table, blocks } => write!(
                f,
                "table {table}: its blocks {blocks:?} are not one run of the text"
            ),
            Malformed::TextInAtom {
                index,
                type_name,
                chars,
            } => write!(
                f,
                "block {index}: a {type_name} holds no text and this one holds {chars}"
            ),
            Malformed::Orphan {
                index,
                level,
                owner,
            } => write!(
                f,
                "block {index}: its parent chain names, at level {level}, a {owner} that is not there"
            ),
        }
    }
}

pub(crate) fn is_container(schema: &Schema, name: &str) -> bool {
    !is_owned_level(schema, name)
}

fn is_owned_level(schema: &Schema, name: &str) -> bool {
    schema
        .parent_spec(name)
        .is_some_and(|spec| spec.content != BlockContent::Container)
}

fn cell_key(block: &Block) -> Option<(&str, &str, &str)> {
    Some((block.cell_table()?, block.cell_row()?, block.cell_col()?))
}

pub(crate) fn orphaned_level(
    schema: &Schema,
    before: Option<&Block>,
    block: &Block,
) -> Option<usize> {
    let agreed = before.map_or(0, |b| {
        b.parents
            .iter()
            .chain(std::iter::once(&b.type_name))
            .zip(&block.parents)
            .take_while(|(a, b)| a == b)
            .count()
    });
    let mut in_table = false;
    for (k, name) in block.parents.iter().enumerate() {
        if !is_owned_level(schema, name) {
            in_table |= schema.parent_spec(name).is_some_and(|spec| spec.table);
            continue;
        }
        let same_cell = !in_table || before.and_then(cell_key) == cell_key(block);
        if agreed <= k || !same_cell {
            return Some(k);
        }
    }
    None
}

impl Document {
    /// Everything about the document that is malformed; empty for a
    /// well-formed one. The checks:
    ///
    /// - every block is valid per the schema ([`Contents::validate_block`](crate::model::Contents::validate_block));
    /// - every cell block names a table that exists;
    /// - no block whose type holds no text (an atom: a rule, an image)
    ///   holds any;
    /// - every table's grid is consistent:
    ///   no slot without a stored cell, no span clamped by the grid, no
    ///   cell naming a row or column the table lacks, no duplicate id, no
    ///   table without rows or columns;
    /// - every table's blocks are one run of the text;
    /// - every parent chain is well formed: the invariant in the
    ///   [module docs](self).
    ///
    /// Nothing is repaired here. A document the editor's commands made,
    /// merged with other replicas or not, finds nothing, but for what
    /// concurrent edits of one table's rows and columns may leave by
    /// design, phantom cells and clamped spans ([`Malformed::Table`]): a
    /// slot with no cell where a row and a column went in at once, a span
    /// cut short by a column a peer added inside it. Every read of the
    /// table normalizes them and no replica writes them back
    /// ([`crate::model::tablemap`]). The shapes only a merge makes (text
    /// in a rule or an image, a block naming a deleted table or a row or
    /// a column its table no longer has, a block inside a table without
    /// its cell attributes, a table cut in two, an orphaned chain) are
    /// repaired right after the merge, by an undo after a
    /// merge that would leave one, and when a document holding one is
    /// opened. Anything else comes from outside the
    /// editor: another app writing the same Automerge or Yjs document,
    /// the raw [`crate::store::Store`] trait, or this model's own calls,
    /// which take a write that leaves a block orphaned since their caller
    /// may be part way through an edit.
    pub fn validate(&self) -> Vec<Malformed> {
        let mut out = Vec::new();
        let tables = self.tables();
        let blocks: Vec<_> = self.blocks().collect();
        for info in &blocks {
            if let Err(crate::model::ModelError::Schema(error)) = self.validate_block(&info.block) {
                out.push(Malformed::Block {
                    index: info.index,
                    error,
                });
            }
            if let Some(id) = info.block.cell_table()
                && !tables.iter().any(|t| t.as_str() == id)
            {
                out.push(Malformed::UnknownTable { index: info.index });
            }
            let chars = info.text_range().len();
            if chars > 0
                && self
                    .schema
                    .block(&info.block.type_name)
                    .is_some_and(|spec| spec.content == BlockContent::Atom)
            {
                out.push(Malformed::TextInAtom {
                    index: info.index,
                    type_name: info.block.type_name.clone(),
                    chars,
                });
            }
        }
        for (n, id) in tables.iter().enumerate() {
            let Some(map) = self.table(id) else { continue };
            let at = |cell: &crate::model::CellRef| {
                let index = |i: Option<usize>| i.map_or("?".to_owned(), |i| i.to_string());
                format!(
                    "row {} column {}",
                    index(map.row_index(&cell.row)),
                    index(map.col_index(&cell.col))
                )
            };
            for problem in map.problems() {
                let message = match problem {
                    Problem::ZeroSized => format!("table {n} has no rows or no columns"),
                    Problem::DuplicateId { row, index, .. } => format!(
                        "table {n} lists a {} id twice (at {index})",
                        if *row { "row" } else { "column" }
                    ),
                    Problem::Orphan { blocks, .. } => format!(
                        "table {n}: the cell of blocks {blocks:?} names a row or column the table does not have"
                    ),
                    Problem::SpanClamped {
                        cell,
                        stored,
                        effective,
                    } => format!(
                        "table {n}: the cell at {} stores rowspan {} colspan {} and the grid has room for {} by {}",
                        at(cell),
                        stored.0,
                        stored.1,
                        effective.0,
                        effective.1
                    ),
                    Problem::Phantom { cell } => {
                        format!("table {n}: no cell is stored for {}", at(cell))
                    }
                    Problem::Oversized { rows, cols } => format!(
                        "table {n} names {rows} rows by {cols} columns, more slots than a grid is laid out over"
                    ),
                };
                out.push(Malformed::Table {
                    table: n,
                    problem: problem.clone(),
                    message,
                });
            }
            let own: Vec<usize> = blocks
                .iter()
                .filter(|b| b.block.cell_table() == Some(id.as_str()))
                .map(|b| b.index)
                .collect();
            if let (Some(first), Some(last)) = (own.first(), own.last())
                && last - first + 1 != own.len()
            {
                out.push(Malformed::TableNotContiguous {
                    table: n,
                    blocks: own,
                });
            }
        }
        out.extend(self.orphans());
        out
    }

    /// The blocks that break the parent-chain invariant, each as a
    /// [`Malformed::Orphan`] naming the first level of its chain that has
    /// no owner.
    pub fn orphans(&self) -> Vec<Malformed> {
        let mut out = Vec::new();
        let mut before: Option<Block> = None;
        for info in self.blocks() {
            if let Some(level) = orphaned_level(&self.schema, before.as_ref(), &info.block) {
                out.push(Malformed::Orphan {
                    index: info.index,
                    level,
                    owner: info.block.parents[level].clone(),
                });
            }
            before = Some(info.block);
        }
        out
    }

    /// The blocks nested under block `index`: the indices of the unbroken
    /// run directly after it whose parents start with its parents and its
    /// own type (and, in a table, that are in its cell). Empty for a block
    /// whose type cannot be a parent.
    pub fn subtree(&self, index: usize) -> std::ops::Range<usize> {
        let next = index.saturating_add(1);
        let empty = next..next;
        let Some(owner) = self.block(index) else {
            return empty;
        };
        if !is_owned_level(&self.schema, &owner.block.type_name) {
            return empty;
        }
        let mut full = owner.block.parents.clone();
        full.push(owner.block.type_name.clone());
        let key = cell_key(&owner.block);
        let mut end = index + 1;
        while let Some(next) = self.block(end) {
            if !next.block.parents.starts_with(&full)
                || (key.is_some() && cell_key(&next.block) != key)
            {
                break;
            }
            end += 1;
        }
        index + 1..end
    }

    pub_for_internals_item! {
        /// Give every orphaned block an owner by **putting the missing owner
        /// back, empty**: before the first block of each orphaned run an empty
        /// block of the named type is inserted at each level that lacks one.
        /// This is what a tree editor's replace does when a deletion leaves a
        /// nested list without the item it was under (the item survives,
        /// emptied), and it never moves a block the deletion did not touch.
        ///
        /// Only orphans whose marker is at or after `from` are looked at: the
        /// caller names where it edited, so that an orphan a merge left
        /// somewhere else is not quietly "repaired" under a caret that then
        /// points one block off.
        ///
        /// One undo entry (its own group, which nests in an open one).
        /// Returns how many blocks were inserted.
        ///
        /// # Errors
        ///
        /// The store's error.
        fn adopt_orphans(&mut self, from: usize) -> Result<usize> {
            self.grouped(|d| d.adopt_orphans_ungrouped(from))
        }
    }

    fn adopt_orphans_ungrouped(&mut self, from: usize) -> Result<usize> {
        let mut inserted = 0;
        loop {
            let mut before: Option<Block> = None;
            let mut fix: Option<(usize, Block)> = None;
            for info in self.blocks() {
                let level = orphaned_level(&self.schema, before.as_ref(), &info.block)
                    .filter(|_| info.range.start >= from);
                if let Some(level) = level {
                    let mut owner = Block::new(info.block.parents[level].clone())
                        .with_parents(info.block.parents[..level].to_vec());
                    if self.schema.table_container(&owner).is_some() {
                        for key in crate::model::tables::REQUIRED_CELL_ATTRS {
                            if let Some(value) = info.block.attr(key) {
                                owner.attrs.insert(key.to_owned(), value.clone());
                            }
                        }
                    }
                    fix = Some((info.range.start, owner));
                    break;
                }
                before = Some(info.block);
            }
            let Some((pos, owner)) = fix else {
                return Ok(inserted);
            };
            if self.validate_block(&owner).is_err() {
                return Ok(inserted);
            }
            self.open_block_at(pos, owner)?;
            inserted += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::schema::builtin;

    fn document(blocks: &[(&str, &str, &[&str])]) -> Document {
        let mut doc = crate::model::testing::fresh();
        for (n, (text, kind, parents)) in blocks.iter().enumerate() {
            let block = Block::new(*kind).with_parents(parents.iter().copied());
            if n == 0 {
                doc.set_block_type(0, block).unwrap();
            } else {
                let end = doc.len();
                doc.split_block(end, block).unwrap();
            }
            let end = doc.len();
            doc.insert(end, text).unwrap();
        }
        doc
    }

    const UL: &str = builtin::BULLET_ITEM;
    const OL: &str = builtin::ORDERED_ITEM;
    const P: &str = builtin::PARAGRAPH;
    const QUOTE: &str = builtin::BLOCKQUOTE;

    fn orphan_indices(doc: &Document) -> Vec<usize> {
        doc.validate()
            .into_iter()
            .map(|m| match m {
                Malformed::Orphan { index, .. } => index,
                other => panic!("not an orphan: {other}"),
            })
            .collect()
    }

    #[test]
    fn a_nested_list_in_a_quotation_is_well_formed() {
        let doc = document(&[
            ("p", P, &[]),
            ("a", UL, &[QUOTE]),
            ("b", OL, &[QUOTE, UL]),
            ("second paragraph of b", P, &[QUOTE, UL, OL]),
            ("c", OL, &[QUOTE, UL]),
            ("second paragraph of a", P, &[QUOTE, UL]),
            ("q", P, &[QUOTE]),
        ]);
        assert_eq!(doc.validate(), vec![]);
        assert_eq!(doc.subtree(1), 2..6);
        assert_eq!(doc.subtree(2), 3..4);
        assert_eq!(doc.subtree(0), 1..1);
    }

    #[test]
    fn a_chain_naming_an_item_that_is_not_there_is_an_orphan() {
        let doc = document(&[("a", OL, &[]), ("b", UL, &[UL])]);
        assert_eq!(orphan_indices(&doc), vec![1]);
        let doc = document(&[("a", UL, &[QUOTE]), ("b", UL, &[UL])]);
        assert_eq!(orphan_indices(&doc), vec![1]);
        let doc = document(&[("a", UL, &[]), ("p", P, &[]), ("b", UL, &[UL])]);
        assert_eq!(orphan_indices(&doc), vec![2]);
        let doc = document(&[("a", UL, &[]), ("b", UL, &[UL, UL])]);
        assert_eq!(
            doc.validate(),
            vec![Malformed::Orphan {
                index: 1,
                level: 1,
                owner: UL.to_owned()
            }]
        );
        let doc = document(&[("a", P, &[QUOTE])]);
        assert_eq!(doc.validate(), vec![]);
    }

    #[test]
    fn adopting_orphans_puts_the_missing_owners_back_empty() {
        let mut doc = document(&[("p", P, &[]), ("b", UL, &[UL, OL]), ("c", UL, &[UL, OL])]);
        assert_eq!(orphan_indices(&doc), vec![1]);
        let depth = doc.undo_depth();
        assert_eq!(doc.adopt_orphans(0).unwrap(), 2);
        assert_eq!(doc.validate(), vec![]);
        let blocks: Vec<(String, Vec<String>)> = doc
            .blocks()
            .map(|b| (b.block.type_name, b.block.parents))
            .collect();
        assert_eq!(blocks[1], (UL.to_owned(), vec![]));
        assert_eq!(blocks[2], (OL.to_owned(), vec![UL.to_owned()]));
        assert_eq!(doc.block_text(1).as_deref(), Some(""));
        assert_eq!(doc.block_text(3).as_deref(), Some("b"));
        assert_eq!(doc.undo_depth(), depth + 1);
        assert!(doc.undo().unwrap());
        assert_eq!(doc.block_count(), 3);
    }

    #[test]
    fn an_orphaned_first_block_gets_its_owner_put_in_front_of_it() {
        let mut doc = document(&[("b", UL, &[UL]), ("c", P, &[])]);
        assert_eq!(orphan_indices(&doc), vec![0]);
        assert_eq!(doc.adopt_orphans(0).unwrap(), 1);
        assert_eq!(doc.validate(), vec![]);
        assert_eq!(
            chains(&doc),
            vec![row("", UL, &[]), row("b", UL, &[UL]), row("c", P, &[])]
        );
        assert!(doc.undo().unwrap());
        assert_eq!(orphan_indices(&doc), vec![0]);
    }

    fn chains(doc: &Document) -> Vec<(String, String, Vec<String>)> {
        doc.blocks()
            .map(|b| {
                (
                    doc.block_text(b.index).unwrap(),
                    b.block.type_name,
                    b.block.parents,
                )
            })
            .collect()
    }

    fn row(text: &str, kind: &str, parents: &[&str]) -> (String, String, Vec<String>) {
        (
            text.to_owned(),
            kind.to_owned(),
            parents.iter().map(|p| (*p).to_owned()).collect(),
        )
    }

    fn nested() -> Document {
        document(&[
            ("a", UL, &[]),
            ("b", UL, &[UL]),
            ("c", OL, &[UL, UL]),
            ("d", UL, &[UL]),
            ("e", UL, &[]),
        ])
    }

    #[test]
    fn retyping_a_block_carries_its_subtree_in_one_undo_entry() {
        let mut doc = nested();
        let before = chains(&doc);
        let depth = doc.undo_depth();
        doc.set_block_type(0, Block::new(P)).unwrap();
        assert_eq!(
            chains(&doc),
            vec![
                row("a", P, &[]),
                row("b", UL, &[]),
                row("c", OL, &[UL]),
                row("d", UL, &[]),
                row("e", UL, &[]),
            ]
        );
        assert_eq!(doc.validate(), vec![]);
        assert_eq!(doc.undo_depth(), depth + 1);
        assert!(doc.undo().unwrap());
        assert_eq!(chains(&doc), before);
        assert!(doc.redo().unwrap());
        assert_eq!(doc.validate(), vec![]);

        let mut doc = nested();
        doc.set_block_type(1, Block::new(OL).within(UL)).unwrap();
        assert_eq!(chains(&doc)[2], row("c", OL, &[UL, OL]));
        assert_eq!(doc.validate(), vec![]);

        let mut doc = nested();
        doc.set_block_type(1, Block::new(UL)).unwrap();
        assert_eq!(
            chains(&doc)[1..4],
            [row("b", UL, &[]), row("c", OL, &[UL]), row("d", UL, &[UL])]
        );
        assert_eq!(doc.validate(), vec![]);
    }

    #[test]
    fn a_retype_that_would_orphan_is_foretold() {
        let doc = nested();
        assert!(!doc.set_block_type_orphans(0, &Block::new(P)));
        assert!(!doc.set_block_type_orphans(1, &Block::new(UL)));
        assert!(doc.set_block_type_orphans(4, &Block::new(UL).within(OL)));
        assert!(doc.set_block_type_orphans(1, &Block::new(P)));
        let doc = document(&[("a", UL, &[]), ("p", P, &[UL]), ("b", UL, &[UL])]);
        assert!(doc.set_block_type_orphans(1, &Block::new(P)));
        assert!(!doc.set_block_type_orphans(2, &Block::new(P)));
    }
}
