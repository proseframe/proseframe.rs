use crate::view::view_rig::docs::{layout_for, table_doc, table_doc_then};
use crate::view::view_rig::{BORDER, MIN_COLUMN_WIDTH, typography};
use proseframe::engine::{Access, Command, Editor, Selection, SurfaceConfig};
use proseframe::extension::PointerInput;
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::tables::HANDLE_GRAB;
use proseframe::model::tablemap::CellRef;
use proseframe::model::{Document, TableId, testing};
use proseframe::view::test_host::TestHost;
use proseframe::view::{MonoShaper, Rect};

const ADVANCE: f32 = 10.0;
const SHAPER: MonoShaper = MonoShaper { advance: ADVANCE };

const AFTER: &str = "\nafter";

const ROW_HEIGHT: f32 = 20.0 + 2.0 * (5.0 + BORDER);

fn type_in_cell(doc: &mut Document, id: &TableId, row: usize, col: usize, text: &str) {
    let index = doc
        .table(id)
        .expect("a table")
        .cell_at(row, col)
        .expect("in the grid")
        .first_block()
        .expect("a stored cell");
    let at = doc.block(index).expect("a block").range.start + 1;
    doc.insert(at, text).unwrap();
    doc.take_changes();
}

fn cell_ref(doc: &Document, id: &TableId, row: usize, col: usize) -> CellRef {
    doc.table(id)
        .expect("a table")
        .cell_at(row, col)
        .expect("in the grid")
        .cell
        .clone()
}

fn cell_block(doc: &Document, id: &TableId, row: usize, col: usize) -> usize {
    doc.table(id)
        .expect("a table")
        .cell_at(row, col)
        .expect("in the grid")
        .first_block()
        .expect("a stored cell")
}

#[test]
fn a_table_lays_its_cells_out_on_the_grid_not_in_document_order() {
    let (doc, id) = table_doc(2, 3);
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box").clone();
    assert_eq!(table.col_x, vec![0.0, 100.0, 200.0, 300.0]);
    assert_eq!(table.row_y, vec![0.0, ROW_HEIGHT, 2.0 * ROW_HEIGHT]);
    assert_eq!(table.y, 30.0);

    for row in 0..2 {
        for col in 0..3 {
            let index = cell_block(&doc, &id, row, col);
            let place = layout.block_place(index);
            assert_eq!(
                (place.x, place.y),
                (
                    col as f32 * 100.0 + BORDER + 10.0,
                    30.0 + row as f32 * ROW_HEIGHT + BORDER + 5.0
                ),
                "cell ({row}, {col})"
            );
            assert_eq!(place.width, 100.0 - 2.0 * (BORDER + 10.0));
        }
    }
}

#[test]
fn a_stored_column_width_wins_and_the_rest_share_what_is_left() {
    let (mut doc, id) = table_doc(1, 3);
    let cols: Vec<String> = doc.table(&id).unwrap().cols().to_vec();
    doc.set_column_width(&id, &cols[0], Some(160)).unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box");
    assert_eq!(table.col_x, vec![0.0, 160.0, 230.0, 300.0]);
}

#[test]
fn a_table_wider_than_the_column_keeps_the_widths_it_was_given() {
    let (mut doc, id) = table_doc(1, 2);
    let cols: Vec<String> = doc.table(&id).unwrap().cols().to_vec();
    doc.set_column_width(&id, &cols[0], Some(400)).unwrap();
    doc.set_column_width(&id, &cols[1], Some(200)).unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box");
    assert_eq!(table.col_x, vec![0.0, 400.0, 600.0]);
}

#[test]
fn a_fully_sized_table_narrower_than_the_column_keeps_its_own_width() {
    let (mut doc, id) = table_doc(1, 2);
    let cols: Vec<String> = doc.table(&id).unwrap().cols().to_vec();
    doc.set_column_width(&id, &cols[0], Some(60)).unwrap();
    doc.set_column_width(&id, &cols[1], Some(40)).unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box");
    assert_eq!(table.col_x, vec![0.0, 60.0, 100.0]);
    assert_eq!(table.width(), 100.0);
}

#[test]
fn a_column_width_has_a_bound_whoever_wrote_it() {
    use proseframe::model::tables::{MAX_COLUMN_WIDTH, WIDTHS_KEY};
    let (mut doc, id) = table_doc(1, 3);
    let cols: Vec<String> = doc.table(&id).unwrap().cols().to_vec();
    doc.set_column_width(&id, &cols[0], Some(i64::MAX)).unwrap();
    doc.set_column_width(&id, &cols[1], Some(-500)).unwrap();
    let map = doc.table(&id).unwrap();
    assert_eq!(map.column_width(&cols[0]), Some(MAX_COLUMN_WIDTH));
    assert_eq!(map.column_width(&cols[1]), Some(1));
    let name = id.object_name();
    doc.object_put(&[name.as_str(), WIDTHS_KEY, cols[2].as_str()], i64::MAX)
        .unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box");
    let widths: Vec<f32> = table.col_x.windows(2).map(|x| x[1] - x[0]).collect();
    assert_eq!(
        widths,
        [
            MAX_COLUMN_WIDTH as f32,
            MIN_COLUMN_WIDTH,
            MAX_COLUMN_WIDTH as f32
        ]
    );
}

#[test]
fn a_row_is_as_tall_as_its_tallest_cell() {
    let (mut doc, id) = table_doc(2, 2);
    type_in_cell(&mut doc, &id, 0, 1, "one two three four five six");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box");
    assert_eq!(table.row_y[1] - table.row_y[0], 3.0 * 20.0 + 2.0 * 6.0);
    assert_eq!(table.row_y[2] - table.row_y[1], ROW_HEIGHT);
    let short = layout.block_place(cell_block(&doc, &id, 0, 0));
    let tall = layout.block_place(cell_block(&doc, &id, 0, 1));
    assert_eq!(short.y, tall.y);
}

#[test]
fn a_row_spanning_cell_spreads_what_it_needs_over_the_rows_it_covers() {
    let (mut doc, id) = table_doc(3, 2);
    let a = cell_ref(&doc, &id, 0, 0);
    let b = cell_ref(&doc, &id, 2, 0);
    doc.merge_cells(&id, &a, &b).unwrap();
    doc.take_changes();
    type_in_cell(
        &mut doc,
        &id,
        0,
        0,
        "aaaaaaaaaaaa bbbbbbbbbbbb cccccccccccc dddddddddddd eeeeeeeeeeee",
    );
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box");
    let wanted = 5.0 * 20.0 + 2.0 * 6.0;
    let covered = table.row_y[3] - table.row_y[0];
    assert!(covered >= wanted, "{covered} < {wanted}");
    let heights: Vec<f32> = (0..3)
        .map(|r| table.row_y[r + 1] - table.row_y[r])
        .collect();
    assert_eq!(heights[0], heights[1]);
    assert_eq!(heights[1], heights[2]);
}

