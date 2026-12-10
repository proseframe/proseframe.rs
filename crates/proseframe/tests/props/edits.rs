use crate::model::common::inline::attrs;
use crate::model::common::{meta, tags};

use proptest::prelude::*;
use proseframe::model::testing;
use proseframe::model::{
    Annotation, BlockType, Document, InlineRepair, InstanceId, Mark, ModelError, Payload, builtin,
};

#[derive(Debug, Clone)]
pub(crate) enum Edit {
    Insert {
        pos: u8,
        len: u8,
    },
    Delete {
        start: u8,
        len: u8,
    },
    Erase {
        pos: u8,
    },
    Split {
        pos: u8,
        kind: u8,
    },
    Join {
        which: u8,
    },
    SetBlockType {
        which: u8,
        kind: u8,
    },
    Format {
        start: u8,
        len: u8,
        bold: bool,
        on: bool,
    },
    Tag {
        start: u8,
        len: u8,
        label: u8,
    },
    Untag {
        which: u8,
    },
    InsertAtom {
        pos: u8,
        family: bool,
        key: u8,
    },
    InsertRef {
        pos: u8,
    },
    RemoveAtom {
        which: u8,
    },
    SetAtomMeta {
        which: u8,
        value: u8,
    },
    Relabel {
        text: String,
    },
    Annotate {
        start: u8,
        len: u8,
        body: u8,
    },
    RemoveAnnotation {
        which: u8,
    },
    SetAnnotationPayload {
        which: u8,
        value: u8,
    },
    RemoveAnnotationPayload {
        which: u8,
    },
    InsertInline {
        pos: u8,
        family: u8,
    },
    WrapInline {
        start: u8,
        len: u8,
        family: u8,
    },
    Repair {
        which: u8,
        how: u8,
    },
    SetAttrs {
        which: u8,
        value: u8,
    },
    Table {
        what: u8,
        a: u8,
        b: u8,
    },
    Undo,
    Redo,
}

#[derive(Debug, Clone)]
pub(crate) enum Step {
    Edit { replica_a: bool, op: Edit },
    Merge,
}

pub(crate) fn steps(
    op: impl Strategy<Value = Edit>,
    len: std::ops::Range<usize>,
) -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        6 => (any::<bool>(), op).prop_map(|(replica_a, op)| Step::Edit { replica_a, op }),
        1 => Just(Step::Merge),
    ];
    prop::collection::vec(step, len)
}

pub(crate) fn pos_in(len: usize, raw: usize) -> usize {
    1 + raw % len.max(1)
}

fn kind_of(raw: u8) -> BlockType {
    match raw % 4 {
        0 => BlockType::Paragraph,
        1 => BlockType::Heading { level: 2 },
        2 => BlockType::bullet(1),
        _ => BlockType::ordered(0),
    }
}

fn family(raw: u8) -> &'static str {
    ["footnote", "group", "member"][raw as usize % 3]
}

fn pick<T: Clone>(all: &[T], which: u8) -> Option<T> {
    (!all.is_empty()).then(|| all[which as usize % all.len()].clone())
}

fn annotation_ids(d: &Document) -> Vec<InstanceId> {
    d.annotations().into_iter().map(|a| a.id).collect()
}

fn atom_ids(d: &Document) -> Vec<InstanceId> {
    d.atoms().into_iter().map(|a| a.id).collect()
}

fn inline_ids(d: &Document) -> Vec<InstanceId> {
    let mut ids: Vec<InstanceId> = d.inline_nodes().into_iter().map(|n| n.id).collect();
    ids.extend(d.inline_problems().into_iter().map(|p| p.id));
    ids
}

fn repair(d: &Document, which: u8, how: u8) -> Option<(InstanceId, InlineRepair, bool)> {
    let id = pick(&inline_ids(d), which)?;
    let how = [
        InlineRepair::Restore,
        InlineRepair::Unwrap,
        InlineRepair::Remove,
    ][how as usize % 3];
    let restorable = d
        .inline_problems()
        .iter()
        .find(|p| p.id == id)
        .is_none_or(|p| p.open.is_some() || p.close.is_some());
    Some((id, how, how == InlineRepair::Restore && restorable))
}

