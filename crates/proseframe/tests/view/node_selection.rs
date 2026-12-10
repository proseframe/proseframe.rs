use crate::view::view_rig;

use proseframe::adapter::front_end::paint;
use proseframe::adapter::front_end::paint::Step;
use proseframe::engine::{Editor, Selection};
use proseframe::extension::PointerInput;
use proseframe::model::{Block, Document, MarkSpec, Payload, Schema, builtin, testing};
use proseframe::view::Rect;
use proseframe::view::test_host::TestHost;
use proseframe::view::theme::Theme;
use view_rig::host_over;

fn with_inline_atom(text: &str) -> Document {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, text).unwrap();
    let spots: Vec<usize> = text
        .chars()
        .enumerate()
        .filter(|(_, ch)| *ch == '~')
        .map(|(i, _)| 1 + i)
        .collect();
    for pos in spots.into_iter().rev() {
        doc.delete(pos..pos + 1).unwrap();
        doc.insert_atom(pos, "mention", &Payload::new().with("text", "who"))
            .unwrap();
    }
    doc.take_changes();
    doc
}

fn around_block_atom(kind: Block) -> Document {
    let mut doc = testing::fresh();
    doc.insert(1, "ab").unwrap();
    let end = doc.len();
    doc.split_block(end, kind).unwrap();
    let end = doc.len();
    doc.split_block(end, Block::new(builtin::PARAGRAPH))
        .unwrap();
    let end = doc.len();
    doc.insert(end, "cd").unwrap();
    doc.take_changes();
    doc
}

fn image_block() -> Block {
    Block::new(builtin::IMAGE)
        .with_attr("src", "cat.png")
        .with_attr("alt", "a placeholder image")
        .with_attr("height", 120_i64)
}

fn rule_block() -> Block {
    Block::new(builtin::HORIZONTAL_RULE)
}

fn with_table() -> (Document, proseframe::model::TableId) {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    for (row, col, text) in [(0, 0, "a"), (0, 1, "b"), (1, 0, "c"), (1, 1, "d")] {
        let index = doc
            .table(&id)
            .unwrap()
            .cell_at(row, col)
            .unwrap()
            .first_block()
            .unwrap();
        let at = doc.block(index).unwrap().range.start + 1;
        doc.insert(at, text).unwrap();
    }
    doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
        .unwrap();
    let end = doc.len();
    doc.insert(end, "after").unwrap();
    doc.take_changes();
    (doc, id)
}

fn selection_quads(steps: &[Step]) -> Vec<Rect> {
    let selection = Theme::light().selection;
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Quad(q) if q.fill == selection => Some(q.rect),
            _ => None,
        })
        .collect()
}