#[test]
fn a_cell_holding_several_blocks_stacks_them_inside_it() {
    let (mut doc, id) = table_doc(1, 2);
    type_in_cell(&mut doc, &id, 0, 0, "first");
    let index = cell_block(&doc, &id, 0, 0);
    let end = doc.block(index).unwrap().range.end;
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    editor
        .execute(Command::MoveTo {
            pos: end,
            extend: false,
        })
        .unwrap();
    editor.execute(Command::SplitBlock).unwrap();
    editor
        .execute(Command::InsertText("second".into()))
        .unwrap();
    let doc = editor.document();
    let mut layout = layout_for(doc, 300.0);
    layout.layout_all(doc, &SHAPER);
    let blocks = doc
        .table(&id)
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .blocks
        .clone();
    assert_eq!(blocks.len(), 2, "the cell holds two blocks");
    let first = layout.block_place(blocks[0]);
    let second = layout.block_place(blocks[1]);
    assert_eq!(first.x, second.x);
    assert_eq!(second.y - first.y, 30.0);
    let table = layout.table_box(&id).expect("a box");
    assert_eq!(table.row_y[1], 2.0 * 20.0 + 10.0 + 2.0 * 6.0);
}

#[test]
fn the_caret_and_the_hit_test_agree_inside_a_cell() {
    let (mut doc, id) = table_doc(2, 3);
    type_in_cell(&mut doc, &id, 1, 2, "abc");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let index = cell_block(&doc, &id, 1, 2);
    let start = doc.block(index).unwrap().range.start + 1;
    for offset in 0..=3usize {
        let pos = start + offset;
        let caret = layout.bounds_for_position(&doc, pos, &SHAPER);
        let back = layout.position_for_point(&doc, caret.x + 0.1, caret.y + 5.0, &SHAPER);
        assert_eq!(back, pos, "offset {offset} at {caret:?}");
    }
    let caret = layout.bounds_for_position(&doc, start, &SHAPER);
    let table = layout.table_box(&id).expect("a box");
    assert_eq!(caret.x, 200.0 + BORDER + 10.0);
    assert_eq!(caret.y, table.y + table.row_y[1] + BORDER + 5.0);
}

fn nested_table(container: proseframe::model::BlockType) -> (Editor, DocumentLayout, TableId) {
    use proseframe::model::BlockType;
    let mut doc = testing::fresh();
    doc.insert(1, "first").unwrap();
    doc.set_block_type(0, BlockType::ordered(0)).unwrap();
    doc.split_block(doc.len(), container).unwrap();
    doc.take_changes();
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let end = editor.document().len();
    editor
        .execute(Command::MoveTo {
            pos: end,
            extend: false,
        })
        .unwrap();
    let out = editor
        .execute(Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    assert!(out.is_applied(), "{out:?}");
    let id = editor
        .document()
        .tables()
        .into_iter()
        .next()
        .expect("a table");
    for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        type_in_cell(editor.document_mut(), &id, row, col, "abc");
    }
    let mut layout = layout_for(editor.document(), 300.0);
    layout.layout_all(editor.document(), &SHAPER);
    (editor, layout, id)
}

#[test]
fn a_table_in_a_list_item_or_a_quote_is_indented_and_its_text_stays_in_its_cells() {
    use proseframe::model::BlockType;
    for (container, indent) in [
        (BlockType::ordered(1), 60.0),
        (BlockType::bullet(0), 30.0),
        (BlockType::Blockquote, 20.0),
    ] {
        let (editor, mut layout, id) = nested_table(container.clone());
        let doc = editor.document();
        let table = layout.table_box(&id).expect("a box").clone();
        assert_eq!(table.x, indent, "{container:?}");
        assert_eq!(table.width(), 300.0 - indent, "{container:?}");
        for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let index = cell_block(doc, &id, row, col);
            let cell = table.slot_bounds(row, col).expect("a slot");
            let place = layout.block_place(index);
            let laid_out = layout.ensure_block(doc, index, &SHAPER);
            assert_eq!(
                place.x,
                cell.x + BORDER + 10.0,
                "{container:?} ({row}, {col})"
            );
            assert_eq!(laid_out.text_x, 0.0, "{container:?} ({row}, {col})");
            assert!(!laid_out.style.quote && laid_out.marker.is_none());
            let start = doc.block(index).unwrap().range.start + 1;
            for pos in start..=start + 3 {
                let caret = layout.bounds_for_position(doc, pos, &SHAPER);
                assert!(caret.x <= cell.right(), "{container:?} {pos} at {caret:?}");
                let back = layout.position_for_point(doc, caret.x + 0.1, caret.y + 5.0, &SHAPER);
                assert_eq!(back, pos, "{container:?} ({row}, {col}) at {caret:?}");
            }
        }
    }
    let (editor, mut layout, id) = nested_table(BlockType::ordered(1));
    let mut wider = typography();
    wider.list_indent = 40.0;
    layout.set_typography(wider);
    layout.sync(editor.document());
    assert_eq!(layout.table_box(&id).expect("a box").x, 80.0);
}

fn grid_geometry(layout: &mut DocumentLayout, doc: &Document, id: &TableId) -> String {
    layout.layout_all(doc, &SHAPER);
    let table = layout.table_box(id).expect("a box").clone();
    let places: Vec<_> = table
        .cells
        .iter()
        .flat_map(|cell| cell.blocks.clone())
        .map(|index| layout.block_place(index))
        .collect();
    format!(
        "x {} columns {:?} rows {:?} cells {places:?}",
        table.x, table.col_x, table.row_y
    )
}

#[test]
fn a_table_moved_into_a_list_or_a_cell_made_a_heading_is_placed_again() {
    use proseframe::model::BlockType;
    let (mut doc, id) = table_doc(2, 2);
    type_in_cell(&mut doc, &id, 0, 0, "abc def");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    editor.execute(Command::SelectAll).unwrap();
    let out = editor
        .execute(Command::ToggleList(
            proseframe::model::builtin::ORDERED_ITEM.into(),
        ))
        .unwrap();
    assert!(out.is_applied(), "{out:?}");
    let doc = editor.document();
    layout.sync(doc);
    let mut fresh = layout_for(doc, 300.0);
    assert_eq!(layout.table_box(&id).expect("a box").x, 30.0);
    assert_eq!(
        grid_geometry(&mut layout, doc, &id),
        grid_geometry(&mut fresh, doc, &id)
    );

    let cell = cell_block(doc, &id, 0, 0);
    editor
        .document_mut()
        .set_block_type(cell, BlockType::heading(1).unwrap())
        .unwrap();
    let doc = editor.document();
    layout.sync(doc);
    let mut fresh = layout_for(doc, 300.0);
    assert_eq!(
        grid_geometry(&mut layout, doc, &id),
        grid_geometry(&mut fresh, doc, &id)
    );
}

