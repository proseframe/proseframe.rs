use std::sync::Arc;

use crate::model::common::check_cache;
use crate::model::common::tables::{cell, grid, shape, type_in, with_table, with_table_in_history};

use proseframe::model::tablemap::Axis;
use proseframe::model::testing;
use proseframe::model::{Block, Document, ModelError, TableId, builtin};

fn texts(doc: &Document, id: &TableId) -> Vec<String> {
    let map = doc.table(id).expect("a table");
    map.grid_cells()
        .iter()
        .map(|cell| {
            cell.blocks
                .iter()
                .map(|&i| doc.block_text(i).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect()
}

#[test]
fn a_table_is_blocks_plus_one_side_object() {
    let (doc, id) = with_table_in_history(2, 3);
    let cells: Vec<Block> = doc
        .blocks()
        .map(|b| b.block)
        .filter(|b| b.cell_table() == Some(id.as_str()))
        .collect();
    assert_eq!(cells.len(), 6);
    for cell in &cells {
        assert_eq!(cell.type_name, builtin::PARAGRAPH);
        assert_eq!(cell.parents, vec![builtin::TABLE.to_owned()]);
        assert!(cell.is_cell());
        assert_eq!(cell.cell_rowspan(), 1);
        assert_eq!(cell.cell_colspan(), 1);
    }
    let name = id.object_name();
    assert_eq!(doc.list_len(&[name.as_str(), "rows"]), Some(2));
    assert_eq!(doc.list_len(&[name.as_str(), "cols"]), Some(3));
    assert_eq!(doc.tables(), vec![id.clone()]);
    let map = doc.table(&id).expect("a table");
    assert_eq!((map.height(), map.width()), (2, 3));
    assert!(map.problems().is_empty());
}

#[test]
fn a_table_at_the_end_of_the_document_is_the_last_thing_in_it() {
    let (doc, id) = with_table_in_history(1, 1);
    let last = doc.block(doc.block_count() - 1).expect("a block");
    assert!(last.block.is_cell(), "nothing is added after the table");
    assert_eq!(doc.block_text(0).unwrap(), "before");
    let cell = doc.block(1).expect("a cell");
    assert_eq!(doc.table_of(cell.range.start), Some(id.clone()));
    assert_eq!(doc.cell_of(cell.range.start).map(|(t, _)| t), Some(id));
}

#[test]
fn insert_table_is_one_undo_entry() {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let mut doc = testing::without_history(&mut doc);
    let before = shape_text(&doc);
    let depth = doc.undo_depth();
    let id = doc.insert_table(doc.len(), 2, 3).unwrap();
    let after_grid = shape(&doc, &id);
    let after_text = shape_text(&doc);
    assert_eq!(doc.undo_depth(), depth + 1, "one entry for six cells");

    doc.undo().unwrap();
    assert!(doc.table(&id).is_none(), "the table went whole");
    assert_eq!(doc.tables(), Vec::<TableId>::new());
    assert_eq!(shape_text(&doc), before);
    check_cache(&doc);

    doc.redo().unwrap();
    assert_eq!(shape(&doc, &id), after_grid);
    assert_eq!(shape_text(&doc), after_text);
    check_cache(&doc);

    doc.undo().unwrap();
    assert!(doc.table(&id).is_none());
    assert_eq!(shape_text(&doc), before);
    check_cache(&doc);
}

#[test]
fn insert_table_refuses_more_cells_than_the_bound() {
    use proseframe::model::MAX_TABLE_CELLS;
    let mut doc = testing::fresh();
    let before = doc.block_count();
    for (rows, cols) in [
        (usize::MAX, 1),
        (1, usize::MAX),
        (usize::MAX / 2, 3),
        (MAX_TABLE_CELLS + 1, 1),
        (MAX_TABLE_CELLS / 2 + 1, 2),
    ] {
        let refused = doc.insert_table(1, rows, cols);
        assert!(
            matches!(refused, Err(ModelError::BadTableEdit(_))),
            "{rows} x {cols}: {refused:?}"
        );
    }
    assert_eq!(doc.block_count(), before, "nothing was written");
    assert!(doc.tables().is_empty());
}

#[test]
fn a_cell_can_hold_several_blocks_and_they_are_one_cell() {
    let (mut doc, id) = with_table_in_history(1, 2);
    type_in(&mut doc, &id, 0, 0, "one");
    let map = doc.table(&id).expect("a table");
    let cell = map.cell_at(0, 0).expect("in the grid");
    let block = doc.block(cell.blocks[0]).unwrap();
    let at = block.text_range().end;
    let same = block.block.clone();
    drop(map);
    doc.split_block(at, same).unwrap();
    doc.insert(at + 1, "two").unwrap();
    let map = doc.table(&id).expect("a table");
    let cell = map.cell_at(0, 0).expect("in the grid");
    assert_eq!(cell.blocks.len(), 2, "one cell, two blocks");
    assert_eq!(map.width(), 2);
    assert_eq!(texts(&doc, &id), vec!["one/two".to_owned(), String::new()]);
}

#[test]
fn insert_row_adds_a_cell_per_column_and_grows_a_rowspan_across_it() {
    let (mut doc, id) = with_table_in_history(3, 2);
    let a = cell(&doc, &id, 0, 0);
    let b = cell(&doc, &id, 1, 0);
    doc.merge_cells(&id, &a, &b).unwrap();
    assert_eq!(doc.table(&id).unwrap().cell(&a).unwrap().rowspan(), 2);

    doc.insert_row(&id, 1).unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!(map.height(), 4);
    assert_eq!(map.cell(&a).unwrap().rowspan(), 3);
    assert!(map.problems().is_empty(), "{:?}", map.problems());
    assert_eq!(
        grid(&doc, &id)[2..4],
        [a.to_string(), map.cell_at(1, 1).unwrap().cell.to_string()]
    );
}

#[test]
fn insert_column_adds_a_cell_per_row_in_document_order() {
    let (mut doc, id) = with_table_in_history(2, 2);
    type_in(&mut doc, &id, 0, 0, "a");
    type_in(&mut doc, &id, 0, 1, "b");
    type_in(&mut doc, &id, 1, 0, "c");
    type_in(&mut doc, &id, 1, 1, "d");
    doc.insert_column(&id, 1).unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!((map.height(), map.width()), (2, 3));
    assert!(map.problems().is_empty());
    assert_eq!(
        texts(&doc, &id),
        vec!["a", "", "b", "c", "", "d"]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    );
    let order: Vec<String> = doc
        .blocks()
        .filter(|b| b.block.cell_table() == Some(id.as_str()))
        .map(|b| doc.block_text(b.index).unwrap_or_default())
        .collect();
    assert_eq!(order, ["a", "", "b", "c", "", "d"]);
}

#[test]
fn remove_row_keeps_a_cell_that_starts_in_it_and_continues_below() {
    let (mut doc, id) = with_table_in_history(3, 2);
    let a = cell(&doc, &id, 0, 0);
    let b = cell(&doc, &id, 1, 0);
    doc.merge_cells(&id, &a, &b).unwrap();
    type_in(&mut doc, &id, 0, 0, "kept");
    let rows = doc.table(&id).unwrap().rows().to_vec();

    doc.remove_row(&id, &rows[0]).unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!(map.height(), 2);
    let moved = map.cell_at(0, 0).unwrap();
    assert_eq!(moved.rowspan(), 1);
    assert_eq!(moved.cell.row, rows[1]);
    assert!(map.problems().is_empty(), "{:?}", map.problems());
    assert!(texts(&doc, &id).contains(&"kept".to_owned()));
}

#[test]
fn remove_row_shrinks_a_cell_that_only_spans_into_it() {
    let (mut doc, id) = with_table_in_history(3, 2);
    let a = cell(&doc, &id, 0, 0);
    let b = cell(&doc, &id, 2, 0);
    doc.merge_cells(&id, &a, &b).unwrap();
    assert_eq!(doc.table(&id).unwrap().cell(&a).unwrap().rowspan(), 3);
    let rows = doc.table(&id).unwrap().rows().to_vec();
    doc.remove_row(&id, &rows[1]).unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!(map.height(), 2);
    assert_eq!(map.cell(&a).unwrap().rowspan(), 2);
    assert!(map.problems().is_empty(), "{:?}", map.problems());
}

#[test]
fn the_last_row_and_the_last_column_cannot_go() {
    let (mut doc, id) = with_table_in_history(1, 1);
    let rows = doc.table(&id).unwrap().rows().to_vec();
    let cols = doc.table(&id).unwrap().cols().to_vec();
    assert!(matches!(
        doc.remove_row(&id, &rows[0]),
        Err(ModelError::BadTableEdit(_))
    ));
    assert!(matches!(
        doc.remove_column(&id, &cols[0]),
        Err(ModelError::BadTableEdit(_))
    ));
}

#[test]
fn merge_keeps_every_cell_that_holds_text_and_drops_the_empty_ones() {
    let (mut doc, id) = with_table_in_history(2, 2);
    type_in(&mut doc, &id, 0, 0, "one");
    type_in(&mut doc, &id, 1, 1, "two");
    let a = cell(&doc, &id, 0, 0);
    let d = cell(&doc, &id, 1, 1);
    let survivor = doc.merge_cells(&id, &a, &d).unwrap();
    assert_eq!(survivor, a);
    let map = doc.table(&id).unwrap();
    let cell = map.cell(&a).unwrap();
    assert_eq!((cell.rowspan(), cell.colspan()), (2, 2));
    assert_eq!(cell.blocks.len(), 2, "the two empty cells' blocks went");
    assert_eq!(texts(&doc, &id), vec!["one/two".to_owned()]);
    assert!(map.problems().is_empty(), "{:?}", map.problems());
}

#[test]
fn merge_moves_the_absorbed_content_to_the_end_of_the_survivors() {
    use proseframe::model::{Annotation, Mark, MarkSpec, Payload, Range, Schema};
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("citation").atomic())
        .unwrap();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    for (row, col, text) in [(0, 0, "a"), (0, 1, "b"), (1, 0, "c"), (1, 1, "d")] {
        type_in(&mut doc, &id, row, col, text);
    }
    let c_block = doc.table(&id).unwrap().cell_at(1, 0).unwrap().blocks[0];
    let c = doc.block(c_block).unwrap().text_range();
    doc.set_mark(c, &Mark::flag(builtin::BOLD), true).unwrap();
    let comment = doc
        .annotate(
            c,
            &Annotation::new("comment", Payload::new().with("body", "n")),
        )
        .unwrap();
    let atom = doc
        .insert_atom(c.end, "citation", &Payload::new().with("text", "(x)"))
        .unwrap();
    doc.close_history();
    let before = doc.spans();

    let a = cell(&doc, &id, 0, 0);
    let bottom = cell(&doc, &id, 1, 0);
    doc.merge_cells(&id, &a, &bottom).unwrap();
    let map = doc.table(&id).unwrap();
    let blocks = map.cell(&a).unwrap().blocks.clone();
    assert_eq!(blocks.len(), 2, "{:?}", texts(&doc, &id));
    assert_eq!(
        blocks[1],
        blocks[0] + 1,
        "the merged cell's blocks are side by side"
    );
    let moved = doc.block(blocks[1]).unwrap().text_range();
    assert_eq!(doc.block_text(blocks[1]).unwrap(), "c\u{FFFC}");
    assert!(
        doc.marks_at(moved.start)
            .contains(&Mark::flag(builtin::BOLD))
    );
    assert_eq!(
        doc.annotation(&comment).and_then(|a| a.range),
        Some(Range::new(moved.start, moved.start + 1)),
        "the same comment, over the moved text"
    );
    let atoms = doc.atoms();
    assert_eq!(atoms.len(), 1);
    assert_eq!(atoms[0].id, atom, "the same atom");
    assert_eq!(atoms[0].range, Some(Range::new(moved.start + 1, moved.end)));
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());

    doc.undo().unwrap();
    assert_eq!(doc.spans(), before, "one undo puts it all back");
}

#[test]
fn a_merge_into_a_span_a_peers_column_cut_short_takes_the_empty_cell_beside_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut doc, id) = with_table_in_history(1, 2);
    type_in(&mut doc, &id, 0, 0, "x");
    let mut peer = doc.fork().unwrap();
    let (left, right) = (cell(&doc, &id, 0, 0), cell(&doc, &id, 0, 1));
    doc.merge_cells(&id, &left, &right).unwrap();
    peer.insert_column(&id, 1).unwrap();
    doc.merge(&mut peer).unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!(map.width(), 3);
    assert_eq!(map.cell(&left).unwrap().colspan(), 1);
    let beside = cell(&doc, &id, 0, 1);
    doc.merge_cells(&id, &left, &beside).unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!(map.cell(&left).unwrap().colspan(), 2);
    assert_eq!(texts(&doc, &id)[0], "x");
}

