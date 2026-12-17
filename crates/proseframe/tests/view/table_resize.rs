use crate::view::view_rig::SHAPER;
use crate::view::view_rig::{MIN_COLUMN_WIDTH, typography};
use proseframe::adapter::front_end::editing::EditState;
use proseframe::document::Feature;
use proseframe::engine::{Access, Command, Editor, Selection, SurfaceConfig};
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::{
    CursorIcon, Extension, Handled, Host, InputOwner, PointerEvent, PointerInput,
};
use proseframe::model::{TableId, testing};
use proseframe::view::test_host::TestHost;

const WIDTH: f32 = 300.0;

fn table_editor(
    rows: usize,
    cols: usize,
    stored: &[(usize, i64)],
    width: f32,
) -> (Editor, DocumentLayout, TableId) {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), rows, cols).unwrap();
    let ids: Vec<String> = doc.table(&id).unwrap().cols().to_vec();
    for (col, w) in stored {
        doc.set_column_width(&id, &ids[*col], Some(*w)).unwrap();
    }
    doc.take_changes();
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(width);
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    (
        Editor::with_document(doc, SurfaceConfig::rich_text()),
        layout,
        id,
    )
}

fn widths(layout: &mut DocumentLayout, id: &TableId) -> Vec<f32> {
    let table = layout.table_box(id).expect("a box");
    table.col_x.windows(2).map(|e| e[1] - e[0]).collect()
}

fn edge_x(layout: &mut DocumentLayout, id: &TableId, col: usize) -> f32 {
    let table = layout.table_box(id).expect("a box");
    table.x + table.col_x[col + 1]
}

fn table_top(layout: &mut DocumentLayout, id: &TableId) -> f32 {
    layout.table_box(id).expect("a box").y + 5.0
}

fn stored_widths(editor: &Editor, id: &TableId) -> Vec<Option<i64>> {
    let map = editor.document().table(id).expect("a table");
    map.cols().iter().map(|c| map.column_width(c)).collect()
}

fn drag_checking(
    edit: &mut EditState,
    layout: &mut DocumentLayout,
    id: &TableId,
    col: usize,
    deltas: &[f32],
) -> Vec<f32> {
    let press_x = edge_x(layout, id, col);
    let y = table_top(layout, id);
    assert!(
        edit.begin_resize(layout, press_x, y),
        "the edge of column {col} is a handle"
    );
    let start = widths(layout, id);
    let start_edge = edge_x(layout, id, col);
    let start_total: f32 = start.iter().sum();
    let mut last = start.clone();
    for delta in deltas {
        edit.resize_to(layout, press_x + delta);
        let now = widths(layout, id);
        let clamped = (start[col] + delta).max(MIN_COLUMN_WIDTH);
        let moved = clamped - start[col];
        assert_eq!(
            now[col], clamped,
            "column {col} at delta {delta}: the dragged column takes the offset"
        );
        for (c, w) in now.iter().enumerate() {
            if c != col {
                assert_eq!(
                    *w, start[c],
                    "column {c} moved while column {col} was dragged by {delta}"
                );
            }
        }
        assert_eq!(
            edge_x(layout, id, col),
            start_edge + moved,
            "the dragged edge is under the pointer at delta {delta}"
        );
        let total: f32 = now.iter().sum();
        assert_eq!(
            total,
            start_total + moved,
            "the table's own width changed by {moved} at delta {delta}"
        );
        last = now;
    }
    last
}

#[test]
fn every_edge_of_a_fresh_table_moves_its_own_column_and_no_other() {
    for col in 0..3 {
        for deltas in [
            [10.0, 25.0, 40.0, 70.0].as_slice(),
            [-10.0, -25.0, -40.0, -55.0].as_slice(),
            [20.0, -20.0, 60.0, -60.0].as_slice(),
        ] {
            let (mut editor, mut layout, id) = table_editor(2, 3, &[], WIDTH);
            let mut edit = EditState::new();
            let previewed = drag_checking(&mut edit, &mut layout, &id, col, deltas);
            assert!(edit.end_resize(&mut editor, &mut layout).unwrap());
            assert_eq!(
                widths(&mut layout, &id),
                previewed,
                "column {col}, deltas {deltas:?}: the release is what was previewed"
            );
        }
    }
}

#[test]
fn every_edge_of_a_fully_sized_table_does_the_same() {
    for col in 0..3 {
        let (mut editor, mut layout, id) = table_editor(2, 3, &[(0, 120), (1, 80), (2, 60)], WIDTH);
        let mut edit = EditState::new();
        let previewed = drag_checking(&mut edit, &mut layout, &id, col, &[30.0, 90.0, -50.0]);
        assert!(edit.end_resize(&mut editor, &mut layout).unwrap());
        assert_eq!(widths(&mut layout, &id), previewed, "column {col}");
        let stored = stored_widths(&editor, &id);
        for (c, w) in stored.iter().enumerate() {
            let want = [120, 80, 60][c];
            if c == col {
                assert_eq!(*w, Some(previewed[c].round() as i64));
            } else {
                assert_eq!(*w, Some(want), "column {c} was rewritten");
            }
        }
    }
}