#[test]
fn a_selection_inside_a_cell_is_measured_in_the_cell() {
    let (mut doc, id) = table_doc(1, 2);
    type_in_cell(&mut doc, &id, 0, 1, "abcd");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let index = cell_block(&doc, &id, 0, 1);
    let start = doc.block(index).unwrap().range.start + 1;
    let rects = layout.rects_for_range(
        &doc,
        proseframe::model::Range::new(start + 1, start + 3),
        &SHAPER,
    );
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].x, 150.0 + BORDER + 10.0 + ADVANCE);
    assert_eq!(rects[0].width, 2.0 * ADVANCE);
}

#[test]
fn an_orphan_stacks_after_the_table_as_an_ordinary_block() {
    let (mut doc, id) = table_doc(2, 2);
    type_in_cell(&mut doc, &id, 1, 0, "orphaned");
    let index = doc.table(&id).unwrap().cell_at(1, 0).unwrap().blocks[0];
    let block = doc
        .block(index)
        .unwrap()
        .block
        .with_attr(proseframe::model::ROW_ATTR, "gone");
    doc.set_block_type(index, block).unwrap();
    doc.take_changes();
    let map = doc.table(&id).expect("a table");
    let orphans: Vec<usize> = map
        .orphans()
        .iter()
        .flat_map(|c| c.blocks.iter().copied())
        .collect();
    assert!(!orphans.is_empty(), "the removed row's cells are orphans");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    for index in orphans {
        let place = layout.block_place(index);
        assert_eq!(place.x, 0.0, "an orphan is at the content column");
        assert_eq!(place.width, 300.0);
    }
}

#[test]
fn the_blocks_before_and_after_a_table_stack_around_it() {
    let (doc, id) = table_doc(2, 2);
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box").clone();
    let after = doc.block_count() - 1;
    assert_eq!(layout.block_place(0).y, 0.0);
    assert_eq!(layout.block_place(after).y, table.y + table.height() + 10.0);
    assert_eq!(
        layout.total_height(),
        table.y + table.height() + 10.0 + 30.0
    );
}

#[test]
fn only_the_exposed_rows_of_a_long_table_are_shaped() {
    let (doc, id) = table_doc(100, 4);
    let mut layout = layout_for(&doc, 400.0);
    let pass = layout.layout_visible(&doc, 0.0..200.0, 0.0, &SHAPER);
    assert!(
        pass.blocks_laid_out < 60,
        "{} blocks shaped for a 200 px viewport",
        pass.blocks_laid_out
    );
    assert!(pass.blocks_laid_out > 8, "{}", pass.blocks_laid_out);
    let before = layout.table_box(&id).expect("a box").y;
    layout.layout_all(&doc, &SHAPER);
    assert_eq!(layout.table_box(&id).expect("a box").y, before);
}

#[test]
fn a_keystroke_in_a_cell_relays_out_that_cell_alone() {
    let (mut doc, id) = table_doc(4, 4);
    let mut layout = layout_for(&doc, 400.0);
    layout.layout_all(&doc, &SHAPER);
    let performed = layout.layouts_performed();
    let generations: Vec<u64> = (0..doc.block_count())
        .map(|i| layout.block_layout_generation(i))
        .collect();
    let index = cell_block(&doc, &id, 2, 2);
    let at = doc.block(index).unwrap().range.start + 1;
    doc.insert(at, "x").unwrap();
    doc.take_changes();
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    assert_eq!(
        layout.layouts_performed() - performed,
        1,
        "one block re-shaped"
    );
    for (i, generation) in generations.iter().enumerate() {
        if i == index {
            continue;
        }
        assert_eq!(
            layout.block_layout_generation(i),
            *generation,
            "block {i} kept its generation"
        );
    }
}

#[test]
fn a_cell_selection_covers_the_hull_of_its_cells() {
    let (doc, id) = table_doc(3, 3);
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let anchor = editor
        .document()
        .block(cell_block(editor.document(), &id, 0, 0))
        .unwrap()
        .range
        .start
        + 1;
    let head = editor
        .document()
        .block(cell_block(editor.document(), &id, 1, 1))
        .unwrap()
        .range
        .start
        + 1;
    editor
        .execute(Command::SelectCells { anchor, head })
        .unwrap();
    let Selection::Cells(cells) = editor.selection() else {
        panic!("a cell selection");
    };
    let map = editor.document().table(&id).expect("a table");
    let rect = cells.rect(&map).expect("a rectangle");
    let table = layout.table_box(&id).expect("a box");
    let bounds = table.rect_bounds(rect).expect("bounds");
    assert_eq!(
        bounds,
        Rect::new(0.0, table.y, 200.0, table.row_y[2] - table.row_y[0])
    );
}

#[test]
fn a_column_edge_is_grabbed_within_the_handle_band() {
    let (doc, id) = table_doc(2, 3);
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box").clone();
    let y = table.y + 5.0;
    assert_eq!(table.column_edge_at(100.0, y), Some(0));
    assert_eq!(table.column_edge_at(100.0 - HANDLE_GRAB + 0.5, y), Some(0));
    assert_eq!(table.column_edge_at(100.0 + HANDLE_GRAB - 0.5, y), Some(0));
    assert_eq!(table.column_edge_at(100.0 - HANDLE_GRAB - 1.0, y), None);
    assert_eq!(table.column_edge_at(0.0, y), None);
    assert_eq!(table.column_edge_at(300.0, y), Some(2));
}

#[test]
fn a_column_width_preview_moves_the_grid_without_writing_it() {
    let (doc, id) = table_doc(2, 2);
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    assert_eq!(layout.table_box(&id).expect("a box").col_x[1], 150.0);
    layout.set_column_width_preview(Some((id.clone(), vec![90.0, 150.0])));
    assert_eq!(layout.table_box(&id).expect("a box").col_x[1], 90.0);
    assert_eq!(layout.table_box(&id).expect("a box").col_x[2], 240.0);
    let cols: Vec<String> = doc.table(&id).unwrap().cols().to_vec();
    assert_eq!(doc.table(&id).unwrap().column_width(&cols[0]), None);
    layout.set_column_width_preview(Some((id.clone(), vec![1.0, 150.0])));
    assert_eq!(
        layout.table_box(&id).expect("a box").col_x[1],
        MIN_COLUMN_WIDTH
    );
    layout.set_column_width_preview(None);
    assert_eq!(layout.table_box(&id).expect("a box").col_x[1], 150.0);
}

