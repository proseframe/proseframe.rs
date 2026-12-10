use crate::engine::common::editors::{document_of, every_block, valid};
use proseframe::engine::{Boundary, Command, Editor, NodeRef, Outcome, Rejection, Selection};
use proseframe::model::{Block, Schema, builtin};

fn editor(blocks: &[(Block, &str)]) -> Editor {
    let schema = Schema::builtin();
    Editor::with_document(document_of(schema.clone(), blocks), every_block(&schema))
}

fn p() -> Block {
    Block::new(builtin::PARAGRAPH)
}

fn item() -> Block {
    Block::new(builtin::BULLET_ITEM)
}

fn quoted() -> Block {
    Block::new(builtin::PARAGRAPH).with_parents([builtin::BLOCKQUOTE])
}

fn nested() -> Block {
    Block::new(builtin::PARAGRAPH).with_parents([builtin::BULLET_ITEM])
}

fn texts(ed: &Editor) -> Vec<String> {
    (0..ed.document().block_count())
        .map(|i| ed.document().block_text(i).unwrap())
        .collect()
}

fn kinds(ed: &Editor) -> Vec<(String, Vec<String>)> {
    (0..ed.document().block_count())
        .map(|i| {
            let block = ed.document().block(i).unwrap().block;
            (block.type_name, block.parents)
        })
        .collect()
}

fn block(ed: &Editor, index: usize) -> NodeRef {
    NodeRef::block(ed.document().block(index).unwrap().range.start)
}

fn applied(outcome: Outcome) {
    match outcome {
        Outcome::Applied(_) => {}
        other => panic!("not applied: {other:?}"),
    }
}

fn rejected(outcome: Outcome) -> Rejection {
    match outcome {
        Outcome::Rejected(r) => r,
        other => panic!("not rejected: {other:?}"),
    }
}

fn move_nodes(ed: &mut Editor, nodes: Vec<NodeRef>, to: Boundary) -> Outcome {
    ed.execute(Command::MoveNodes { nodes, to }).unwrap()
}

#[test]
fn an_item_moves_with_what_is_nested_under_it() {
    let mut ed = editor(&[
        (item(), "a"),
        (nested(), "a, nested"),
        (item(), "b"),
        (p(), "pp"),
    ]);
    let a = block(&ed, 0);
    applied(move_nodes(&mut ed, vec![a], Boundary::new(4, 0)));
    assert_eq!(texts(&ed), ["b", "pp", "a", "a, nested"]);
    assert_eq!(kinds(&ed)[2].0, builtin::BULLET_ITEM);
    assert_eq!(kinds(&ed)[3].1, vec![builtin::BULLET_ITEM.to_owned()]);
    valid(&ed);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(texts(&ed), ["a", "a, nested", "b", "pp"]);
}

#[test]
fn an_item_moved_between_two_items_joins_their_list_and_a_paragraph_splits_it() {
    let mut ed = editor(&[(item(), "a"), (item(), "b"), (item(), "c"), (p(), "pp")]);
    let c = block(&ed, 2);
    applied(move_nodes(&mut ed, vec![c], Boundary::new(1, 1)));
    assert_eq!(texts(&ed), ["a", "c", "b", "pp"]);
    assert!(
        kinds(&ed)[..3]
            .iter()
            .all(|(t, _)| t == builtin::BULLET_ITEM)
    );
    valid(&ed);
    let pp = block(&ed, 3);
    applied(move_nodes(&mut ed, vec![pp], Boundary::new(1, 1)));
    assert_eq!(texts(&ed), ["a", "pp", "c", "b"]);
    assert_eq!(kinds(&ed)[1], (builtin::PARAGRAPH.to_owned(), Vec::new()));
    valid(&ed);
}