#[test]
fn a_merge_of_empty_cells_still_leaves_somewhere_to_type() {
    let (mut doc, id) = with_table_in_history(1, 2);
    let a = cell(&doc, &id, 0, 0);
    let b = cell(&doc, &id, 0, 1);
    doc.merge_cells(&id, &a, &b).unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!(map.cell(&a).unwrap().blocks.len(), 1);
    assert_eq!(map.cell(&a).unwrap().colspan(), 2);
}

#[test]
fn a_merge_across_a_span_is_refused_and_a_split_of_a_plain_cell_too() {
    let (mut doc, id) = with_table_in_history(3, 3);
    let b = cell(&doc, &id, 0, 1);
    let c = cell(&doc, &id, 0, 2);
    doc.merge_cells(&id, &b, &c).unwrap();
    let a = cell(&doc, &id, 0, 0);
    let middle = cell(&doc, &id, 1, 1);
    assert!(matches!(
        doc.merge_cells(&id, &a, &middle),
        Err(ModelError::BadTableEdit(_))
    ));
    assert!(matches!(
        doc.split_cell(&id, &a),
        Err(ModelError::BadTableEdit(_))
    ));
    assert!(matches!(
        doc.merge_cells(&id, &a, &a),
        Err(ModelError::BadTableEdit(_))
    ));
}