#[test]
fn a_point_over_a_cell_names_that_cells_block() {
    let (mut doc, id) = table_doc(2, 3);
    type_in_cell(&mut doc, &id, 1, 1, "here");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box").clone();
    let x = 150.0;
    let y = table.y + table.row_y[1] + 10.0;
    assert_eq!(
        layout.table_slot_at_point(x, y),
        Some((0, 1, 1)),
        "the middle cell of the second row"
    );
    let pos = layout.position_for_point(&doc, x, y, &SHAPER);
    let index = cell_block(&doc, &id, 1, 1);
    let range = doc.block(index).unwrap().text_range();
    assert!(
        range.contains(pos) || pos == range.end,
        "{pos} is not inside {range:?}"
    );
}

#[test]
fn the_table_draws_a_frame_hairlines_and_a_header_wash() {
    let (mut doc, id) = table_doc(2, 2);
    let header = cell_ref(&doc, &id, 0, 0);
    doc.set_cell_attr(
        &id,
        &header,
        "header",
        proseframe::model::AttrValue::Bool(true),
    )
    .unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box").clone();
    let painting = table.painting();
    assert_eq!(painting.frame, table.bounds());
    assert_eq!(painting.headers.len(), 1);
    assert_eq!(
        painting.headers[0],
        table.slot_bounds(0, 0).expect("a slot")
    );
    assert_eq!(painting.rules.len(), 4);
    assert!(
        painting
            .rules
            .iter()
            .all(|r| r.width == BORDER || r.height == BORDER)
    );
}

#[test]
fn a_merged_cell_leaves_no_hairline_across_its_middle() {
    let (mut doc, id) = table_doc(2, 2);
    let a = cell_ref(&doc, &id, 0, 0);
    let b = cell_ref(&doc, &id, 0, 1);
    doc.merge_cells(&id, &a, &b).unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box").clone();
    let painting = table.painting();
    let top = table.y;
    let bottom = table.y + table.row_y[1];
    for rule in &painting.rules {
        if rule.width > BORDER {
            continue;
        }
        assert!(
            rule.y >= bottom - 0.01 || rule.bottom() <= top + 0.01,
            "a vertical hairline crosses the merged cell: {rule:?}"
        );
    }
}

fn cell_center(layout: &mut DocumentLayout, id: &TableId, row: usize, col: usize) -> (f32, f32) {
    let table = layout.table_box(id).expect("a box");
    let bounds = table.slot_bounds(row, col).expect("a slot");
    (
        bounds.x + bounds.width * 0.5,
        bounds.y + bounds.height * 0.5,
    )
}

fn editor_with_table(rows: usize, cols: usize) -> (Editor, DocumentLayout, TableId) {
    let (doc, id) = table_doc(rows, cols);
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    (
        Editor::with_document(doc, SurfaceConfig::rich_text()),
        layout,
        id,
    )
}

#[test]
fn a_click_in_a_cell_places_the_caret_there() {
    let (mut editor, mut layout, id) = editor_with_table(2, 3);
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let point = cell_center(&mut layout, &id, 1, 2);
    edit.click(&mut editor, &mut layout, &SHAPER, point, 1, false)
        .unwrap();
    assert!(matches!(editor.selection(), Selection::Text { .. }));
    let index = cell_block(editor.document(), &id, 1, 2);
    let range = editor.document().block(index).unwrap().text_range();
    let head = editor.selection().head();
    assert!(
        range.contains(head) || head == range.end,
        "{head} {range:?}"
    );
}

#[test]
fn a_drag_inside_one_cell_stays_a_text_selection() {
    let (doc, id) = table_doc(1, 2);
    let mut doc = doc;
    type_in_cell(&mut doc, &id, 0, 0, "hello there");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let bounds = layout
        .table_box(&id)
        .expect("a box")
        .slot_bounds(0, 0)
        .expect("a slot");
    let y = bounds.y + 10.0;
    edit.click(
        &mut editor,
        &mut layout,
        &SHAPER,
        (bounds.x + 12.0, y),
        1,
        false,
    )
    .unwrap();
    edit.drag_to(&mut editor, &mut layout, &SHAPER, bounds.x + 45.0, y)
        .unwrap();
    assert!(
        matches!(editor.selection(), Selection::Text { .. }),
        "still a text selection"
    );
    assert!(!editor.selection().is_collapsed());
    assert!(!edit.is_selecting_cells());
}

#[test]
fn a_drag_that_leaves_its_cell_becomes_a_cell_selection() {
    let (mut editor, mut layout, id) = editor_with_table(3, 3);
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let from = cell_center(&mut layout, &id, 0, 0);
    edit.click(&mut editor, &mut layout, &SHAPER, from, 1, false)
        .unwrap();
    assert!(matches!(editor.selection(), Selection::Text { .. }));
    edit.drag_to(&mut editor, &mut layout, &SHAPER, from.0 + 5.0, from.1)
        .unwrap();
    assert!(matches!(editor.selection(), Selection::Text { .. }));
    let to = cell_center(&mut layout, &id, 1, 1);
    edit.drag_to(&mut editor, &mut layout, &SHAPER, to.0, to.1)
        .unwrap();
    let Selection::Cells(cells) = editor.selection() else {
        panic!("a cell selection");
    };
    assert_eq!(cells.anchor, cell_ref(editor.document(), &id, 0, 0));
    assert_eq!(cells.head, cell_ref(editor.document(), &id, 1, 1));
    assert!(edit.is_selecting_cells());

    let to = cell_center(&mut layout, &id, 2, 2);
    edit.drag_to(&mut editor, &mut layout, &SHAPER, to.0, to.1)
        .unwrap();
    let Selection::Cells(cells) = editor.selection() else {
        panic!("a cell selection");
    };
    assert_eq!(cells.head, cell_ref(editor.document(), &id, 2, 2));
    edit.drag_to(&mut editor, &mut layout, &SHAPER, from.0, from.1)
        .unwrap();
    let Selection::Cells(cells) = editor.selection() else {
        panic!("still a cell selection");
    };
    assert_eq!(cells.head, cells.anchor);
}