#[test]
fn a_run_of_siblings_moves_as_one_undo_step_and_stays_selected() {
    let mut ed = editor(&[(p(), "one"), (p(), "two"), (p(), "three"), (p(), "four")]);
    let run = vec![block(&ed, 0), block(&ed, 1)];
    applied(move_nodes(&mut ed, run, Boundary::new(4, 0)));
    assert_eq!(texts(&ed), ["three", "four", "one", "two"]);
    let doc = ed.document();
    let (from, to) = (
        doc.block(2).unwrap().text_range().start,
        doc.block(3).unwrap().text_range().end,
    );
    assert_eq!(ed.selection().from(), from);
    assert_eq!(ed.selection().to(), to);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(texts(&ed), ["one", "two", "three", "four"]);
    ed.execute(Command::Redo).unwrap();
    assert_eq!(texts(&ed), ["three", "four", "one", "two"]);
}

#[test]
fn a_run_with_a_list_in_it_moves_whole() {
    let mut ed = editor(&[(p(), "pp"), (item(), "a"), (item(), "b"), (p(), "qq")]);
    let run = ed.nodes_covering(0, 2);
    assert_eq!(run.len(), 3, "the paragraph and the list's two items");
    applied(move_nodes(&mut ed, run, Boundary::new(4, 0)));
    assert_eq!(texts(&ed), ["qq", "pp", "a", "b"]);
    valid(&ed);
}

#[test]
fn what_is_not_a_run_or_goes_into_itself_is_refused() {
    let mut ed = editor(&[(p(), "one"), (p(), "two"), (p(), "three"), (quoted(), "q")]);
    let gapped = vec![block(&ed, 0), block(&ed, 2)];
    assert_eq!(
        rejected(move_nodes(&mut ed, gapped, Boundary::new(4, 0))),
        Rejection::CannotMove
    );
    let mixed = vec![block(&ed, 2), block(&ed, 3)];
    assert_eq!(
        rejected(move_nodes(&mut ed, mixed, Boundary::new(0, 0))),
        Rejection::CannotMove
    );
    let run = vec![block(&ed, 0), block(&ed, 1), block(&ed, 2)];
    assert_eq!(
        rejected(move_nodes(&mut ed, run, Boundary::new(1, 0))),
        Rejection::CannotMove
    );
    assert_eq!(
        rejected(move_nodes(&mut ed, Vec::new(), Boundary::new(1, 0))),
        Rejection::CannotMove
    );
    assert_eq!(texts(&ed), ["one", "two", "three", "q"]);
}

#[test]
fn the_run_a_selection_covers_is_its_blocks_at_their_deepest_shared_parent() {
    let ed = editor(&[
        (p(), "pp"),
        (quoted(), "q1"),
        (quoted(), "q2"),
        (item(), "a"),
        (nested(), "a, nested"),
        (item(), "b"),
        (p(), "zz"),
    ]);
    let quote = NodeRef {
        pos: ed.document().block(1).unwrap().range.start,
        level: Some(0),
    };
    assert_eq!(ed.nodes_covering(1, 1), vec![block(&ed, 1)]);
    assert_eq!(ed.nodes_covering(1, 2), vec![quote]);
    assert_eq!(ed.nodes_covering(0, 2), vec![block(&ed, 0), quote]);
    assert_eq!(ed.nodes_covering(3, 3), vec![block(&ed, 3)]);
    assert_eq!(ed.nodes_covering(4, 4), vec![block(&ed, 4)]);
    assert_eq!(
        ed.nodes_covering(4, 6),
        vec![block(&ed, 3), block(&ed, 5), block(&ed, 6)]
    );
}