#[test]
fn split_undoes_a_merge_shape_and_leaves_the_content_in_the_corner() {
    let (mut doc, id) = with_table_in_history(2, 2);
    type_in(&mut doc, &id, 0, 0, "kept");
    let a = cell(&doc, &id, 0, 0);
    let d = cell(&doc, &id, 1, 1);
    doc.merge_cells(&id, &a, &d).unwrap();
    doc.split_cell(&id, &a).unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!((map.height(), map.width()), (2, 2));
    assert!(map.problems().is_empty(), "{:?}", map.problems());
    assert!(!map.cell(&a).unwrap().is_merged());
    assert_eq!(texts(&doc, &id), vec!["kept", "", "", ""]);
}

#[test]
fn a_column_width_is_one_value_per_column() {
    let (mut doc, id) = with_table_in_history(2, 2);
    let cols = doc.table(&id).unwrap().cols().to_vec();
    doc.set_column_width(&id, &cols[0], Some(120)).unwrap();
    assert_eq!(doc.table(&id).unwrap().column_width(&cols[0]), Some(120));
    assert_eq!(doc.table(&id).unwrap().column_width(&cols[1]), None);
    doc.set_column_width(&id, &cols[0], None).unwrap();
    assert_eq!(doc.table(&id).unwrap().column_width(&cols[0]), None);
    doc.set_column_width(&id, &cols[1], Some(80)).unwrap();
    doc.remove_column(&id, &cols[1]).unwrap();
    assert_eq!(doc.table(&id).unwrap().column_width(&cols[1]), None);
}