#[test]
fn a_cell_drag_still_counts_as_a_drag_in_progress() {
    let (mut editor, mut layout, id) = editor_with_table(3, 3);
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    assert!(!edit.is_drag_selecting(), "nothing is down yet");
    let from = cell_center(&mut layout, &id, 0, 0);
    edit.click(&mut editor, &mut layout, &SHAPER, from, 1, false)
        .unwrap();
    assert!(edit.is_dragging());
    assert!(edit.is_drag_selecting(), "a text drag is a drag");
    let to = cell_center(&mut layout, &id, 1, 1);
    edit.drag_to(&mut editor, &mut layout, &SHAPER, to.0, to.1)
        .unwrap();
    assert!(!edit.is_dragging(), "the text drag is gone");
    assert!(edit.is_selecting_cells());
    assert!(
        edit.is_drag_selecting(),
        "the rectangle is still a gesture in progress"
    );
    edit.end_drag();
    assert!(!edit.is_drag_selecting(), "the button came up");
}

#[test]
fn shift_clicking_another_cell_extends_into_a_rectangle() {
    let (mut editor, mut layout, id) = editor_with_table(2, 2);
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let from = cell_center(&mut layout, &id, 0, 0);
    edit.click(&mut editor, &mut layout, &SHAPER, from, 1, false)
        .unwrap();
    edit.end_drag();
    let to = cell_center(&mut layout, &id, 1, 1);
    edit.click(&mut editor, &mut layout, &SHAPER, to, 1, true)
        .unwrap();
    let Selection::Cells(cells) = editor.selection() else {
        panic!("a cell selection");
    };
    assert_eq!(cells.anchor, cell_ref(editor.document(), &id, 0, 0));
    assert_eq!(cells.head, cell_ref(editor.document(), &id, 1, 1));

    let to = cell_center(&mut layout, &id, 0, 1);
    edit.click(&mut editor, &mut layout, &SHAPER, to, 1, true)
        .unwrap();
    let Selection::Cells(cells) = editor.selection() else {
        panic!("a cell selection");
    };
    assert_eq!(cells.anchor, cell_ref(editor.document(), &id, 0, 0));
    assert_eq!(cells.head, cell_ref(editor.document(), &id, 0, 1));
}

#[test]
fn shift_clicking_in_the_same_cell_stays_a_text_selection() {
    let (doc, id) = table_doc(1, 2);
    let mut doc = doc;
    type_in_cell(&mut doc, &id, 0, 0, "hello there");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let bounds = layout
        .table_box(&id)
        .expect("a box")
        .slot_bounds(0, 0)
        .expect("a slot");
    let y = bounds.y + 10.0;
    edit.click(
        &mut editor,
        &mut layout,
        &SHAPER,
        (bounds.x + 12.0, y),
        1,
        false,
    )
    .unwrap();
    edit.end_drag();
    edit.click(
        &mut editor,
        &mut layout,
        &SHAPER,
        (bounds.x + 45.0, y),
        1,
        true,
    )
    .unwrap();
    assert!(matches!(editor.selection(), Selection::Text { .. }));
    assert!(!editor.selection().is_collapsed());
}

#[test]
fn a_column_resize_previews_while_dragging_and_writes_once_on_release() {
    let (mut editor, mut layout, id) = editor_with_table(2, 2);
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let table = layout.table_box(&id).expect("a box").clone();
    let edge_x = table.col_x[1];
    let y = table.y + 5.0;
    assert!(edit.hover(&mut layout, edge_x, y));
    assert!(edit.hovering_column_edge());
    assert!(edit.begin_resize(&mut layout, edge_x, y));
    assert!(edit.is_resizing());
    assert!(editor.selection().is_collapsed());

    assert!(edit.resize_to(&mut layout, edge_x - 40.0));
    assert_eq!(layout.table_box(&id).expect("a box").col_x[1], 110.0);
    let cols: Vec<String> = editor.document().table(&id).unwrap().cols().to_vec();
    assert_eq!(
        editor.document().table(&id).unwrap().column_width(&cols[0]),
        None
    );
    assert!(
        editor.document_mut().take_changes().is_empty(),
        "the drag produced a change record before release"
    );

    assert!(edit.end_resize(&mut editor, &mut layout).unwrap());
    assert!(!edit.is_resizing());
    assert_eq!(
        editor.document().table(&id).unwrap().column_width(&cols[0]),
        Some(110)
    );
    assert_eq!(layout.column_width_preview(), None);
    assert_eq!(layout.table_box(&id).expect("a box").col_x[1], 110.0);
}

#[test]
fn a_resize_cannot_drag_a_column_below_the_minimum() {
    let (mut editor, mut layout, id) = editor_with_table(1, 2);
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let table = layout.table_box(&id).expect("a box").clone();
    let edge_x = table.col_x[1];
    edit.begin_resize(&mut layout, edge_x, table.y + 5.0);
    edit.resize_to(&mut layout, edge_x - 1000.0);
    edit.end_resize(&mut editor, &mut layout).unwrap();
    let cols: Vec<String> = editor.document().table(&id).unwrap().cols().to_vec();
    assert_eq!(
        editor.document().table(&id).unwrap().column_width(&cols[0]),
        Some(MIN_COLUMN_WIDTH as i64)
    );
}

#[test]
fn arrow_down_at_a_cells_last_row_goes_to_the_cell_below_in_the_same_column() {
    let (mut doc, id) = table_doc(3, 3);
    for row in 0..3 {
        for col in 0..3 {
            type_in_cell(&mut doc, &id, row, col, &format!("r{row}c{col}"));
        }
    }
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let index = cell_block(editor.document(), &id, 1, 1);
    let start = editor.document().block(index).unwrap().range.start + 1;
    editor
        .execute(Command::MoveTo {
            pos: start + 1,
            extend: false,
        })
        .unwrap();
    edit.move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
        .unwrap();
    assert_eq!(
        editor.document().cell_of(editor.selection().head() - 1),
        Some((id.clone(), cell_ref(editor.document(), &id, 2, 1))),
        "down goes to the cell below, not the one to the right"
    );
    edit.move_vertical(&mut editor, &mut layout, &SHAPER, -1, false)
        .unwrap();
    edit.move_vertical(&mut editor, &mut layout, &SHAPER, -1, false)
        .unwrap();
    assert_eq!(
        editor.document().cell_of(editor.selection().head() - 1),
        Some((id.clone(), cell_ref(editor.document(), &id, 0, 1))),
        "and up goes back the same way"
    );
}