#[test]
fn the_last_edge_of_a_fresh_table_widens_the_last_column_and_the_table() {
    let (mut editor, mut layout, id) = table_editor(2, 3, &[], WIDTH);
    let mut edit = EditState::new();
    let before = widths(&mut layout, &id);
    assert_eq!(before, vec![100.0, 100.0, 100.0]);
    drag_checking(&mut edit, &mut layout, &id, 2, &[80.0]);
    assert!(edit.end_resize(&mut editor, &mut layout).unwrap());
    assert_eq!(widths(&mut layout, &id), vec![100.0, 100.0, 180.0]);
    assert_eq!(
        layout.table_box(&id).expect("a box").width(),
        380.0,
        "the table is wider than the reading column, and says so"
    );
}

#[test]
fn a_drag_stops_at_the_minimum_without_jumping() {
    let (mut editor, mut layout, id) = table_editor(1, 3, &[], WIDTH);
    let mut edit = EditState::new();
    drag_checking(
        &mut edit,
        &mut layout,
        &id,
        0,
        &[-50.0, -75.0, -90.0, -500.0],
    );
    assert!(edit.end_resize(&mut editor, &mut layout).unwrap());
    assert_eq!(
        widths(&mut layout, &id),
        vec![MIN_COLUMN_WIDTH, 100.0, 100.0]
    );
    assert_eq!(
        stored_widths(&editor, &id)[0],
        Some(MIN_COLUMN_WIDTH as i64),
        "the minimum is what is written"
    );
    drag_checking(&mut edit, &mut layout, &id, 0, &[-400.0, -20.0, 75.0]);
    assert!(edit.end_resize(&mut editor, &mut layout).unwrap());
    assert_eq!(widths(&mut layout, &id), vec![100.0, 100.0, 100.0]);
}

#[test]
fn the_first_resize_of_a_fresh_table_is_one_undo_entry_that_restores_it() {
    let (mut editor, mut layout, id) = table_editor(2, 3, &[], WIDTH);
    let mut edit = EditState::new();
    let fresh = widths(&mut layout, &id);
    let depth = editor.document().undo_depth();
    drag_checking(&mut edit, &mut layout, &id, 2, &[60.0]);
    assert!(edit.end_resize(&mut editor, &mut layout).unwrap());
    assert_eq!(
        stored_widths(&editor, &id),
        vec![Some(100), Some(100), Some(160)]
    );
    assert_eq!(editor.document().undo_depth(), depth + 1);
    editor.execute(Command::Undo).unwrap();
    layout.sync(editor.document());
    assert_eq!(stored_widths(&editor, &id), vec![None, None, None]);
    assert_eq!(widths(&mut layout, &id), fresh);
    assert_eq!(editor.document().undo_depth(), depth);
}

#[test]
fn a_release_after_the_columns_changed_under_the_drag_writes_nothing() {
    let (mut editor, mut layout, id) = table_editor(2, 3, &[], WIDTH);
    let mut edit = EditState::new();
    drag_checking(&mut edit, &mut layout, &id, 1, &[30.0]);
    let doc = editor.document_mut();
    let last = doc.table(&id).unwrap().cols()[2].clone();
    doc.remove_column(&id, &last).unwrap();
    doc.insert_column(&id, 0).unwrap();
    layout.sync(editor.document());
    assert!(!edit.end_resize(&mut editor, &mut layout).unwrap());
    assert_eq!(stored_widths(&editor, &id), vec![None, None, None]);
}

#[test]
fn an_edge_that_runs_under_a_merged_cell_still_changes_only_its_column() {
    let (mut editor, mut layout, id) = table_editor(2, 3, &[], WIDTH);
    let (anchor, head) = {
        let map = editor.document().table(&id).unwrap();
        (
            map.cell_at(0, 0).unwrap().cell.clone(),
            map.cell_at(0, 1).unwrap().cell.clone(),
        )
    };
    editor
        .document_mut()
        .merge_cells(&id, &anchor, &head)
        .unwrap();
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);

    let merged = {
        let map = editor.document().table(&id).unwrap();
        map.cell_at(0, 0).unwrap().clone()
    };
    let before = layout
        .table_box(&id)
        .and_then(|t| t.cell_bounds(&merged))
        .expect("the merged cell has a box");
    let mut edit = EditState::new();
    let previewed = drag_checking(&mut edit, &mut layout, &id, 0, &[50.0]);
    assert!(edit.end_resize(&mut editor, &mut layout).unwrap());
    assert_eq!(widths(&mut layout, &id), previewed);
    let after = layout
        .table_box(&id)
        .and_then(|t| t.cell_bounds(&merged))
        .expect("the merged cell has a box");
    assert_eq!(after.width, before.width + 50.0);
    assert_eq!(after.x, before.x);
}