#[test]
fn a_header_is_a_cell_attribute_and_the_map_reads_a_whole_row() {
    let (mut doc, id) = with_table_in_history(2, 2);
    for col in 0..2 {
        let cell = cell(&doc, &id, 0, col);
        doc.set_cell_attr(&id, &cell, proseframe::model::HEADER_ATTR, true)
            .unwrap();
    }
    let map = doc.table(&id).unwrap();
    assert!(map.row_is_header(0));
    assert!(!map.row_is_header(1));
    assert!(!map.column_is_header(0));
}

#[test]
fn set_cell_attr_refuses_a_cells_identity() {
    let (mut doc, id) = with_table_in_history(1, 2);
    type_in(&mut doc, &id, 0, 0, "kept");
    let cell = cell(&doc, &id, 0, 0);
    for (key, value) in [
        (proseframe::model::TABLE_ATTR, "elsewhere".into()),
        (proseframe::model::ROW_ATTR, "nowhere".into()),
        (proseframe::model::COL_ATTR, "nowhere".into()),
        (proseframe::model::tables::WIDTH_ATTR, 200_i64.into()),
        ("level", 2_i64.into()),
    ] {
        let refused: proseframe::model::AttrValue = value;
        assert!(
            matches!(
                doc.set_cell_attr(&id, &cell, key, refused),
                Err(ModelError::BadTableEdit(_))
            ),
            "{key}"
        );
    }
    let map = doc.table(&id).unwrap();
    assert!(map.problems().is_empty(), "{:?}", map.problems());
    assert_eq!(texts(&doc, &id), ["kept", ""]);
}