#[test]
fn arrow_movement_leaves_a_table_structurally_and_enters_it_under_the_caret() {
    let (mut doc, id) = table_doc(2, 3);
    for col in 0..3 {
        type_in_cell(&mut doc, &id, 0, col, "top");
        type_in_cell(&mut doc, &id, 1, col, "bottom");
    }
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let index = cell_block(editor.document(), &id, 0, 1);
    let start = editor.document().block(index).unwrap().range.start + 1;
    editor
        .execute(Command::MoveTo {
            pos: start,
            extend: false,
        })
        .unwrap();
    edit.move_vertical(&mut editor, &mut layout, &SHAPER, -1, false)
        .unwrap();
    assert_eq!(
        editor.document().cell_of(editor.selection().head() - 1),
        None
    );
    edit.move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
        .unwrap();
    assert_eq!(
        editor.document().cell_of(editor.selection().head() - 1),
        Some((id.clone(), cell_ref(editor.document(), &id, 0, 0)))
    );
    edit.move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
        .unwrap();
    edit.move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
        .unwrap();
    assert_eq!(
        editor.document().cell_of(editor.selection().head() - 1),
        None
    );
}

#[test]
fn a_row_spanning_cell_steps_out_of_its_whole_span_at_once() {
    let (mut doc, id) = table_doc(3, 2);
    let a = cell_ref(&doc, &id, 0, 0);
    let b = cell_ref(&doc, &id, 1, 0);
    doc.merge_cells(&id, &a, &b).unwrap();
    doc.take_changes();
    type_in_cell(&mut doc, &id, 0, 0, "merged");
    type_in_cell(&mut doc, &id, 2, 0, "under");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let index = cell_block(editor.document(), &id, 0, 0);
    let start = editor.document().block(index).unwrap().range.start + 1;
    editor
        .execute(Command::MoveTo {
            pos: start,
            extend: false,
        })
        .unwrap();
    edit.move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
        .unwrap();
    assert_eq!(
        editor.document().cell_of(editor.selection().head() - 1),
        Some((id.clone(), cell_ref(editor.document(), &id, 2, 0))),
        "the row the merged cell's span ends before"
    );
}

#[test]
fn tab_moves_between_cells_and_the_engine_keeps_the_caret_in_one() {
    let (doc, id) = table_doc(2, 2);
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let index = cell_block(editor.document(), &id, 0, 0);
    let start = editor.document().block(index).unwrap().range.start + 1;
    editor
        .execute(Command::MoveTo {
            pos: start,
            extend: false,
        })
        .unwrap();
    editor.execute(Command::GoToNextCell).unwrap();
    assert_eq!(
        editor.document().cell_of(editor.selection().head() - 1),
        Some((id.clone(), cell_ref(editor.document(), &id, 0, 1)))
    );
}

#[test]
fn a_composition_inside_a_cell_is_measured_in_the_cell() {
    let (mut doc, id) = table_doc(2, 2);
    type_in_cell(&mut doc, &id, 1, 1, "abc");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let index = cell_block(&doc, &id, 1, 1);
    let start = doc.block(index).unwrap().range.start + 1;
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    editor
        .set_selection(proseframe::engine::Selection::caret(start + 3))
        .unwrap();

    editor.begin_composition().unwrap();
    editor.update_composition("\u{b4}", 1).unwrap();
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    assert_eq!(layout.block_layout(index).unwrap().text, "abc\u{b4}");

    let range = editor.composition_range().expect("a composition");
    let rects = layout.rects_for_range(editor.document(), range, &SHAPER);
    assert_eq!(rects.len(), 1);
    let table = layout.table_box(&id).expect("a box");
    let cell = table.slot_bounds(1, 1).expect("a slot");
    assert!(
        rects[0].x >= cell.x && rects[0].right() <= cell.right(),
        "{:?} is outside {cell:?}",
        rects[0]
    );
    assert_eq!(rects[0].x, cell.x + BORDER + 10.0 + 3.0 * ADVANCE);

    editor.update_composition("é", 1).unwrap();
    editor.end_composition().unwrap();
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    assert_eq!(layout.block_layout(index).unwrap().text, "abcé");
}

#[test]
fn a_cell_selection_reports_the_head_cells_text_to_the_input_method() {
    let (mut editor, mut layout, id) = editor_with_table(2, 2);
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();
    let from = cell_center(&mut layout, &id, 0, 0);
    let to = cell_center(&mut layout, &id, 1, 1);
    edit.click(&mut editor, &mut layout, &SHAPER, from, 1, false)
        .unwrap();
    edit.drag_to(&mut editor, &mut layout, &SHAPER, to.0, to.1)
        .unwrap();
    let head_block = cell_block(editor.document(), &id, 1, 1);
    let head_range = editor.document().block(head_block).unwrap().text_range();
    assert_eq!(
        proseframe::adapter::front_end::ime::reported_selection(&editor).range(),
        head_range
    );
    assert_eq!(editor.selection().range(), head_range);
}