#[test]
fn the_last_edge_is_a_handle_to_hover_as_much_as_any_other() {
    let (_editor, mut layout, id) = table_editor(1, 3, &[], WIDTH);
    let mut edit = EditState::new();
    let y = table_top(&mut layout, &id);
    for col in 0..3 {
        let x = edge_x(&mut layout, &id, col);
        edit.hover(&mut layout, x - 1000.0, y);
        assert!(edit.hover(&mut layout, x, y), "column {col}'s edge");
        assert!(edit.hovering_column_edge(), "column {col}'s edge");
        assert_eq!(edit.hovered_column_edge().map(|e| e.1), Some(col));
    }
    let left = layout.table_box(&id).expect("a box").x;
    edit.hover(&mut layout, left, y);
    assert!(!edit.hovering_column_edge());
}

#[test]
fn a_grid_that_shrinks_under_a_resize_drag_does_not_panic() {
    let (mut editor, mut layout, id) = table_editor(2, 3, &[], WIDTH);
    let mut edit = EditState::new();
    let y = table_top(&mut layout, &id);
    let x = edge_x(&mut layout, &id, 2);
    assert!(edit.begin_resize(&mut layout, x, y));
    edit.resize_to(&mut layout, WIDTH + 40.0);
    let cols: Vec<String> = editor.document().table(&id).unwrap().cols().to_vec();
    editor.document_mut().remove_column(&id, &cols[2]).unwrap();
    editor.document_mut().remove_column(&id, &cols[1]).unwrap();
    editor.document_mut().take_changes();
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    let _ = layout.total_height();
    let _ = edit.end_resize(&mut editor, &mut layout).unwrap();
    let _ = layout.total_height();
}

#[test]
fn a_resize_during_a_cell_selection_keeps_the_rectangle() {
    let (mut editor, mut layout, id) = table_editor(2, 3, &[], WIDTH);
    let mut edit = EditState::new();
    let center = |layout: &mut DocumentLayout, col: usize| {
        let slot = layout
            .table_box(&id)
            .and_then(|t| t.slot_bounds(0, col))
            .expect("a slot");
        (slot.x + slot.width * 0.5, slot.y + slot.height * 0.5)
    };
    let a = center(&mut layout, 0);
    let b = center(&mut layout, 1);
    edit.click(&mut editor, &mut layout, &SHAPER, a, 1, false)
        .unwrap();
    edit.drag_to(&mut editor, &mut layout, &SHAPER, b.0, b.1)
        .unwrap();
    edit.end_drag();
    assert!(matches!(editor.selection(), Selection::Cells(_)));

    let y = table_top(&mut layout, &id);
    let x = edge_x(&mut layout, &id, 0);
    edit.begin_resize(&mut layout, x, y);
    edit.resize_to(&mut layout, 130.0);
    edit.end_resize(&mut editor, &mut layout).unwrap();
    assert!(
        matches!(editor.selection(), Selection::Cells(_)),
        "a resize dropped the cell selection"
    );
}

#[test]
fn the_rule_holds_over_a_sweep_of_tables_edges_and_deltas() {
    let mut seed: u64 = 0x5eed_1234_9abc_def0;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for case in 0..200u32 {
        let cols = 1 + (next() % 6) as usize;
        let mut stored: Vec<(usize, i64)> = Vec::new();
        for col in 0..cols {
            if next() % 2 == 0 {
                stored.push((col, 30 + (next() % 200) as i64));
            }
        }
        let available = 200.0 + (next() % 400) as f32;
        let col = (next() % cols as u64) as usize;
        let deltas: Vec<f32> = (0..4)
            .map(|_| (next() % 400) as f32 - 200.0)
            .collect::<Vec<_>>();
        let (mut editor, mut layout, id) = table_editor(2, cols, &stored, available);
        let mut edit = EditState::new();
        let previewed = drag_checking(&mut edit, &mut layout, &id, col, &deltas);
        let wrote = edit.end_resize(&mut editor, &mut layout).unwrap();
        assert_eq!(
            widths(&mut layout, &id),
            previewed,
            "case {case}: cols {cols}, stored {stored:?}, available {available}, \
             edge {col}, deltas {deltas:?}, wrote {wrote}"
        );
    }
}