#[test]
fn fix_table_moves_a_short_rows_cells_left_without_joining_them() {
    let (mut doc, id) = with_table_in_history(3, 3);
    type_in(&mut doc, &id, 1, 1, "e");
    type_in(&mut doc, &id, 1, 2, "f");
    let index = doc.table(&id).unwrap().cell_at(1, 0).unwrap().blocks[0];
    let range = doc.block(index).unwrap().range;
    doc.delete(range).unwrap();
    doc.fix_table(&id).unwrap();
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    assert_eq!(texts(&doc, &id), ["", "", "", "e", "f", "", "", "", ""]);
    let map = doc.table(&id).unwrap();
    assert!(map.grid_cells().iter().all(|cell| cell.blocks.len() == 1));
}

#[test]
fn fix_table_fills_a_hole_in_place_when_a_spanning_cell_would_move_onto_another() {
    let (mut doc, id) = with_table_in_history(2, 2);
    type_in(&mut doc, &id, 0, 0, "x");
    type_in(&mut doc, &id, 0, 1, "y");
    type_in(&mut doc, &id, 1, 1, "z");
    let (top, below) = (cell(&doc, &id, 0, 0), cell(&doc, &id, 1, 0));
    doc.merge_cells(&id, &top, &below).unwrap();
    assert_eq!(texts(&doc, &id), ["x", "y", "z"]);
    let index = doc.table(&id).unwrap().cell_at(0, 1).unwrap().blocks[0];
    let range = doc.block(index).unwrap().range;
    doc.delete(range).unwrap();
    doc.fix_table(&id).unwrap();
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    assert_eq!(texts(&doc, &id), ["x", "", "z"]);
}

#[test]
fn a_span_is_set_only_where_it_fits() {
    use proseframe::model::{COLSPAN_ATTR, ROWSPAN_ATTR};
    let (mut doc, id) = with_table_in_history(2, 2);
    type_in(&mut doc, &id, 0, 1, "b");
    let corner = cell(&doc, &id, 0, 0);
    for (key, value) in [
        (ROWSPAN_ATTR, 3_i64),
        (COLSPAN_ATTR, 3),
        (COLSPAN_ATTR, 2),
        (ROWSPAN_ATTR, 0),
    ] {
        assert!(
            matches!(
                doc.set_cell_attr(&id, &corner, key, value),
                Err(ModelError::BadTableEdit(_))
            ),
            "{key} {value}"
        );
    }
    assert!(doc.validate().is_empty());
    let below = doc.table(&id).unwrap().cell_at(1, 0).unwrap().blocks[0];
    doc.delete_block(below).unwrap();
    doc.set_cell_attr(&id, &corner, ROWSPAN_ATTR, 2_i64)
        .unwrap();
    assert_eq!(doc.table(&id).unwrap().cell(&corner).unwrap().rowspan(), 2);
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    doc.set_cell_attr(&id, &corner, ROWSPAN_ATTR, 1_i64)
        .unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!(map.cell(&corner).unwrap().rowspan(), 1);
    assert!(!map.cell_at(1, 0).unwrap().phantom);
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    assert_eq!(texts(&doc, &id), ["", "b", "", ""]);
}

#[test]
fn remove_table_takes_the_blocks_and_the_object() {
    let (mut doc, id) = with_table_in_history(2, 2);
    type_in(&mut doc, &id, 0, 0, "gone");
    let before = doc.block_count();
    doc.close_history();
    doc.remove_table(&id).unwrap();
    assert_eq!(doc.tables(), Vec::<TableId>::new());
    assert!(doc.table(&id).is_none());
    assert_eq!(doc.block_count(), before - 4);
    assert!(!doc.text().contains("gone"));
    doc.undo().unwrap();
    assert_eq!(doc.tables(), vec![id.clone()]);
    assert_eq!(doc.table(&id).unwrap().grid_cells().len(), 4);
    assert!(texts(&doc, &id).contains(&"gone".to_owned()));
}