#[test]
fn the_selected_nodes_follow_the_selection() {
    let mut ed = editor(&[(p(), "one"), (p(), "two"), (p(), "three")]);
    let doc = ed.document();
    let (start, mid, end) = (
        doc.block(0).unwrap().text_range().start + 1,
        doc.block(1).unwrap().text_range().start + 1,
        doc.block(2).unwrap().text_range().start,
    );
    ed.execute(Command::MoveTo {
        pos: mid,
        extend: false,
    })
    .unwrap();
    assert_eq!(ed.selected_nodes(), vec![block(&ed, 1)]);
    ed.set_selection(Selection::new(start, mid)).unwrap();
    assert_eq!(ed.selected_nodes(), vec![block(&ed, 0), block(&ed, 1)]);
    ed.set_selection(Selection::new(start, end)).unwrap();
    assert_eq!(ed.selected_nodes(), vec![block(&ed, 0), block(&ed, 1)]);
}

#[test]
fn a_keyboard_step_passes_a_sibling_whole_and_leaves_a_parent_at_its_edge() {
    let mut ed = editor(&[(p(), "pp"), (quoted(), "q1"), (quoted(), "q2"), (p(), "zz")]);
    assert_eq!(ed.step_place(&[block(&ed, 0)], true), None);
    assert_eq!(
        ed.step_place(&[block(&ed, 0)], false),
        Some(Boundary::new(3, 0))
    );
    let to = ed.step_place(&[block(&ed, 1)], true).unwrap();
    let node = block(&ed, 1);
    applied(move_nodes(&mut ed, vec![node], to));
    assert_eq!(texts(&ed), ["pp", "q1", "q2", "zz"]);
    assert_eq!(kinds(&ed)[1].1, Vec::<String>::new());
    assert_eq!(kinds(&ed)[2].1, vec![builtin::BLOCKQUOTE.to_owned()]);
    let to = ed.step_place(&[block(&ed, 3)], true).unwrap();
    let node = block(&ed, 3);
    applied(move_nodes(&mut ed, vec![node], to));
    assert_eq!(texts(&ed), ["pp", "q1", "zz", "q2"]);
    let run = ed.nodes_covering(3, 3);
    assert_eq!(
        run,
        vec![NodeRef {
            pos: ed.document().block(3).unwrap().range.start,
            level: Some(0),
        }]
    );
    assert_eq!(ed.step_place(&run, false), None);
    assert_eq!(ed.step_place(&run, true), Some(Boundary::new(2, 0)));
    valid(&ed);
}

#[test]
fn a_keyboard_step_moves_an_item_among_its_list_and_out_past_the_list() {
    let mut ed = editor(&[(p(), "pp"), (item(), "a"), (item(), "b"), (p(), "zz")]);
    let to = ed.step_place(&[block(&ed, 2)], true).unwrap();
    let node = block(&ed, 2);
    applied(move_nodes(&mut ed, vec![node], to));
    assert_eq!(texts(&ed), ["pp", "b", "a", "zz"]);
    assert_eq!(kinds(&ed)[1].0, builtin::BULLET_ITEM);
    let to = ed.step_place(&[block(&ed, 1)], true).unwrap();
    let node = block(&ed, 1);
    applied(move_nodes(&mut ed, vec![node], to));
    assert_eq!(texts(&ed), ["b", "pp", "a", "zz"]);
    let to = ed.step_place(&[block(&ed, 2)], false).unwrap();
    let node = block(&ed, 2);
    applied(move_nodes(&mut ed, vec![node], to));
    assert_eq!(texts(&ed), ["b", "pp", "zz", "a"]);
    valid(&ed);
}

#[test]
fn a_nested_block_steps_out_of_its_item_and_undo_puts_it_back_inside() {
    let mut ed = editor(&[(item(), "a"), (nested(), "a, nested"), (item(), "b")]);
    let before = kinds(&ed);
    let to = ed.step_place(&[block(&ed, 1)], true).unwrap();
    let node = block(&ed, 1);
    applied(move_nodes(&mut ed, vec![node], to));
    assert_eq!(texts(&ed), ["a, nested", "a", "b"]);
    assert_eq!(kinds(&ed)[0], (builtin::PARAGRAPH.to_owned(), Vec::new()));
    valid(&ed);
    let moved = kinds(&ed);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(texts(&ed), ["a", "a, nested", "b"]);
    assert_eq!(kinds(&ed), before);
    valid(&ed);
    ed.execute(Command::Redo).unwrap();
    assert_eq!(texts(&ed), ["a, nested", "a", "b"]);
    assert_eq!(kinds(&ed), moved);
    valid(&ed);
}