pub(crate) fn restores(d: &Document, edit: &Edit) -> Option<InstanceId> {
    let Edit::Repair { which, how } = *edit else {
        return None;
    };
    repair(d, which, how)
        .filter(|(_, _, must)| *must)
        .map(|(id, _, _)| id)
}

fn table(d: &mut Document, what: u8, a: u8, b: u8) -> Result<(), ModelError> {
    let Some(id) = d.tables().into_iter().next() else {
        return Ok(());
    };
    let Some(map) = d.table(&id) else {
        return Ok(());
    };
    let (h, w) = (map.height(), map.width());
    if h == 0 || w == 0 {
        return Ok(());
    }
    let pick = |n: u8, of: usize| n as usize % of;
    let cell = |row, col| map.cell_at(row, col).unwrap();
    match what % 7 {
        0 => d.insert_row(&id, pick(a, h + 1)).map(|_| ()),
        1 => d.insert_column(&id, pick(a, w + 1)).map(|_| ()),
        2 => d.remove_row(&id, &map.rows()[pick(a, h)]),
        3 => d.remove_column(&id, &map.cols()[pick(a, w)]),
        4 => {
            let x = cell(pick(a, h), pick(b, w)).cell.clone();
            let y = cell(pick(b, h), pick(a, w)).cell.clone();
            d.merge_cells(&id, &x, &y).map(|_| ())
        }
        5 => d.split_cell(&id, &cell(pick(a, h), pick(b, w)).cell.clone()),
        _ => match cell(pick(a, h), pick(b, w))
            .blocks
            .first()
            .and_then(|&i| d.block(i))
        {
            Some(info) => d.insert(info.text_range().end, "p").map(|_| ()),
            None => Ok(()),
        },
    }
}