#[test]
fn a_cell_attr_outside_a_table_is_refused() {
    let mut doc = testing::fresh();
    let block = Block::new(builtin::PARAGRAPH).with_attr(proseframe::model::TABLE_ATTR, "t");
    assert!(matches!(
        doc.split_block(doc.len(), block),
        Err(ModelError::Schema(
            proseframe::model::SchemaError::CellAttrOutsideTable { .. }
        ))
    ));
    let block = Block::new(builtin::PARAGRAPH).within(builtin::TABLE);
    assert!(matches!(
        doc.split_block(doc.len(), block),
        Err(ModelError::Schema(
            proseframe::model::SchemaError::MissingAttr { .. }
        ))
    ));
}

#[test]
fn the_memoized_grid_equals_a_fresh_one_after_every_step() {
    let (mut doc, id) = with_table_in_history(3, 3);
    let check = |doc: &Document| {
        let cached = doc.table_maps();
        let fresh = doc.table_maps_uncached();
        assert_eq!(cached.len(), fresh.len());
        for (id, map) in fresh {
            assert_eq!(**cached.get(&id).expect("same tables"), *map, "table {id}");
        }
    };
    check(&doc);
    type_in(&mut doc, &id, 1, 1, "middle");
    check(&doc);
    doc.insert_row(&id, 1).unwrap();
    check(&doc);
    doc.insert_column(&id, 2).unwrap();
    check(&doc);
    let a = cell(&doc, &id, 0, 0);
    let b = cell(&doc, &id, 1, 1);
    doc.merge_cells(&id, &a, &b).unwrap();
    check(&doc);
    doc.split_cell(&id, &a).unwrap();
    check(&doc);
    doc.undo().unwrap();
    check(&doc);
    let rows = doc.table(&id).unwrap().rows().to_vec();
    doc.remove_row(&id, &rows[0]).unwrap();
    check(&doc);
}

#[test]
fn the_memo_is_kept_only_when_the_grid_cannot_have_moved() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut doc, id) = with_table_in_history(2, 2);
    let check = |doc: &Document| {
        for (id, map) in doc.table_maps_uncached() {
            assert_eq!(**doc.table_maps().get(&id).expect("same tables"), *map);
        }
    };
    let outside = doc.block(0).unwrap().text_range().end;

    doc.table(&id).expect("warm");
    doc.insert(outside, "x").unwrap();
    check(&doc);

    doc.table(&id).expect("warm");
    type_in(&mut doc, &id, 0, 0, "in a cell");
    check(&doc);

    doc.table(&id).expect("warm");
    let cell = cell(&doc, &id, 0, 1);
    doc.set_cell_attr(&id, &cell, proseframe::model::HEADER_ATTR, true)
        .unwrap();
    check(&doc);
    assert!(doc.table(&id).unwrap().cell(&cell).unwrap().header);

    doc.table(&id).expect("warm");
    doc.split_block(outside, Block::new(builtin::PARAGRAPH))
        .unwrap();
    check(&doc);

    doc.table(&id).expect("warm");
    let cols = doc.table(&id).unwrap().cols().to_vec();
    doc.set_column_width(&id, &cols[0], Some(64)).unwrap();
    check(&doc);
    assert_eq!(doc.table(&id).unwrap().column_width(&cols[0]), Some(64));

    let mut peer = doc.fork().unwrap();
    peer.insert_row(&id, 0).unwrap();
    doc.table(&id).expect("warm");
    doc.merge(&mut peer).unwrap();
    check(&doc);
    assert_eq!(doc.table(&id).unwrap().height(), 3);
}

#[test]
fn reading_order_walks_the_grid_and_stops_at_the_ends() {
    let (doc, id) = with_table_in_history(2, 2);
    let map = doc.table(&id).unwrap();
    let first = map.cell_at(0, 0).unwrap().cell.clone();
    let last = map.cell_at(1, 1).unwrap().cell.clone();
    assert_eq!(map.cell_after(&last, true), None);
    assert_eq!(map.cell_after(&first, false), None);
    assert_eq!(
        map.cell_after(&first, true),
        Some(map.cell_at(0, 1).unwrap().cell.clone())
    );
    assert_eq!(
        map.next_cell(&first, Axis::Vertical, true),
        Some(map.cell_at(1, 0).unwrap().cell.clone())
    );
}