fn contains(outer: Rect, inner: Rect) -> bool {
    outer.x <= inner.x + 0.01
        && outer.y <= inner.y + 0.01
        && outer.right() >= inner.right() - 0.01
        && outer.bottom() >= inner.bottom() - 0.01
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

fn first_atom_cell(prepared: &proseframe::extension::frame::Prepared) -> Rect {
    let (_, (bx, by), layout) = prepared
        .blocks
        .iter()
        .find(|(i, _, _)| *i == 0)
        .expect("block 0 is exposed");
    let atom = layout.atoms.first().expect("an atom");
    paint::atom_cell(layout, atom.offset, *bx, *by).expect("the atom is on a row")
}

fn selected_block_node(editor: &Editor) -> bool {
    matches!(editor.selection(), Selection::Node { pos, .. } if editor.document().is_block(pos))
}

fn selected_inline_node(editor: &Editor) -> bool {
    matches!(editor.selection(), Selection::Node { pos, .. } if !editor.document().is_block(pos))
}

fn texts(editor: &Editor) -> Vec<String> {
    (0..editor.document().block_count())
        .map(|i| editor.document().block_text(i).unwrap_or_default())
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Onto {
    Arrow,
    Click,
}

#[test]
fn a_leaf_reached_by_an_arrow_or_a_click_reads_as_selected_with_no_caret() {
    type Leaf = (&'static str, fn() -> Document);
    let leaves: [Leaf; 3] = [
        ("an inline atom", || with_inline_atom("ab~cd")),
        ("an image block", || around_block_atom(image_block())),
        ("a rule", || around_block_atom(rule_block())),
    ];
    let mut wrong = Vec::new();
    for (leaf, document) in leaves {
        let inline = leaf == "an inline atom";
        for onto in [Onto::Arrow, Onto::Click] {
            let what = format!("{leaf} by {onto:?}");
            let mut host = host_over(document());
            let first = host.prepare();
            let (node, bounds) = if inline {
                (3, first_atom_cell(&first))
            } else {
                let block = host.editor.document().block(1).unwrap().range.start;
                (block, host.layout.block_bounds(1))
            };
            let check = |wrong: &mut Vec<String>, host: &mut TestHost, when: &str| {
                let prepared = host.prepare();
                if let Some(caret) = prepared.decorations.caret {
                    wrong.push(format!("{what}, {when}: drew a caret {caret:?}"));
                }
                let quads = selection_quads(&prepared.steps);
                if !quads.iter().any(|q| contains(*q, bounds)) {
                    wrong.push(format!(
                        "{what}, {when}: no selection fill over {bounds:?}; drew {quads:?}"
                    ));
                }
                if inline && prepared.decorations.selected_atoms != vec![(0, 2)] {
                    wrong.push(format!(
                        "{what}, {when}: the chip is not told it is selected: {:?}",
                        prepared.decorations.selected_atoms
                    ));
                }
            };
            match onto {
                Onto::Arrow => {
                    host.editor.set_selection(Selection::caret(3)).unwrap();
                    host.key("right");
                }
                Onto::Click => {
                    let at = center(bounds);
                    host.pointer(PointerInput::down(at));
                    check(&mut wrong, &mut host, "while pressed");
                    host.pointer(PointerInput::up(at));
                }
            }
            if host.editor.selection() != Selection::node(node) {
                wrong.push(format!(
                    "{what}: the selection is {:?}, not the node at {node}",
                    host.editor.selection()
                ));
            }
            check(&mut wrong, &mut host, "selected");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn typing_over_a_selected_inline_atom_replaces_it() {
    let mut host = host_over(with_inline_atom("ab~cd"));
    host.editor.set_selection(Selection::caret(3)).unwrap();
    host.key("right");
    let _ = host.prepare();
    let _ = host.prepare();
    assert!(selected_inline_node(&host.editor));
    assert!(host.type_text("x"));
    assert_eq!(texts(&host.editor), vec!["abxcd".to_owned()]);
    assert!(
        host.editor
            .document()
            .atoms()
            .iter()
            .all(|a| a.range.is_none()),
        "the sentinel is gone"
    );
    assert_eq!(host.editor.selection(), Selection::caret(4));
}

#[test]
fn a_drag_that_starts_on_an_atom_is_a_text_selection_not_a_click() {
    let mut host = host_over(with_inline_atom("ab~cd"));
    let cell = first_atom_cell(&host.prepare());
    let at = center(cell);
    host.pointer(PointerInput::down(at));
    let far = (cell.right() + 40.0, at.1);
    host.pointer(PointerInput::moved(far, true));
    host.pointer(PointerInput::up(far));
    assert!(
        !matches!(host.editor.selection(), Selection::Node { .. }),
        "a drag is not a click"
    );
    assert!(!host.editor.selection().is_collapsed());
}

#[test]
fn a_shift_press_on_an_atom_extends_the_text_selection() {
    let mut host = host_over(with_inline_atom("ab~cd"));
    host.editor.set_selection(Selection::caret(1)).unwrap();
    let cell = first_atom_cell(&host.prepare());
    let at = center(cell);
    let mut press = PointerInput::down(at);
    press.modifiers.shift = true;
    host.pointer(press);
    host.pointer(PointerInput::up(at));
    assert!(!matches!(host.editor.selection(), Selection::Node { .. }));
    assert_eq!(host.editor.selection().anchor(), 1);
    assert!(!host.editor.selection().is_collapsed());
}

#[test]
fn a_text_selection_over_an_inline_atom_reports_it_selected() {
    let mut host = host_over(with_inline_atom("ab~cd"));
    for ((anchor, head), selected) in [
        ((3, 3), false),
        ((3, 4), true),
        ((1, 3), false),
        ((1, 6), true),
    ] {
        host.editor
            .set_selection(Selection::new(anchor, head))
            .unwrap();
        let atoms = host.prepare().decorations.selected_atoms;
        let expected = if selected { vec![(0, 2)] } else { vec![] };
        assert_eq!(atoms, expected, "{anchor}..{head}");
    }
}

#[test]
fn typing_over_a_selected_image_block_replaces_it() {
    let mut host = host_over(around_block_atom(image_block()));
    host.editor.set_selection(Selection::caret(3)).unwrap();
    host.key("right");
    assert!(selected_block_node(&host.editor));
    assert!(host.type_text("x"));
    assert_eq!(
        texts(&host.editor),
        vec!["ab".to_owned(), "x".to_owned(), "cd".to_owned()]
    );
    assert_eq!(
        host.editor.document().block(1).unwrap().block.type_name,
        builtin::PARAGRAPH
    );
}

#[test]
fn clicking_a_paragraph_still_places_a_caret() {
    let mut host = host_over(around_block_atom(rule_block()));
    let bounds = host.layout.block_bounds(2);
    let at = (bounds.x + 10.0, bounds.y + 10.0);
    host.pointer(PointerInput::down(at));
    host.pointer(PointerInput::up(at));
    assert!(!matches!(host.editor.selection(), Selection::Node { .. }));
    let last = host.editor.document().block(2).unwrap();
    assert_eq!(
        host.editor.selection(),
        Selection::caret(last.range.start + 2)
    );
    let prepared = host.prepare();
    assert!(prepared.decorations.caret.is_some());
}

#[test]
fn a_cell_selection_made_by_shift_arrow_draws_no_caret() {
    let (doc, id) = with_table();
    let mut host = host_over(doc);
    let a = host
        .editor
        .document()
        .table(&id)
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .first_block()
        .unwrap();
    let end_of_a = host.editor.document().block(a).unwrap().range.end;
    host.editor
        .set_selection(Selection::caret(end_of_a))
        .unwrap();
    host.key("shift-right");
    assert!(
        host.editor.cell_selection().is_some(),
        "Shift-Right out of a cell selects cells; selection {:?}",
        host.editor.selection()
    );
    let prepared = host.prepare();
    assert!(
        prepared.decorations.cell_selection.is_some(),
        "the cells' hull is drawn"
    );
    assert!(
        prepared.decorations.caret.is_none(),
        "no caret inside a cell selection; drew {:?}",
        prepared.decorations.caret
    );
    assert!(
        !prepared.steps.iter().any(|s| matches!(s, Step::Caret(_))),
        "no caret step either"
    );
}

#[test]
fn a_cell_selection_made_by_dragging_draws_no_caret() {
    let (doc, id) = with_table();
    let mut host = host_over(doc);
    let block_of = |editor: &Editor, row, col| {
        editor
            .document()
            .table(&id)
            .unwrap()
            .cell_at(row, col)
            .unwrap()
            .first_block()
            .unwrap()
    };
    let a = center(host.layout.block_bounds(block_of(&host.editor, 0, 0)));
    let d = center(host.layout.block_bounds(block_of(&host.editor, 1, 1)));
    host.pointer(PointerInput::down(a));
    host.pointer(PointerInput::moved(d, true));
    assert!(host.editor.cell_selection().is_some());
    let prepared = host.prepare();
    assert!(prepared.decorations.cell_selection.is_some());
    assert!(
        prepared.decorations.caret.is_none(),
        "no caret inside a cell selection; drew {:?}",
        prepared.decorations.caret
    );
    host.pointer(PointerInput::up(d));
    let prepared = host.prepare();
    assert!(prepared.decorations.caret.is_none());
}

#[test]
fn backspace_after_a_table_selects_it_whole_with_no_caret() {
    let (doc, _) = with_table();
    let mut host = host_over(doc);
    let last = host.editor.document().block_count() - 1;
    let start = host.editor.document().block(last).unwrap().range.start + 1;
    host.editor.set_selection(Selection::caret(start)).unwrap();
    host.key("backspace");
    let cells = host
        .editor
        .cell_selection()
        .cloned()
        .expect("Backspace after a table with text selects the table");
    assert_ne!(cells.anchor, cells.head, "every cell, not one");
    let prepared = host.prepare();
    let hull = prepared
        .decorations
        .cell_selection
        .expect("the table's hull is drawn");
    let table = &prepared.decorations.tables[0];
    assert!(
        contains(hull, table.frame) || contains(table.frame, hull),
        "the hull is the whole table: hull {hull:?}, frame {:?}",
        table.frame
    );
    assert!(
        prepared.decorations.caret.is_none(),
        "no caret inside a selected table; drew {:?}",
        prepared.decorations.caret
    );
}

#[test]
fn escaping_a_cell_selection_brings_the_caret_back() {
    let (doc, id) = with_table();
    let mut host = host_over(doc);
    let a = host
        .editor
        .document()
        .table(&id)
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .first_block()
        .unwrap();
    let end_of_a = host.editor.document().block(a).unwrap().range.end;
    host.editor
        .set_selection(Selection::caret(end_of_a))
        .unwrap();
    host.key("shift-right");
    assert!(host.editor.cell_selection().is_some());
    host.key("escape");
    assert!(host.editor.cell_selection().is_none());
    let prepared = host.prepare();
    assert!(prepared.decorations.caret.is_some());
}

fn assert_frame_matches_kind(
    editor: &Editor,
    prepared: &proseframe::extension::frame::Prepared,
    what: &str,
) {
    let selection = editor.selection();
    if selection.is_collapsed() {
        assert!(
            prepared.decorations.caret.is_some(),
            "{what}: a caret for a collapsed text selection {selection:?}"
        );
        return;
    }
    assert!(
        prepared.decorations.caret.is_none(),
        "{what}: no caret for {selection:?}; drew {:?}",
        prepared.decorations.caret
    );
    if selected_block_node(editor) {
        let index = editor.document().block_at(selection.to() - 1).index;
        assert!(
            prepared.decorations.node_selection.is_some(),
            "{what}: the selected block atom (block {index}) has its box painted"
        );
    }
}

#[test]
fn every_frame_after_an_arrow_onto_an_atom_paints_the_kind() {
    for kind in [rule_block(), image_block()] {
        for (key, start) in [("right", 2), ("down", 2), ("left", 6), ("up", 6)] {
            let mut host = host_over(around_block_atom(kind.clone()));
            host.editor.set_selection(Selection::caret(start)).unwrap();
            let _ = host.prepare();
            let mut selected = false;
            for press in 0..3 {
                host.key(key);
                let prepared = host.prepare();
                assert_frame_matches_kind(
                    &host.editor,
                    &prepared,
                    &format!("{key} press {press} over {}", kind.type_name),
                );
                selected |= selected_block_node(&host.editor);
            }
            assert!(
                selected,
                "{key} reaches the {} at some press",
                kind.type_name
            );
        }
    }
}

#[test]
fn arrowing_onto_an_image_block_below_the_fold_reveals_and_paints_it() {
    let mut doc = testing::fresh();
    doc.insert(1, "first").unwrap();
    for _ in 0..12 {
        let end = doc.len();
        doc.split_block(end, Block::new(builtin::PARAGRAPH))
            .unwrap();
        let end = doc.len();
        doc.insert(end, "paragraph").unwrap();
    }
    let end = doc.len();
    doc.split_block(end, image_block()).unwrap();
    let end = doc.len();
    doc.split_block(end, Block::new(builtin::PARAGRAPH))
        .unwrap();
    let end = doc.len();
    doc.insert(end, "last").unwrap();
    doc.take_changes();
    let mut host = host_over(doc);
    let image = host.editor.document().block_count() - 2;
    let before = host.editor.document().block(image - 1).unwrap();
    host.size.1 = 120.0;
    host.editor
        .set_selection(Selection::caret(before.range.end))
        .unwrap();
    host.prepare();
    host.key("right");
    assert!(selected_block_node(&host.editor));
    let prepared = host.prepare();
    assert!(prepared.decorations.caret.is_none());
    assert!(
        prepared.blocks.iter().any(|(i, _, _)| *i == image),
        "the selected image is exposed after the key revealed it"
    );
    assert!(
        prepared.decorations.node_selection.is_some(),
        "the selected image's box is painted in the first frame after the key"
    );
}

#[test]
fn undo_after_replacing_a_selected_image_block_restores_a_painted_node_selection() {
    let mut host = host_over(around_block_atom(image_block()));
    host.editor.set_selection(Selection::caret(3)).unwrap();
    host.key("right");
    assert!(selected_block_node(&host.editor));
    assert!(host.type_text("x"));
    assert_eq!(
        host.editor.document().block(1).unwrap().block.type_name,
        builtin::PARAGRAPH
    );
    host.key("cmd-z");
    assert_eq!(
        host.editor.document().block(1).unwrap().block.type_name,
        builtin::IMAGE,
        "Undo brings the image back"
    );
    let prepared = host.prepare();
    assert!(
        prepared.decorations.caret.is_none(),
        "the restored selection is the node, not a caret; drew {:?}",
        prepared.decorations.caret
    );
    let bounds = host.layout.block_bounds(1);
    let quads = selection_quads(&prepared.steps);
    assert!(
        quads.iter().any(|q| contains(*q, bounds)),
        "the restored node selection is painted over the image {bounds:?}; drew {quads:?}"
    );
    assert!(host.type_text("y"));
    assert_eq!(
        texts(&host.editor),
        vec!["ab".to_owned(), "y".to_owned(), "cd".to_owned()]
    );
}

#[test]
fn undo_after_replacing_a_selected_inline_atom_restores_a_painted_node_selection() {
    let mut host = host_over(with_inline_atom("ab~cd"));
    host.editor.set_selection(Selection::caret(3)).unwrap();
    host.key("right");
    assert!(selected_inline_node(&host.editor));
    assert!(host.type_text("x"));
    host.key("cmd-z");
    assert!(
        host.editor
            .document()
            .atoms()
            .iter()
            .any(|a| a.range.is_some()),
        "Undo brings the atom back"
    );
    let prepared = host.prepare();
    assert!(prepared.decorations.caret.is_none());
    assert_eq!(prepared.decorations.selected_atoms, vec![(0, 2)]);
    let cell = first_atom_cell(&prepared);
    let quads = selection_quads(&prepared.steps);
    assert!(
        quads.iter().any(|q| contains(*q, cell)),
        "the restored node selection covers the atom's cell {cell:?}; drew {quads:?}"
    );
}

#[test]
fn dragging_off_an_image_block_and_back_then_releasing_leaves_no_caret_on_it() {
    let mut host = host_over(around_block_atom(image_block()));
    let bounds = host.layout.block_bounds(1);
    let image = host.editor.document().block(1).unwrap();
    let at = center(bounds);
    host.pointer(PointerInput::down(at));
    let after = host.layout.block_bounds(2);
    let into_after = (after.x + 10.0, after.y + 10.0);
    host.pointer(PointerInput::moved(into_after, true));
    let selection = host.editor.selection();
    assert!(
        !selection.is_collapsed()
            && selection.range().contains(image.range.start)
            && selection.range().contains(image.range.end - 1),
        "the drag is a selection that contains the image {:?}: {selection:?}",
        image.range
    );
    let prepared = host.prepare();
    assert!(prepared.decorations.caret.is_none());
    let quads = selection_quads(&prepared.steps);
    assert!(
        quads.iter().any(|q| contains(*q, bounds)),
        "the image reads as selected inside the drag {bounds:?}; drew {quads:?}"
    );
    for point in [at, (at.0 + 12.0, at.1 + 6.0)] {
        host.pointer(PointerInput::moved(point, true));
        let prepared = host.prepare();
        if let Some(caret) = prepared.decorations.caret {
            assert!(
                !contains(bounds, caret),
                "no caret inside the image {bounds:?} while dragging over it; drew {caret:?}"
            );
        }
    }
    host.pointer(PointerInput::up(at));
    let prepared = host.prepare();
    let selection = host.editor.selection();
    if let Some(caret) = prepared.decorations.caret {
        assert!(
            !contains(bounds, caret),
            "no caret inside the image {bounds:?} after the release; drew {caret:?}"
        );
        assert!(
            selection.is_collapsed()
                && !host
                    .editor
                    .document()
                    .block_at(selection.head() - 1)
                    .block
                    .type_name
                    .eq(builtin::IMAGE),
            "a caret stands in text, not in the atom: {selection:?}"
        );
    }
}
