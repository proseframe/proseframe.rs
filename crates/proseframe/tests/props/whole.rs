use proseframe::engine::{Editor, Selection};
use proseframe::model::{BlockContent, Document, Malformed, Span};

fn agree<T: PartialEq>(cached: T, fresh: T, what: &str) -> Result<(), String> {
    if cached == fresh {
        Ok(())
    } else {
        Err(format!("the {what} cache disagrees with the store"))
    }
}

pub(crate) fn document(doc: &Document) -> Result<(), String> {
    let fail = |e: proseframe::model::ModelError| e.to_string();
    doc.verify_cache().map_err(|e| format!("cache: {e}"))?;
    let spans = doc.spans();
    agree(&spans, &doc.spans_uncached().map_err(fail)?, "span")?;
    agree(doc.atoms(), doc.atoms_uncached().map_err(fail)?, "atom")?;
    agree(
        doc.annotations(),
        doc.annotations_uncached().map_err(fail)?,
        "annotation",
    )?;
    let (cached, fresh) = (doc.table_maps(), doc.table_maps_uncached());
    let same = cached.len() == fresh.len()
        && fresh
            .iter()
            .all(|(id, map)| cached.get(id).map(|m| &**m) == Some(&**map));
    agree(same, true, "table")?;

    let len = doc.len();
    if !matches!(spans.first(), Some(Span::Block(_))) {
        return Err(format!("text stands outside any block: {spans:?}"));
    }
    if spans.iter().map(Span::len).sum::<usize>() != len {
        return Err(format!("the spans do not cover the {len} positions"));
    }
    let mut pos = 0;
    for (i, block) in doc.blocks().enumerate() {
        if block.index != i || block.range.start != pos || !doc.is_block(pos) {
            return Err(format!("block {i} does not start where block {i} ends"));
        }
        pos = block.range.end;
    }
    let blocks = spans.iter().filter(|s| matches!(s, Span::Block(_))).count();
    if pos != len || doc.block_count() != blocks {
        return Err(format!("the blocks end at {pos} of {len}"));
    }
    Ok(())
}

pub(crate) fn well_formed(doc: &Document, torn_tables: bool) -> Result<(), String> {
    let malformed: Vec<String> = doc
        .validate()
        .iter()
        .filter(|m| !(torn_tables && matches!(m, Malformed::Table { .. })))
        .map(|m| m.to_string())
        .collect();
    if malformed.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the document is malformed: {malformed:?}\n{:?}",
        doc.blocks().map(|b| b.block).collect::<Vec<_>>()
    ))
}

fn selection(ed: &Editor) -> Result<(), String> {
    let doc = ed.document();
    let len = doc.len();
    let sel = ed.selection();
    let block_atom = |pos: usize| {
        let block = doc.block_at(pos);
        doc.schema()
            .block(&block.block.type_name)
            .is_some_and(|spec| spec.content == BlockContent::Atom)
    };
    let holds = match &sel {
        Selection::Text { anchor, head, .. } => [*anchor, *head]
            .iter()
            .all(|end| (1..=len).contains(end) && !block_atom(end - 1)),
        Selection::Node { pos, .. } => {
            *pos < len
                && if doc.is_block(*pos) {
                    block_atom(*pos)
                } else {
                    doc.is_atom_at(*pos)
                }
        }
        Selection::Cells(cells) => doc.table(&cells.table).is_some_and(|map| {
            map.cell(&cells.anchor).is_some() && map.cell(&cells.head).is_some()
        }),
        Selection::All { end } => *end == len,
        Selection::Gap { pos, .. } => {
            (*pos == len || (*pos < len && doc.is_block(*pos))) && ed.gap_cursor_context().is_some()
        }
    };
    if !holds {
        return Err(format!(
            "the selection {sel:?} names nothing in the {len} positions"
        ));
    }
    match ed.composition_range() {
        Some(c) if c.start < 1 || c.end > len || c.start > c.end => Err(format!(
            "the composition {c} is outside the {len} positions"
        )),
        _ => Ok(()),
    }
}

pub(crate) fn editor(ed: &Editor, torn_tables: bool) -> Result<(), String> {
    selection(ed)?;
    document(ed.document())?;
    well_formed(ed.document(), torn_tables)
}