#[test]
fn typing_in_a_cell_keeps_the_memo_and_only_the_touched_table_rebuilds() {
    let (mut doc, first) = with_table_in_history(2, 2);
    let second = doc.insert_table(doc.len(), 2, 2).unwrap();

    let before_first = doc.table(&first).expect("a table");
    let before_second = doc.table(&second).expect("a table");
    type_in(&mut doc, &first, 0, 0, "words");
    let after_first = doc.table(&first).expect("a table");
    let after_second = doc.table(&second).expect("a table");
    assert!(
        Arc::ptr_eq(&before_first, &after_first),
        "a text insert in a cell moves no grid"
    );
    assert!(Arc::ptr_eq(&before_second, &after_second));

    let cell = cell(&doc, &first, 0, 1);
    let before_first = doc.table(&first).expect("a table");
    let before_second = doc.table(&second).expect("a table");
    doc.set_cell_attr(&first, &cell, proseframe::model::HEADER_ATTR, true)
        .unwrap();
    let after_first = doc.table(&first).expect("a table");
    let after_second = doc.table(&second).expect("a table");
    assert!(!Arc::ptr_eq(&before_first, &after_first), "rebuilt");
    assert!(after_first.cell(&cell).expect("a cell").header);
    assert!(
        Arc::ptr_eq(&before_second, &after_second),
        "the other table was not touched"
    );

    let cols = doc.table(&first).unwrap().cols().to_vec();
    let before_first = doc.table(&first).expect("a table");
    let before_second = doc.table(&second).expect("a table");
    doc.set_column_width(&first, &cols[0], Some(64)).unwrap();
    assert!(!Arc::ptr_eq(&before_first, &doc.table(&first).unwrap()));
    assert!(Arc::ptr_eq(&before_second, &doc.table(&second).unwrap()));
}

fn shape_text(doc: &Document) -> String {
    doc.text().replace('\u{fffc}', "|")
}

fn round_trip(
    doc: &mut Document,
    id: &TableId,
    op: &dyn Fn(&mut Document, &TableId),
) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut expect = |what: &str, ok: bool| {
        if !ok {
            wrong.push(what.to_owned());
        }
    };
    let before = (shape(doc, id), shape_text(doc));
    let depth = doc.undo_depth();
    doc.close_history();
    op(doc, id);
    let after = (shape(doc, id), shape_text(doc));
    expect(
        "one undo entry for the whole command",
        doc.undo_depth() == depth + 1,
    );
    check_cache(doc);
    for (step, want, want_depth) in [
        ("undo", &before, depth),
        ("redo", &after, depth + 1),
        ("the second undo", &before, depth),
    ] {
        if step == "redo" {
            doc.redo().unwrap();
        } else {
            doc.undo().unwrap();
        }
        let now = (shape(doc, id), shape_text(doc));
        expect(&format!("{step} gives {now:?}, not {want:?}"), &now == want);
        expect(
            &format!("{step} leaves the depth at {}", doc.undo_depth()),
            doc.undo_depth() == want_depth,
        );
        check_cache(doc);
    }
    wrong
}