pub(crate) fn apply(d: &mut Document, letter: char, edit: &Edit) -> Result<(), ModelError> {
    let at = |d: &Document, raw: u8| pos_in(d.len(), raw as usize);
    let span = |d: &Document, start: u8, len: u8| {
        let start = at(d, start);
        start..(start + len as usize).min(d.len())
    };
    let refusable = |result: Result<(), ModelError>| match result {
        Err(ModelError::BadInlineEdit(_)) => Ok(()),
        other => other,
    };
    match *edit {
        Edit::Insert { pos, len } => {
            d.insert(at(d, pos), &letter.to_string().repeat(len as usize))?;
        }
        Edit::Delete { start, len } => {
            let range = span(d, start, len);
            if !range.is_empty() {
                d.delete(range)?;
            }
        }
        Edit::Erase { pos } => {
            let pos = at(d, pos);
            if pos < d.len() && !d.is_block(pos) {
                d.delete(pos..pos + 1)?;
            }
        }
        Edit::Split { pos, kind } => {
            d.split_block(at(d, pos), kind_of(kind))?;
        }
        Edit::Join { which } => {
            let blocks: Vec<usize> = (1..d.len()).filter(|&p| d.is_block(p)).collect();
            if let Some(block) = pick(&blocks, which) {
                d.join_block(block)?;
            }
        }
        Edit::SetBlockType { which, kind } => {
            d.set_block_type(which as usize % d.block_count(), kind_of(kind))?;
        }
        Edit::Format {
            start,
            len,
            bold,
            on,
        } => {
            let range = span(d, start, len);
            let mark = Mark::flag(if bold { builtin::BOLD } else { builtin::ITALIC });
            if !range.is_empty() {
                d.set_mark(range, &mark, on)?;
            }
        }
        Edit::Tag { start, len, label } => {
            let range = span(d, start, len);
            if !range.is_empty() {
                d.annotate(range, &meta(&format!("label-{label}"), "prop"))?;
            }
        }
        Edit::Untag { which } => {
            if let Some(tag) = pick(&tags(d), which) {
                d.remove_annotation(&tag.id)?;
            }
        }
        Edit::InsertAtom { pos, family, key } => {
            let family = if family { "citation" } else { "mention" };
            let meta = Payload::new()
                .with("text", format!("[{family}-{key}]"))
                .with("key", key as i64);
            d.insert_atom(at(d, pos), family, &meta)?;
        }
        Edit::InsertRef { pos } => {
            d.insert_atom(at(d, pos), "ref", &Payload::new().with("text", "r"))?;
        }
        Edit::RemoveAtom { which } => {
            if let Some(id) = pick(&atom_ids(d), which) {
                d.remove_atom(&id)?;
            }
        }
        Edit::SetAtomMeta { which, value } => {
            if let Some(id) = pick(&atom_ids(d), which) {
                d.set_atom_meta(&id, "page", value as i64)?;
            }
        }
        Edit::Relabel { ref text } => {
            if let Some(id) = pick(&atom_ids(d), 0) {
                d.set_atom_meta(&id, "text", text.clone())?;
            }
        }
        Edit::Annotate { start, len, body } => {
            let range = span(d, start, len);
            let comment = Annotation::of_kind("comment").with("body", format!("body-{body}"));
            if !range.is_empty() {
                d.annotate(range, &comment)?;
            }
        }
        Edit::RemoveAnnotation { which } => {
            if let Some(id) = pick(&annotation_ids(d), which) {
                d.remove_annotation(&id)?;
            }
        }
        Edit::SetAnnotationPayload { which, value } => {
            if let Some(id) = pick(&annotation_ids(d), which) {
                d.set_annotation_payload(&id, "note", value as i64)?;
            }
        }
        Edit::RemoveAnnotationPayload { which } => {
            if let Some(id) = pick(&annotation_ids(d), which) {
                d.remove_annotation_payload(&id, "note")?;
            }
        }
        Edit::InsertInline { pos, family: f } => {
            d.insert_inline(at(d, pos), family(f), &attrs(&[]))?;
        }
        Edit::WrapInline {
            start,
            len,
            family: f,
        } => {
            let range = span(d, start, len);
            refusable(d.wrap_inline(range, family(f), &attrs(&[])).map(|_| ()))?;
        }
        Edit::Repair { which, how } => {
            if let Some((id, how, must)) = repair(d, which, how) {
                let result = d.repair_inline(&id, how);
                if must { result } else { refusable(result) }?;
            }
        }
        Edit::SetAttrs { which, value } => {
            if let Some(id) = pick(&inline_ids(d), which)
                && id.family() != "member"
            {
                let key = if id.family() == "group" {
                    "style"
                } else {
                    "label"
                };
                d.set_inline_attrs(&id, &attrs(&[(key, &format!("v{value}"))]))?;
            }
        }
        Edit::Table { what, a, b } => {
            let _ = table(d, what, a, b);
        }
        Edit::Undo => {
            d.undo()?;
        }
        Edit::Redo => {
            d.redo()?;
        }
    }
    Ok(())
}

pub(crate) fn on_two_replicas(
    mut a: Document,
    steps: &[Step],
    mut edit: impl FnMut(&mut Document, char, &Edit),
    mut met: impl FnMut(&Document, &Document),
) {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut b = a.fork().unwrap();
    let mut meet = |a: &mut Document, b: &mut Document| {
        a.merge(b).unwrap();
        b.merge(a).unwrap();
        assert_eq!(a.spans(), b.spans(), "the replicas did not converge");
        met(a, b);
    };
    for step in steps {
        match step {
            Step::Edit {
                replica_a: true,
                op,
            } => edit(&mut a, 'a', op),
            Step::Edit { op, .. } => edit(&mut b, 'b', op),
            Step::Merge => meet(&mut a, &mut b),
        }
    }
    meet(&mut a, &mut b);
}

pub(crate) fn undone_to_the_start(
    d: &mut Document,
    ops: &[Edit],
    mut edit: impl FnMut(&mut Document, &Edit),
    mut check: impl FnMut(&Document),
) {
    for op in ops {
        edit(d, op);
    }
    for _ in 0..d.undo_depth() {
        assert!(d.undo().unwrap());
        check(d);
    }
    assert!(!d.undo().unwrap());
}