#[test]
fn a_keyboard_step_passes_a_list_one_item_at_a_time() {
    let mut ed = editor(&[
        (p(), "pp"),
        (item(), "a"),
        (nested(), "a, nested"),
        (item(), "b"),
        (p(), "zz"),
    ]);
    let to = ed.step_place(&[block(&ed, 0)], false).unwrap();
    assert_eq!(to, Boundary::new(3, 1));
    let node = block(&ed, 0);
    applied(move_nodes(&mut ed, vec![node], to));
    assert_eq!(texts(&ed), ["a", "a, nested", "pp", "b", "zz"]);
    let to = ed.step_place(&[block(&ed, 2)], false).unwrap();
    let node = block(&ed, 2);
    applied(move_nodes(&mut ed, vec![node], to));
    assert_eq!(texts(&ed), ["a", "a, nested", "b", "pp", "zz"]);
    let to = ed.step_place(&[block(&ed, 3)], true).unwrap();
    let node = block(&ed, 3);
    applied(move_nodes(&mut ed, vec![node], to));
    assert_eq!(texts(&ed), ["a", "a, nested", "pp", "b", "zz"]);
    valid(&ed);
}

#[test]
fn a_move_that_would_split_a_table_a_merge_left_in_two_containers_is_refused() {
    use crate::harness::*;
    if !proseframe::model::testing::skip_unless_merge() {
        return;
    }
    let start = doc!(
        p!("<a>before"),
        table!(tr!(td!(p!("a")), td!(p!("b<b>")))),
        p!("after")
    );
    let mut ed = editor_for(&start);
    let fork = ed.document_mut().fork().unwrap();
    let mut teammate = Editor::with_document(fork, every_block(&Schema::builtin()));
    applied(
        ed.execute(Command::ToggleList(builtin::BULLET_ITEM.into()))
            .unwrap(),
    );
    let in_a_cell = teammate.document().block(1).unwrap().range.start + 1;
    teammate
        .execute(Command::MoveTo {
            pos: in_a_cell,
            extend: false,
        })
        .unwrap();
    applied(teammate.execute(Command::AddRowAfter).unwrap());
    ed.merge(teammate.document_mut()).unwrap();
    let table = |parents: &[&str]| {
        let parents = parents.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
        (builtin::PARAGRAPH.to_owned(), parents)
    };
    let in_the_item = table(&[builtin::BULLET_ITEM, builtin::TABLE]);
    let merged = kinds(&ed);
    assert_eq!(
        merged[1..5],
        [
            in_the_item.clone(),
            in_the_item,
            table(&[builtin::TABLE]),
            table(&[builtin::TABLE])
        ],
        "my rows stand in the item and the teammate's row at the document's level"
    );
    valid(&ed);
    let before = render(ed.document(), None);

    let part = |ed: &Editor, index: usize| ed.nodes_covering(index, index);
    let cases = [
        ("a paragraph to between the parts", vec![block(&ed, 5)], 3),
        ("the part in the item to the end", part(&ed, 1), 6),
        ("the part outside the item to the start", part(&ed, 3), 0),
        ("the part outside the item to the end", part(&ed, 4), 6),
    ];
    assert!(ed.boundaries_at(3).is_empty(), "no place between the parts");
    for (name, nodes, index) in cases {
        let to = Boundary::new(index, 0);
        assert!(!ed.can_move(&nodes, to), "{name}");
        assert_eq!(
            rejected(move_nodes(&mut ed, nodes, to)),
            Rejection::CannotMove,
            "{name}"
        );
        assert_eq!(render(ed.document(), None), before, "{name}");
        valid(&ed);
    }
}