#[test]
fn the_accessibility_runs_say_where_each_cell_is() {
    let (mut doc, id) = table_doc(2, 3);
    for row in 0..2 {
        for col in 0..3 {
            type_in_cell(&mut doc, &id, row, col, "cell");
        }
    }
    let header = cell_ref(&doc, &id, 0, 0);
    doc.set_cell_attr(
        &id,
        &header,
        "header",
        proseframe::model::AttrValue::Bool(true),
    )
    .unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let blocks: Vec<(
        usize,
        (f32, f32),
        std::rc::Rc<proseframe::extension::layout::BlockLayout>,
    )> = layout
        .laid_out_places_in(0.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    let runs = proseframe::adapter::front_end::a11y::text_runs_with_tables(&blocks, |b| {
        layout.cell_position(b)
    });

    let described: Vec<String> = runs
        .iter()
        .filter_map(|r| r.table.as_ref().and_then(|t| t.description.clone()))
        .collect();
    assert_eq!(
        described,
        vec![
            "table, 2 rows, 3 columns, column header, row 1, column 1".to_owned(),
            "row 1, column 2".to_owned(),
            "row 1, column 3".to_owned(),
            "row 2, column 1".to_owned(),
            "row 2, column 2".to_owned(),
            "row 2, column 3".to_owned(),
        ]
    );
    let middle = runs
        .iter()
        .find(|r| {
            r.table
                .as_ref()
                .is_some_and(|t| t.row == 1 && t.column == 2)
        })
        .expect("a run in the last cell");
    let table = middle.table.as_ref().unwrap();
    assert_eq!((table.row_span, table.column_span), (1, 1));
    assert!(!table.header);
    assert!(runs.iter().any(|r| r.table.is_none()));
}

#[test]
fn a_merged_cell_announces_its_span() {
    let (mut doc, id) = table_doc(2, 2);
    let a = cell_ref(&doc, &id, 0, 0);
    let b = cell_ref(&doc, &id, 1, 1);
    doc.merge_cells(&id, &a, &b).unwrap();
    doc.take_changes();
    type_in_cell(&mut doc, &id, 0, 0, "merged");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let index = cell_block(&doc, &id, 0, 0);
    let blocks: Vec<_> = layout
        .laid_out_places_in(0.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    let runs = proseframe::adapter::front_end::a11y::text_runs_with_tables(&blocks, |b| {
        layout.cell_position(b)
    });
    let first = runs
        .iter()
        .find(|r| r.block == index)
        .and_then(|r| r.table.as_ref())
        .expect("the merged cell's run says it is in a table");
    assert_eq!(
        first.description.as_deref(),
        Some("table, 2 rows, 2 columns, row 1, column 1, spans 2 rows, spans 2 columns")
    );
    let cells: Vec<_> = runs
        .iter()
        .filter_map(|r| r.table.as_ref())
        .map(|t| (t.row, t.column, t.row_span, t.column_span))
        .collect();
    assert!(
        cells.iter().all(|c| *c == (0, 0, 2, 2)),
        "every cell run is the merged cell's: {cells:?}"
    );
}

#[test]
fn a_range_from_one_cell_to_another_is_measured_in_each_cell() {
    let (mut doc, id) = table_doc_then(1, 2, AFTER);
    type_in_cell(&mut doc, &id, 0, 0, "alpha");
    type_in_cell(&mut doc, &id, 0, 1, "omega");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);

    let left = cell_block(&doc, &id, 0, 0);
    let right = cell_block(&doc, &id, 0, 1);
    let start = doc.block(left).unwrap().range.start + 1;
    let end = doc.block(right).unwrap().range.end;
    let range = proseframe::model::Range::new(start, end);

    let rects = layout.rects_for_range(&doc, range, &SHAPER);
    assert_eq!(rects.len(), 2, "one row rect per cell: {rects:?}");
    assert!(rects[0].x < 150.0, "{:?}", rects[0]);
    assert!(rects[1].x >= 150.0, "{:?}", rects[1]);
    assert!(
        rects[0].right() <= 150.0 + 0.01,
        "the left cell's row must not reach into the right column: {:?}",
        rects[0]
    );
    assert_eq!(rects[0].y, rects[1].y);

    let rows = layout.rows_for_range(&doc, range, &SHAPER);
    assert_eq!(rows.len(), 2, "{rows:?}");
    let glyphs = layout.glyph_rects_for_range(&doc, range, &SHAPER);
    assert_eq!(glyphs.len(), 2, "one glyph span per cell: {glyphs:?}");
    let laid = layout.laid_out_rects_for_range(&doc, range, &SHAPER);
    assert_eq!(laid.len(), 2, "one rect per cell: {laid:?}");
    assert!(laid[0].right() <= 150.0 + 0.01, "{:?}", laid[0]);
    assert!(laid[1].x >= 150.0, "{:?}", laid[1]);
}

#[test]
fn measuring_a_row_of_a_long_table_does_not_move_the_rows_above_it() {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), 100, 3).unwrap();
    doc.take_changes();

    let mut layout = layout_for(&doc, 300.0);
    let table_top = layout.table_box(&id).expect("a box").y;
    let viewport = 1000.0..1400.0;
    layout.layout_visible(&doc, viewport.clone(), 100.0, &SHAPER);
    let anchor = layout.anchor_for(1000.0);
    let after = layout.scroll_for(anchor);
    assert!(
        (after - 1000.0).abs() < 0.5,
        "the anchor must round-trip: {after}"
    );
    assert_eq!(
        layout.table_box(&id).expect("a box").y,
        table_top,
        "measuring the middle rows moved the table's top"
    );
    let block = cell_block(&doc, &id, 40, 0);
    let before = layout.block_top(block);
    layout.layout_all(&doc, &SHAPER);
    let after = layout.block_top(block);
    assert_eq!(before, after, "row 40 moved when the rest was measured");
}

fn misplaced(doc: &Document, layout: &mut DocumentLayout) -> Vec<String> {
    let total = layout.total_height();
    let mut wrong = Vec::new();
    if total <= 0.0 {
        wrong.push("no height".to_owned());
    }
    for index in 0..doc.block_count() {
        let place = layout.block_place(index);
        if place.width <= 0.0 {
            wrong.push(format!("block {index} has no width"));
        }
        if place.y < 0.0 || place.y > total {
            wrong.push(format!(
                "block {index} at {} is outside the document's 0..{total}",
                place.y
            ));
        }
    }
    wrong
}