#[test]
fn every_compound_table_operation_is_one_undo_entry() {
    type Edit = fn(&mut Document, &TableId);
    fn fill(doc: &mut Document, id: &TableId) {
        let map = doc.table(id).expect("a table");
        let (rows, cols) = (map.height(), map.width());
        for row in 0..rows {
            for col in 0..cols {
                type_in(doc, id, row, col, &format!("{row}{col}"));
            }
        }
    }
    fn merge_corner(doc: &mut Document, id: &TableId, last: (usize, usize)) {
        let (a, b) = (cell(doc, id, 0, 0), cell(doc, id, last.0, last.1));
        doc.merge_cells(id, &a, &b).unwrap();
    }
    let operations: [(&str, usize, usize, Edit, Edit); 9] = [
        (
            "remove_table",
            2,
            2,
            |doc, id| {
                type_in(doc, id, 0, 0, "one");
                type_in(doc, id, 1, 1, "four");
            },
            |doc, id| doc.remove_table(id).unwrap(),
        ),
        ("merge_cells", 2, 2, fill, |doc, id| {
            merge_corner(doc, id, (1, 1))
        }),
        (
            "merge over empty cells",
            2,
            2,
            |doc, id| type_in(doc, id, 0, 0, "only"),
            |doc, id| merge_corner(doc, id, (1, 1)),
        ),
        (
            "split_cell",
            2,
            2,
            |doc, id| {
                type_in(doc, id, 0, 0, "kept");
                merge_corner(doc, id, (1, 1));
            },
            |doc, id| {
                let merged = cell(doc, id, 0, 0);
                doc.split_cell(id, &merged).unwrap();
            },
        ),
        ("remove_row", 3, 2, fill, |doc, id| {
            let row = doc.table(id).expect("a table").rows()[1].clone();
            doc.remove_row(id, &row).unwrap();
        }),
        (
            "remove_row under a rowspan",
            3,
            2,
            |doc, id| {
                fill(doc, id);
                merge_corner(doc, id, (1, 0));
            },
            |doc, id| {
                let row = doc.table(id).expect("a table").rows()[0].clone();
                doc.remove_row(id, &row).unwrap();
            },
        ),
        (
            "remove_column",
            2,
            3,
            |doc, id| {
                fill(doc, id);
                let col = doc.table(id).expect("a table").cols()[1].clone();
                doc.set_column_width(id, &col, Some(140)).unwrap();
            },
            |doc, id| {
                let col = doc.table(id).expect("a table").cols()[1].clone();
                doc.remove_column(id, &col).unwrap();
            },
        ),
        ("insert_column", 3, 2, fill, |doc, id| {
            doc.insert_column(id, 1).unwrap();
        }),
        ("insert_row", 2, 3, fill, |doc, id| {
            doc.insert_row(id, 1).unwrap();
        }),
    ];
    let wrong: Vec<String> = operations
        .iter()
        .filter_map(|(what, rows, cols, before, op)| {
            let (mut doc, id) = with_table(*rows, *cols);
            before(&mut doc, &id);
            let found = round_trip(&mut doc, &id, op);
            (!found.is_empty()).then(|| format!("{what}: {}", found.join("; ")))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn undo_of_an_order_list_write_alone_refreshes_the_grid() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(3, 3);
    let mut b = a.fork().unwrap();
    let cols = a.table(&id).unwrap().cols().to_vec();
    a.remove_column(&id, &cols[0]).unwrap();
    a.remove_column(&id, &cols[1]).unwrap();
    b.remove_column(&id, &cols[2]).unwrap();
    a.merge(&mut b).unwrap();
    let map = a.table(&id).unwrap();
    assert_eq!((map.height(), map.width()), (3, 0));
    let rows = map.rows().to_vec();
    a.close_history();
    a.remove_row(&id, &rows[0]).unwrap();
    check_cache(&a);
    assert!(a.undo().unwrap());
    check_cache(&a);
    assert_eq!(a.table(&id).unwrap().height(), 3);
    assert!(a.redo().unwrap());
    check_cache(&a);
}

#[test]
fn undo_of_an_added_row_after_the_tables_removal_was_undone_takes_the_row_out() {
    let (mut doc, id) = with_table(2, 2);
    type_in(&mut doc, &id, 0, 0, "kept");
    let before = shape(&doc, &id);
    doc.close_history();
    doc.insert_row(&id, 2).unwrap();
    doc.close_history();
    doc.remove_table(&id).unwrap();
    assert!(doc.undo().unwrap(), "the table comes back");
    assert_eq!(doc.table(&id).map(|m| m.height()), Some(3));
    assert!(doc.undo().unwrap(), "the added row goes");
    check_cache(&doc);
    assert_eq!(shape(&doc, &id), before);
    let rows = doc
        .list(&[id.object_name().as_str(), "rows"])
        .map(|r| r.len());
    assert_eq!(rows, Some(2), "the row id leaves the order list");
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());

    assert!(doc.redo().unwrap());
    assert!(doc.redo().unwrap());
    assert!(doc.table(&id).is_none());
    assert!(doc.undo().unwrap());
    assert!(doc.undo().unwrap());
    assert_eq!(shape(&doc, &id), before);
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    check_cache(&doc);
}