fn table_host() -> (TestHost, TableId, (f32, f32)) {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.draw();
    let table = host.layout.table_box(&id).expect("a box").clone();
    (host, id, (table.col_x[1], table.y + 5.0))
}

fn first_width(host: &TestHost, id: &TableId) -> Option<i64> {
    stored_widths(&host.editor, id)[0]
}

#[test]
fn a_press_on_a_column_edge_takes_the_whole_drag_and_writes_the_width_on_release() {
    let (mut host, id, edge) = table_host();
    assert!(host.hover(edge).response.redraw);
    let pressed = host.pointer(PointerInput::down(edge));
    assert!(pressed.response.consumed && pressed.response.redraw);
    assert!(host.edit_state().is_resizing());
    assert!(host.editor.selection().is_collapsed(), "no selection drag");

    let far = host.pointer(PointerInput::moved((edge.0 - 40.0, 10_000.0), true));
    assert!(far.response.redraw);
    assert!(host.autoscroll().is_none(), "a resize scrolls nothing");
    assert_eq!(first_width(&host, &id), None, "nothing until the release");

    host.pointer(PointerInput::up((edge.0 - 40.0, edge.1)));
    assert!(!host.edit_state().is_resizing());
    assert!(first_width(&host, &id).is_some());
}

#[test]
fn a_column_resize_never_starts_read_only_and_ends_when_the_view_stops_taking_edits() {
    let (mut host, _, edge) = table_host();
    host.editor.set_access(Access::ReadOnly).unwrap();
    host.pointer(PointerInput::down(edge));
    assert!(!host.edit_state().is_resizing());

    for hand_over in [true, false] {
        let (mut host, id, edge) = table_host();
        host.hover(edge);
        host.pointer(PointerInput::down(edge));
        assert!(host.edit_state().is_resizing());
        if hand_over {
            host.set_input_owner(InputOwner::Extensions);
            assert!(!host.edit_state().is_resizing(), "the hand-over ended it");
        } else {
            host.editor.set_access(Access::ReadOnly).unwrap();
        }
        host.pointer(PointerInput::moved((edge.0 - 40.0, edge.1), true));
        host.pointer(PointerInput::up((edge.0 - 40.0, edge.1)));
        assert_eq!(first_width(&host, &id), None, "hand-over: {hand_over}");
    }
}

struct AsksForFocus;

impl Extension for AsksForFocus {
    fn mouse_down(&mut self, _event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        host.request_focus();
        host.request_animation_frame();
        Handled::Pass
    }
}

#[test]
fn a_press_on_a_column_edge_keeps_what_an_extension_asked_for() {
    let (mut host, _, edge) = table_host();
    host.add_feature(Feature::new("probe").extension(|| AsksForFocus))
        .unwrap();
    let on_edge = host.pointer(PointerInput::down(edge));
    assert!(host.edit_state().is_resizing());
    assert!(
        on_edge.response.focus && on_edge.response.animate,
        "{:?}",
        on_edge.response
    );
}

struct Opinionated(Option<CursorIcon>);

impl Extension for Opinionated {
    fn cursor(&self, _input: InputOwner) -> Option<CursorIcon> {
        self.0
    }
}

#[test]
fn the_cursor_is_the_input_owners_default_the_resize_over_an_edge_and_an_extensions_first() {
    let (mut host, _, edge) = table_host();
    assert_eq!(host.cursor(), CursorIcon::IBeam);
    host.hover(edge);
    assert_eq!(host.cursor(), CursorIcon::ResizeLeftRight);
    host.editor.set_access(Access::ReadOnly).unwrap();
    host.hover(edge);
    assert_eq!(
        host.cursor(),
        CursorIcon::IBeam,
        "read-only resizes nothing"
    );
    host.editor.set_access(Access::Writable).unwrap();
    host.hover(edge);
    host.set_input_owner(InputOwner::Extensions);
    assert_eq!(host.cursor(), CursorIcon::Arrow);
    host.set_input_owner(InputOwner::View);

    host.hover(edge);
    host.pointer(PointerInput::down(edge));
    host.pointer(PointerInput::moved((edge.0 - 40.0, edge.1), true));
    assert_eq!(host.cursor(), CursorIcon::ResizeLeftRight, "mid-drag");

    for (name, opinion, cursor) in [
        ("none", None, CursorIcon::ResizeLeftRight),
        (
            "hand",
            Some(CursorIcon::PointingHand),
            CursorIcon::PointingHand,
        ),
        (
            "cross",
            Some(CursorIcon::Crosshair),
            CursorIcon::PointingHand,
        ),
    ] {
        host.add_feature(Feature::new(name).extension(move || Opinionated(opinion)))
            .unwrap();
        assert_eq!(host.cursor(), cursor, "after adding {name}");
    }
}