#[test]
fn every_grid_edit_and_its_undo_re_place_the_table() {
    type Edit = fn(&mut Document, &TableId);
    fn nothing(_: &mut Document, _: &TableId) {}
    fn merge(doc: &mut Document, id: &TableId) {
        let (a, b) = (cell_ref(doc, id, 0, 0), cell_ref(doc, id, 1, 1));
        doc.merge_cells(id, &a, &b).unwrap();
    }
    let edits: [(&str, Edit, Edit); 5] = [
        ("insert_row", nothing, |doc, id| {
            doc.insert_row(id, 1).unwrap();
        }),
        ("insert_column", nothing, |doc, id| {
            doc.insert_column(id, 1).unwrap();
        }),
        ("merge", nothing, merge),
        ("split", merge, |doc, id| {
            let merged = cell_ref(doc, id, 0, 0);
            doc.split_cell(id, &merged).unwrap();
        }),
        ("remove_table", nothing, |doc, id| {
            doc.remove_table(id).unwrap();
        }),
    ];
    let wrong: Vec<String> = edits
        .iter()
        .filter_map(|(what, prepare, edit)| {
            let (mut doc, id) = table_doc_then(3, 3, AFTER);
            prepare(&mut doc, &id);
            doc.take_changes();
            let mut layout = layout_for(&doc, 300.0);
            layout.layout_all(&doc, &SHAPER);
            let before = layout.total_height();
            let mut problems = misplaced(&doc, &mut layout);
            for step in ["edit", "undo"] {
                if step == "edit" {
                    edit(&mut doc, &id);
                } else {
                    doc.undo().unwrap();
                }
                doc.take_changes();
                layout.sync(&doc);
                layout.layout_all(&doc, &SHAPER);
                let found = misplaced(&doc, &mut layout);
                problems.extend(found.into_iter().map(|p| format!("after the {step}, {p}")));
            }
            if layout.total_height() != before {
                problems.push(format!(
                    "the undo left the height at {}, not {before}",
                    layout.total_height()
                ));
            }
            (!problems.is_empty()).then(|| format!("{what}: {}", problems.join("; ")))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_keystroke_that_grows_a_cell_moves_only_what_is_below() {
    let (mut doc, id) = table_doc_then(3, 2, AFTER);
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let above = layout.block_top(cell_block(&doc, &id, 0, 0));
    let below = layout.block_top(cell_block(&doc, &id, 2, 0));
    let first = layout.block_top(0);

    type_in_cell(&mut doc, &id, 1, 0, "aaaaaaaaaaaaaaaaaaaa");
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);

    assert_eq!(
        layout.block_top(0),
        first,
        "the block before the table moved"
    );
    assert_eq!(
        layout.block_top(cell_block(&doc, &id, 0, 0)),
        above,
        "row 0 moved"
    );
    assert!(
        layout.block_top(cell_block(&doc, &id, 2, 0)) > below,
        "row 2 did not move down"
    );
}

#[test]
fn a_drag_out_of_the_table_before_a_rectangle_is_up_stays_a_text_selection() {
    let (doc, id) = table_doc_then(2, 2, AFTER);
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box").clone();
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let mut edit = proseframe::adapter::front_end::editing::EditState::new();

    let a = cell_center(&mut layout, &id, 0, 0);
    edit.click(&mut editor, &mut layout, &SHAPER, a, 1, false)
        .unwrap();
    edit.drag_to(
        &mut editor,
        &mut layout,
        &SHAPER,
        a.0,
        table.y + table.height() + 40.0,
    )
    .unwrap();
    assert!(
        matches!(editor.selection(), Selection::Text { .. }),
        "leaving the table without crossing a cell is a text selection"
    );
}

#[test]
fn a_table_alone_in_the_document_places_and_hit_tests() {
    let mut doc = testing::fresh();
    let id = doc.insert_table(1, 2, 2).unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box").clone();
    let ty = table.y;
    for row in 0..2 {
        for col in 0..2 {
            let (x, y) = cell_center(&mut layout, &id, row, col);
            assert_eq!(
                layout.block_at_point(x, y),
                cell_block(&doc, &id, row, col),
                "cell ({row}, {col})"
            );
        }
    }
    let _ = layout.block_at_point(150.0, ty + table.height() + 500.0);
    let _ = layout.block_at_point(-50.0, -50.0);
    let _ = layout.hit_test(&doc, 150.0, ty + table.height() + 500.0, &SHAPER);
    assert!(
        layout.total_height() >= ty + table.stack_height(),
        "the table must be inside the document's height"
    );
}

#[test]
fn up_from_the_first_row_of_a_table_lands_in_the_paragraph_above() {
    let (mut doc, id) = table_doc_then(2, 2, AFTER);
    type_in_cell(&mut doc, &id, 0, 1, "cell");
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let block = cell_block(&doc, &id, 0, 1);
    let pos = doc.block(block).unwrap().range.start + 1;
    let goal_x = layout
        .bounds_for_caret(&doc, pos, Default::default(), &SHAPER)
        .x;
    let (up, affinity) = layout.move_vertical(&doc, pos, Default::default(), goal_x, -1, &SHAPER);
    assert_eq!(
        layout.caret_row(&doc, up, affinity, &SHAPER).block,
        0,
        "up from row 0 must reach the paragraph above the table"
    );
}

#[test]
fn up_and_down_at_the_ends_of_the_document_do_not_panic() {
    let mut doc = testing::fresh();
    let id = doc.insert_table(1, 2, 2).unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let first = cell_block(&doc, &id, 0, 0);
    let last = cell_block(&doc, &id, 1, 1);
    let top = doc.block(first).unwrap().range.start + 1;
    let bottom = doc.block(last).unwrap().range.start + 1;
    let _ = layout.move_vertical(&doc, top, Default::default(), 0.0, -1, &SHAPER);
    let _ = layout.move_vertical(&doc, bottom, Default::default(), 0.0, 1, &SHAPER);
    let _ = layout.move_vertical(&doc, top, Default::default(), 0.0, -20, &SHAPER);
    let _ = layout.move_vertical(&doc, bottom, Default::default(), 0.0, 20, &SHAPER);
}

#[test]
fn a_merged_cells_box_covers_every_slot_it_spans() {
    let (mut doc, id) = table_doc_then(3, 3, AFTER);
    let a = cell_ref(&doc, &id, 0, 0);
    let b = cell_ref(&doc, &id, 1, 1);
    doc.merge_cells(&id, &a, &b).unwrap();
    doc.take_changes();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    let table = layout.table_box(&id).expect("a box").clone();
    let map = doc.table(&id).unwrap();
    let cell = map.cell_at(0, 0).unwrap();
    let bounds = table.cell_bounds(cell).expect("a box");
    assert_eq!(bounds.x, table.x + table.col_x[0]);
    assert_eq!(bounds.right(), table.x + table.col_x[2]);
    assert_eq!(bounds.y, table.y + table.row_y[0]);
    assert_eq!(bounds.bottom(), table.y + table.row_y[2]);
}

#[test]
fn a_drag_out_of_its_cell_selects_cells_and_escape_drops_them_to_a_caret_in_the_head_cell() {
    let (doc, id) = table_doc(2, 2);
    let mut host = TestHost::new(doc);
    host.draw();
    let table = host.layout.table_box(&id).expect("a box").clone();
    let center = |row: usize, col: usize| {
        let slot = table.slot_bounds(row, col).expect("a slot");
        (slot.x + slot.width * 0.5, slot.y + slot.height * 0.5)
    };
    host.pointer(PointerInput::down(center(0, 0)));
    assert!(matches!(host.editor.selection(), Selection::Text { .. }));
    host.pointer(PointerInput::moved(center(1, 1), true));
    host.pointer(PointerInput::up(center(1, 1)));
    let Selection::Cells(cells) = host.editor.selection() else {
        panic!("leaving the cell promoted it to a rectangle");
    };
    assert_ne!(cells.anchor, cells.head);

    let escaped = host.key("escape");
    assert!(escaped.response.consumed && escaped.response.redraw);
    let head = host
        .block_start(cell_block(host.editor.document(), &id, 1, 1))
        .unwrap();
    assert_eq!(host.editor.selection(), Selection::caret(head));
}

#[test]
fn tab_moves_between_the_cells_of_a_read_only_table_and_writes_nothing() {
    let (doc, id) = table_doc(2, 2);
    let mut host = TestHost::new(doc);
    host.editor.set_access(Access::ReadOnly).unwrap();
    host.draw();
    let version = host.editor.document_mut().version();
    let cell = |host: &TestHost, col: usize| {
        host.block_start(cell_block(host.editor.document(), &id, 0, col))
            .unwrap()
    };
    let (first, second) = (cell(&host, 0), cell(&host, 1));
    host.select(first, first);
    assert!(host.key("tab").response.consumed);
    assert_eq!(host.selection(), (second, second));
    host.key("shift-tab");
    assert_eq!(host.selection(), (first, first));
    assert_eq!(host.editor.document_mut().version(), version);
}
