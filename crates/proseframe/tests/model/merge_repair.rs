use crate::model::common;

use std::ops::Range;

use common::failing::FailingStore;
use common::{check_cache, show};
use proseframe::adapter::store::{At, Element, Entry, ObjectId, Store};
use proseframe::engine::{Command, Editor, Selection, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{Block, BlockType, Document, Schema, TableId, builtin};
use proseframe::store::testing::Replicas;
use proseframe::store::{Map, Scalar, Value};

const TRIALS: usize = 16;

const P: &str = builtin::PARAGRAPH;

fn blocks(doc: &Document) -> Vec<(String, String)> {
    doc.blocks()
        .map(|b| {
            (
                b.block.type_name,
                doc.block_text(b.index).unwrap_or_default(),
            )
        })
        .collect()
}

fn row(type_name: &str, text: &str) -> (String, String) {
    (type_name.to_owned(), text.to_owned())
}

fn first_and_second() -> Document {
    let mut doc = testing::fresh();
    doc.insert(1, "first").unwrap();
    doc.split_block(6, Block::new(P)).unwrap();
    doc.insert(7, "second").unwrap();
    testing::without_history(&mut doc)
}

fn written_by_another_app(doc: &mut Document, edit: impl FnOnce(&mut dyn Store)) -> Box<dyn Store> {
    let mut store = testing::load_store(&doc.save().unwrap()).unwrap();
    edit(store.as_mut());
    store.commit();
    store
}

fn heading_marker() -> Map {
    let mut attrs = Map::new();
    attrs.insert("level".into(), Value::Scalar(Scalar::Int(2)));
    let mut map = Map::new();
    map.insert("type".into(), Value::from(builtin::HEADING));
    map.insert("parents".into(), Value::List(Vec::new()));
    map.insert("attrs".into(), Value::Map(attrs));
    map
}

fn merges_and_saves() -> bool {
    testing::skip_unless_merge() && testing::skip_unless_persist()
}

#[test]
fn text_typed_in_a_first_block_a_peer_deleted_gets_a_paragraph_of_its_own() {
    if !merges_and_saves() {
        return;
    }
    let mut here = first_and_second();
    let peer = written_by_another_app(&mut here, |store| store.delete(0, 6).unwrap());
    let mut peer = Document::open(peer, Schema::builtin()).unwrap();
    assert_eq!(blocks(&peer), vec![row(P, "second")]);
    here.insert(3, "XX").unwrap();
    let depth = here.undo_depth();

    here.merge(&mut peer).unwrap();
    assert_eq!(
        blocks(&here),
        vec![row(P, "XX"), row(P, "second")],
        "{}",
        show(&here)
    );
    assert_eq!(here.validate(), vec![]);
    check_cache(&here);
    assert_eq!(here.undo_depth(), depth, "the repair is not on the history");

    peer.merge(&mut here).unwrap();
    assert_eq!(peer.spans(), here.spans());
    check_cache(&peer);

    assert!(here.undo().unwrap());
    assert_eq!(blocks(&here), vec![row(P, ""), row(P, "second")]);
    assert!(here.redo().unwrap());
    assert_eq!(blocks(&here), vec![row(P, "XX"), row(P, "second")]);
    assert_eq!(here.validate(), vec![]);
    check_cache(&here);
}

fn a_table_inserted_after_a_table_a_peer_added_a_row_to() -> (Document, Document) {
    let (base, id) = a_table_between_paragraphs();
    let (mut here, mut peer) = replicas(base);
    here.insert_table(4, 1, 1).unwrap();
    here.insert(5, "u").unwrap();
    peer.insert_row(&id, 1).unwrap();
    peer.insert(5, "r").unwrap();
    (here, peer)
}

#[test]
fn a_table_cut_between_its_rows_by_a_table_keeps_a_block_in_every_cell() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..TRIALS {
        let (mut here, mut peer) = a_table_inserted_after_a_table_a_peer_added_a_row_to();
        let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
        merge_both_ways(&mut here, &mut peer);
        let found = chains(&here);
        let apart = vec![
            chain(P, &[], "x"),
            in_cell("c"),
            in_cell("r"),
            in_cell("u"),
            chain(P, &[], "end"),
        ];
        let cut = vec![
            chain(P, &[], "x"),
            in_cell("c"),
            in_cell(""),
            in_cell("u"),
            chain(P, &[], "r"),
            chain(P, &[], "end"),
        ];
        assert!(found == apart || found == cut, "{found:?}");
        if found == cut {
            let (c, filled) = (here.block(1).unwrap().block, here.block(2).unwrap().block);
            assert_eq!(
                c.cell_table(),
                filled.cell_table(),
                "a cell of the first table"
            );
            assert_ne!(c.cell_row(), filled.cell_row(), "the new row's cell");
        }
        assert_eq!(here.tables().len(), 2);
        undo_and_redo_all(&mut here);
    }
}

#[test]
fn a_save_holding_text_before_the_first_marker_opens_and_the_open_writes_the_repair() {
    if !merges_and_saves() {
        return;
    }
    let mut here = first_and_second();
    let mut peer = written_by_another_app(&mut here, |store| store.delete(0, 6).unwrap());
    here.insert(3, "XX").unwrap();
    let mut relay = testing::load_store(&here.save().unwrap()).unwrap();
    relay.merge(peer.as_mut()).unwrap();
    let bytes = relay.save().unwrap();
    assert!(
        !matches!(relay.element_at(0), Some((Element::Block(_), _))),
        "the relay's merge holds text before every marker"
    );

    let mut opened = testing::reload(&bytes, Schema::builtin()).unwrap();
    assert_eq!(blocks(&opened), vec![row(P, "XX"), row(P, "second")]);
    assert_eq!(opened.validate(), vec![]);
    check_cache(&opened);
    assert!(!opened.can_undo(), "opening records nothing to undo");
    assert!(
        !opened.has_changes(),
        "an opened document has no changes to take"
    );

    let saved = testing::load_store(&opened.save().unwrap()).unwrap();
    assert!(matches!(saved.element_at(0), Some((Element::Block(_), _))));
}

#[test]
fn text_typed_while_a_peer_moved_the_first_marker_stays_in_a_block() {
    if !merges_and_saves() {
        return;
    }
    for _ in 0..TRIALS {
        let mut here = first_and_second();
        let peer = written_by_another_app(&mut here, |store| {
            store.insert_block(1, &heading_marker()).unwrap();
            store.delete(0, 1).unwrap();
        });
        let mut peer = Document::open(peer, Schema::builtin()).unwrap();
        here.insert(1, "TYPED").unwrap();
        here.merge(&mut peer).unwrap();
        peer.merge(&mut here).unwrap();
        assert_eq!(peer.spans(), here.spans());
        assert_eq!(here.validate(), vec![], "{}", show(&here));
        assert_eq!(here.text().matches("TYPED").count(), 1, "{}", show(&here));
        assert!(here.text().contains("first") && here.text().contains("second"));
        check_cache(&here);
        let reopened = testing::reload(&here.save().unwrap(), Schema::builtin()).unwrap();
        assert_eq!(reopened.spans(), here.spans());
    }
}

#[test]
fn text_typed_while_a_peer_deleted_every_marker_is_kept_in_a_paragraph() {
    if !merges_and_saves() {
        return;
    }
    let mut here = first_and_second();
    let len = here.len();
    let peer = written_by_another_app(&mut here, |store| store.delete(0, len).unwrap());
    let mut peer = Document::open(peer, Schema::builtin())
        .expect("an empty sequence opens as one empty paragraph");
    assert_eq!(blocks(&peer), vec![row(P, "")]);
    here.insert(9, "XX").unwrap();
    here.merge(&mut peer).unwrap();
    peer.merge(&mut here).unwrap();
    assert_eq!(here.spans(), peer.spans());
    assert_eq!(here.validate(), vec![]);
    assert_eq!(here.text().replace('\u{fffc}', ""), "XX", "{}", show(&here));
    check_cache(&here);
}

const UL: &str = builtin::BULLET_ITEM;
const HR: &str = builtin::HORIZONTAL_RULE;

type Chain = (String, String, String);

fn chains(doc: &Document) -> Vec<Chain> {
    doc.blocks()
        .map(|b| {
            (
                b.block.type_name,
                b.block.parents.join("/"),
                doc.block_text(b.index).unwrap_or_default(),
            )
        })
        .collect()
}

fn chain(type_name: &str, parents: &[&str], text: &str) -> Chain {
    (type_name.to_owned(), parents.join("/"), text.to_owned())
}

fn merge_both_ways(here: &mut Document, peer: &mut Document) {
    let (undo, redo) = (here.undo_depth(), here.redo_depth());
    here.merge(peer).unwrap();
    assert_eq!(here.validate(), vec![], "{}", show(here));
    check_cache(here);
    assert_eq!(
        (here.undo_depth(), here.redo_depth()),
        (undo, redo),
        "the repair is not on the history"
    );
    peer.merge(here).unwrap();
    assert_eq!(peer.spans(), here.spans(), "the replicas read the same");
    assert_eq!(peer.validate(), vec![]);
    check_cache(peer);
}

fn undo_and_redo_all(doc: &mut Document) {
    let end = doc.spans();
    let mut undone = 0;
    while doc.can_undo() {
        assert!(doc.undo().unwrap());
        undone += 1;
        assert_eq!(doc.validate(), vec![], "undo {undone}: {}", show(doc));
        check_cache(doc);
    }
    for k in 0..undone {
        assert!(doc.redo().unwrap());
        assert_eq!(doc.validate(), vec![], "redo {k}: {}", show(doc));
        check_cache(doc);
    }
    assert_eq!(doc.spans(), end, "redo comes back to where undo began");
}

fn replicas(mut base: Document) -> (Document, Document) {
    let mut here = testing::without_history(&mut base);
    let peer = here.fork().unwrap();
    (here, peer)
}

fn a_block_made_under_an_item_a_peer_unlisted() -> (Document, Document) {
    let mut base = testing::fresh();
    base.insert(1, "a").unwrap();
    base.set_block_type(0, Block::new(UL)).unwrap();
    base.split_block(2, Block::new(P).within(UL)).unwrap();
    base.insert(3, "x").unwrap();
    let (mut here, mut peer) = replicas(base);
    here.split_block(4, Block::new(P).within(UL)).unwrap();
    here.insert(5, "y").unwrap();
    peer.set_block_type(0, Block::new(P)).unwrap();
    (here, peer)
}

fn text_typed_into_a_block_a_peer_made_a_rule() -> (Document, Document) {
    let mut base = testing::fresh();
    base.insert(1, "ab").unwrap();
    base.split_block(3, Block::new(P)).unwrap();
    base.insert(4, "cd").unwrap();
    let (mut here, mut peer) = replicas(base);
    here.insert(5, "Z").unwrap();
    peer.delete(4..6).unwrap();
    peer.set_block_type(1, Block::new(HR)).unwrap();
    (here, peer)
}

fn a_table_between_paragraphs() -> (Document, TableId) {
    let mut base = testing::fresh();
    base.insert(1, "x").unwrap();
    base.split_block(2, Block::new(P)).unwrap();
    base.insert(3, "end").unwrap();
    let id = base.insert_table(2, 1, 1).unwrap();
    base.insert(3, "c").unwrap();
    (base, id)
}

fn its_cell(doc: &Document) -> Block {
    doc.block(1).unwrap().block
}

fn a_block_a_peer_put_in_a_cell_of_a_deleted_table() -> (Document, Document) {
    let (base, id) = a_table_between_paragraphs();
    let (mut here, mut peer) = replicas(base);
    here.remove_table(&id).unwrap();
    peer.split_block(4, its_cell(&peer)).unwrap();
    peer.insert(5, "Q").unwrap();
    (here, peer)
}

fn a_grid_between_paragraphs(rows: usize, cols: usize) -> (Document, TableId) {
    let mut base = testing::fresh();
    base.insert(1, "x").unwrap();
    base.split_block(2, Block::new(P)).unwrap();
    base.insert(3, "end").unwrap();
    let id = base.insert_table(2, rows, cols).unwrap();
    for (n, text) in ["a", "b", "c", "d", "e", "f"]
        .iter()
        .take(rows * cols)
        .enumerate()
    {
        let at = cell_end(&base, &id, n / cols, n % cols);
        base.insert(at, text).unwrap();
    }
    (base, id)
}

fn cell_end(doc: &Document, id: &TableId, row: usize, col: usize) -> usize {
    let index = doc.table(id).unwrap().cell_at(row, col).unwrap().blocks[0];
    doc.block(index).unwrap().range.end
}

fn cell_block(doc: &Document, id: &TableId, row: usize, col: usize) -> Block {
    let index = doc.table(id).unwrap().cell_at(row, col).unwrap().blocks[0];
    doc.block(index).unwrap().block
}

fn add_to_cell(doc: &mut Document, id: &TableId, row: usize, col: usize, text: &str) {
    let at = cell_end(doc, id, row, col);
    let cell = cell_block(doc, id, row, col);
    doc.split_block(at, cell).unwrap();
    doc.insert(at + 1, text).unwrap();
}

fn a_block_a_peer_put_in_a_column_here_removed() -> (Document, Document) {
    let (base, id) = a_grid_between_paragraphs(1, 2);
    let (mut here, mut peer) = replicas(base);
    let col = here.table(&id).unwrap().cols()[1].clone();
    here.remove_column(&id, &col).unwrap();
    add_to_cell(&mut peer, &id, 0, 1, "Q");
    (here, peer)
}

fn a_block_typed_after_a_table_a_peer_added_to() -> (Document, Document) {
    let (base, _) = a_table_between_paragraphs();
    let (mut here, mut peer) = replicas(base);
    here.split_block(4, Block::new(P)).unwrap();
    here.insert(5, "a").unwrap();
    peer.split_block(4, its_cell(&peer)).unwrap();
    peer.insert(5, "d").unwrap();
    (here, peer)
}

#[test]
fn a_block_made_under_an_item_a_peer_unlisted_loses_the_level_naming_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut here, mut peer) = a_block_made_under_an_item_a_peer_unlisted();
    merge_both_ways(&mut here, &mut peer);
    assert_eq!(
        chains(&here),
        vec![chain(P, &[], "a"), chain(P, &[], "x"), chain(P, &[], "y")]
    );
    undo_and_redo_all(&mut here);
}

#[test]
fn text_typed_into_a_block_a_peer_made_a_rule_gets_a_paragraph_after_the_rule() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut here, mut peer) = text_typed_into_a_block_a_peer_made_a_rule();
    merge_both_ways(&mut here, &mut peer);
    assert_eq!(
        chains(&here),
        vec![chain(P, &[], "ab"), chain(HR, &[], ""), chain(P, &[], "Z")]
    );
    undo_and_redo_all(&mut here);
}

fn words(doc: &Document) -> String {
    doc.text().replace('\u{fffc}', "")
}

fn edits_after_a_repaired_merge_reach_the_disk(take_in: impl FnOnce(&mut Document, &[u8])) {
    let mut base = testing::fresh();
    base.insert(1, "ab").unwrap();
    base.split_block(3, Block::new(P)).unwrap();
    base.insert(4, "cd").unwrap();
    let (mut here, mut peer) = replicas(base);
    let mut disk = here.fork().unwrap();
    let handed_on = here.version();
    here.insert(5, "Z").unwrap();
    disk.merge_saved(&here.save_since(&handed_on).unwrap())
        .unwrap();
    let peer_handed_on = peer.version();
    peer.delete(4..6).unwrap();
    peer.set_block_type(1, Block::new(HR)).unwrap();
    let from_peer = peer.save_since(&peer_handed_on).unwrap();
    disk.merge_saved(&from_peer).unwrap();

    take_in(&mut here, &from_peer);
    let handed_on = here.merged_version().unwrap();
    assert_ne!(handed_on, here.version(), "the merge wrote a repair");
    let end = here.len();
    here.insert(end, "W").unwrap();
    disk.merge_saved(&here.save_since(&handed_on).unwrap())
        .unwrap();

    assert_eq!(words(&here), "abZW");
    assert_eq!(words(&disk), words(&here));
    assert_eq!(disk.validate(), vec![]);
}

#[test]
fn edits_after_a_saved_merge_reach_a_replica_sent_the_changes_since_the_merged_version() {
    if !testing::skip_unless_merge() || !testing::skip_unless_saved_changes() {
        return;
    }
    edits_after_a_repaired_merge_reach_the_disk(|here, bytes| here.merge_saved(bytes).unwrap());
}

#[test]
fn edits_after_a_detached_merge_reach_a_replica_sent_the_changes_since_the_merged_version() {
    if !testing::skip_unless_merge()
        || !testing::skip_unless_saved_changes()
        || !testing::skip_unless_detached_merge()
    {
        return;
    }
    edits_after_a_repaired_merge_reach_the_disk(|here, bytes| {
        let mut copy = here.detach_for_merge().unwrap();
        copy.merge_saved(bytes).unwrap();
        assert!(here.attach_merged(copy).unwrap());
    });
}

#[test]
fn text_typed_where_a_peer_put_a_rule_stays_out_of_the_rule() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..TRIALS {
        let mut base = testing::fresh();
        base.insert(1, "ab").unwrap();
        let (mut here, mut peer) = replicas(base);
        here.insert(3, "Z").unwrap();
        peer.split_block(3, Block::new(HR)).unwrap();
        merge_both_ways(&mut here, &mut peer);
        let found = chains(&here);
        let before = vec![chain(P, &[], "abZ"), chain(HR, &[], "")];
        let after = vec![chain(P, &[], "ab"), chain(HR, &[], ""), chain(P, &[], "Z")];
        assert!(found == before || found == after, "{found:?}");
        undo_and_redo_all(&mut here);
    }
}

#[test]
fn a_block_a_peer_put_in_a_deleted_table_stands_where_the_table_stood() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut here, mut peer) = a_block_a_peer_put_in_a_cell_of_a_deleted_table();
    merge_both_ways(&mut here, &mut peer);
    assert_eq!(
        chains(&here),
        vec![chain(P, &[], "x"), chain(P, &[], "Q"), chain(P, &[], "end")]
    );
    assert!(here.tables().is_empty());
    undo_and_redo_all(&mut here);
}

#[test]
fn a_block_a_peer_put_in_a_removed_column_after_the_last_cell_stands_after_the_table() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut here, mut peer) = a_block_a_peer_put_in_a_column_here_removed();
    merge_both_ways(&mut here, &mut peer);
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
    assert_eq!(
        chains(&here),
        vec![
            chain(P, &[], "x"),
            in_cell("a"),
            chain(P, &[], "Q"),
            chain(P, &[], "end"),
        ]
    );
    undo_and_redo_all(&mut here);
}

#[test]
fn a_block_a_peer_put_in_a_removed_column_between_cells_joins_the_cell_before_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);

    let (base, id) = a_grid_between_paragraphs(1, 3);
    let (mut here, mut peer) = replicas(base);
    let first = cell_block(&here, &id, 0, 0);
    let col = here.table(&id).unwrap().cols()[1].clone();
    here.remove_column(&id, &col).unwrap();
    add_to_cell(&mut peer, &id, 0, 1, "Q");
    merge_both_ways(&mut here, &mut peer);
    assert_eq!(
        chains(&here),
        vec![
            chain(P, &[], "x"),
            in_cell("a"),
            in_cell("Q"),
            in_cell("c"),
            chain(P, &[], "end"),
        ]
    );
    assert_eq!(here.block(2).unwrap().block, first, "a block of cell a");
    undo_and_redo_all(&mut here);

    let (base, id) = a_grid_between_paragraphs(2, 2);
    let (mut here, mut peer) = replicas(base);
    let first = cell_block(&here, &id, 0, 0);
    let col = here.table(&id).unwrap().cols()[1].clone();
    here.remove_column(&id, &col).unwrap();
    add_to_cell(&mut peer, &id, 0, 1, "Q");
    add_to_cell(&mut peer, &id, 1, 1, "R");
    merge_both_ways(&mut here, &mut peer);
    assert_eq!(
        chains(&here),
        vec![
            chain(P, &[], "x"),
            in_cell("a"),
            in_cell("Q"),
            in_cell("c"),
            chain(P, &[], "R"),
            chain(P, &[], "end"),
        ]
    );
    assert_eq!(here.block(2).unwrap().block, first, "a block of cell a");
    undo_and_redo_all(&mut here);
}

#[test]
fn a_block_a_peer_put_in_a_removed_row_is_kept() {
    if !testing::skip_unless_merge() {
        return;
    }
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);

    let (base, id) = a_grid_between_paragraphs(3, 1);
    let (mut here, mut peer) = replicas(base);
    let first = cell_block(&here, &id, 0, 0);
    let row = here.table(&id).unwrap().rows()[1].clone();
    here.remove_row(&id, &row).unwrap();
    add_to_cell(&mut peer, &id, 1, 0, "Q");
    merge_both_ways(&mut here, &mut peer);
    assert_eq!(
        chains(&here),
        vec![
            chain(P, &[], "x"),
            in_cell("a"),
            in_cell("Q"),
            in_cell("c"),
            chain(P, &[], "end"),
        ]
    );
    assert_eq!(here.block(2).unwrap().block, first, "a block of cell a");
    undo_and_redo_all(&mut here);

    let (base, id) = a_grid_between_paragraphs(2, 1);
    let (mut here, mut peer) = replicas(base);
    let row = here.table(&id).unwrap().rows()[0].clone();
    here.remove_row(&id, &row).unwrap();
    add_to_cell(&mut peer, &id, 0, 0, "Q");
    merge_both_ways(&mut here, &mut peer);
    assert_eq!(
        chains(&here),
        vec![
            chain(P, &[], "x"),
            chain(P, &[], "Q"),
            in_cell("b"),
            chain(P, &[], "end"),
        ]
    );
    undo_and_redo_all(&mut here);
}

#[test]
fn a_block_that_cuts_a_table_in_two_joins_the_cell_before_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..TRIALS {
        let (mut here, mut peer) = a_block_typed_after_a_table_a_peer_added_to();
        let cell = its_cell(&here);
        let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
        merge_both_ways(&mut here, &mut peer);
        let found = chains(&here);
        let cut = vec![
            chain(P, &[], "x"),
            in_cell("c"),
            in_cell("a"),
            in_cell("d"),
            chain(P, &[], "end"),
        ];
        let apart = vec![
            chain(P, &[], "x"),
            in_cell("c"),
            in_cell("d"),
            chain(P, &[], "a"),
            chain(P, &[], "end"),
        ];
        assert!(found == cut || found == apart, "{found:?}");
        if found == cut {
            assert_eq!(here.block(2).unwrap().block, cell, "a block of the cell");
        }
        undo_and_redo_all(&mut here);
    }
}

fn a_table_inserted_after_a_table_a_peer_added_to() -> (Document, Document) {
    let (base, _) = a_table_between_paragraphs();
    let (mut here, mut peer) = replicas(base);
    here.insert_table(4, 1, 1).unwrap();
    here.insert(5, "u").unwrap();
    peer.split_block(4, its_cell(&peer)).unwrap();
    peer.insert(5, "d").unwrap();
    peer.split_block(6, its_cell(&peer)).unwrap();
    peer.insert(7, "e").unwrap();
    (here, peer)
}

#[test]
fn a_table_cut_in_two_by_a_table_keeps_its_longest_run() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..TRIALS {
        let (mut here, mut peer) = a_table_inserted_after_a_table_a_peer_added_to();
        let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
        merge_both_ways(&mut here, &mut peer);
        let found = chains(&here);
        let apart = vec![
            chain(P, &[], "x"),
            in_cell("c"),
            in_cell("d"),
            in_cell("e"),
            in_cell("u"),
            chain(P, &[], "end"),
        ];
        let cut = vec![
            chain(P, &[], "x"),
            chain(P, &[], "c"),
            in_cell("u"),
            in_cell("d"),
            in_cell("e"),
            chain(P, &[], "end"),
        ];
        assert!(found == apart || found == cut, "{found:?}");
        assert_eq!(here.tables().len(), 2);
        undo_and_redo_all(&mut here);
    }
}

#[test]
fn a_save_holding_text_in_a_rule_opens_repaired_and_the_open_writes_the_repair() {
    if !merges_and_saves() {
        return;
    }
    let (mut here, mut peer) = text_typed_into_a_block_a_peer_made_a_rule();
    let mut relay = testing::load_store(&here.save().unwrap()).unwrap();
    let mut other = testing::load_store(&peer.save().unwrap()).unwrap();
    relay.merge(other.as_mut()).unwrap();
    let markers = |store: &dyn Store| {
        store
            .spans()
            .iter()
            .filter(|span| matches!(span, proseframe::adapter::store::Segment::Block { .. }))
            .count()
    };
    assert_eq!(markers(relay.as_ref()), 2);

    let mut opened = testing::reload(&relay.save().unwrap(), Schema::builtin()).unwrap();
    assert_eq!(
        chains(&opened),
        vec![chain(P, &[], "ab"), chain(HR, &[], ""), chain(P, &[], "Z")]
    );
    assert_eq!(opened.validate(), vec![]);
    check_cache(&opened);
    assert!(!opened.can_undo() && !opened.has_changes());
    assert_eq!(
        markers(
            testing::load_store(&opened.save().unwrap())
                .unwrap()
                .as_ref()
        ),
        3
    );
}

#[test]
fn a_save_holding_a_cell_of_a_removed_column_opens_repaired_and_the_open_writes_the_repair() {
    if !merges_and_saves() {
        return;
    }
    let (mut here, mut peer) = a_block_a_peer_put_in_a_column_here_removed();
    let mut relay = testing::load_store(&here.save().unwrap()).unwrap();
    let mut other = testing::load_store(&peer.save().unwrap()).unwrap();
    relay.merge(other.as_mut()).unwrap();

    let mut opened = testing::reload(&relay.save().unwrap(), Schema::builtin()).unwrap();
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
    let repaired = vec![
        chain(P, &[], "x"),
        in_cell("a"),
        chain(P, &[], "Q"),
        chain(P, &[], "end"),
    ];
    assert_eq!(chains(&opened), repaired);
    assert_eq!(opened.validate(), vec![]);
    check_cache(&opened);
    assert!(!opened.can_undo() && !opened.has_changes());

    let (store, switch) = FailingStore::new(testing::load_store(&opened.save().unwrap()).unwrap());
    switch.refuse_writes(true);
    let again = Document::open(Box::new(store), Schema::builtin()).unwrap();
    assert_eq!(chains(&again), repaired);
    assert_eq!(again.validate(), vec![], "the save holds the repair");
}

#[test]
fn undoing_a_table_a_peer_typed_in_leaves_the_peers_block_outside_any_table() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut base = testing::fresh();
    base.insert(1, "x").unwrap();
    base.split_block(2, Block::new(P)).unwrap();
    base.insert(3, "end").unwrap();
    let (mut here, mut peer) = replicas(base);
    here.insert_table(2, 1, 1).unwrap();
    here.insert(3, "c").unwrap();
    merge_both_ways(&mut peer, &mut here);
    peer.split_block(4, its_cell(&peer)).unwrap();
    peer.insert(5, "Q").unwrap();
    merge_both_ways(&mut here, &mut peer);
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
    let with_table = vec![
        chain(P, &[], "x"),
        in_cell("c"),
        in_cell("Q"),
        chain(P, &[], "end"),
    ];
    assert_eq!(chains(&here), with_table);

    while !here.tables().is_empty() {
        assert!(here.undo().unwrap());
        assert_eq!(here.validate(), vec![], "{}", show(&here));
        check_cache(&here);
    }
    assert_eq!(
        chains(&here),
        vec![chain(P, &[], "x"), chain(P, &[], "Q"), chain(P, &[], "end")]
    );
    while here.can_redo() {
        assert!(here.redo().unwrap());
        assert_eq!(here.validate(), vec![], "{}", show(&here));
        check_cache(&here);
    }
    assert_eq!(chains(&here), with_table);
}

#[test]
fn undoing_a_column_a_peer_typed_in_leaves_the_peers_block_after_the_table() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (base, id) = a_grid_between_paragraphs(1, 1);
    let (mut here, mut peer) = replicas(base);
    here.insert_column(&id, 1).unwrap();
    merge_both_ways(&mut peer, &mut here);
    add_to_cell(&mut peer, &id, 0, 1, "Q");
    merge_both_ways(&mut here, &mut peer);
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
    let with_column = vec![
        chain(P, &[], "x"),
        in_cell("a"),
        in_cell(""),
        in_cell("Q"),
        chain(P, &[], "end"),
    ];
    assert_eq!(chains(&here), with_column);

    assert!(here.undo().unwrap());
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    assert_eq!(
        chains(&here),
        vec![
            chain(P, &[], "x"),
            in_cell("a"),
            chain(P, &[], "Q"),
            chain(P, &[], "end"),
        ]
    );
    assert!(here.redo().unwrap());
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    assert_eq!(chains(&here), with_column);
}

#[test]
fn undoing_a_deletion_of_a_block_in_a_column_a_peer_removed_leaves_it_after_the_table() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (base, id) = a_grid_between_paragraphs(1, 2);
    let (mut here, mut peer) = replicas(base);
    add_to_cell(&mut here, &id, 0, 1, "Q");
    merge_both_ways(&mut peer, &mut here);
    here.set_time_ms(60_000);
    let q = here.block(3).unwrap().range;
    here.delete(q).unwrap();
    let col = peer.table(&id).unwrap().cols()[1].clone();
    peer.remove_column(&id, &col).unwrap();
    merge_both_ways(&mut here, &mut peer);
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
    let removed = vec![chain(P, &[], "x"), in_cell("a"), chain(P, &[], "end")];
    assert_eq!(chains(&here), removed);

    assert!(here.undo().unwrap());
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    assert_eq!(
        chains(&here),
        vec![
            chain(P, &[], "x"),
            in_cell("a"),
            chain(P, &[], "Q"),
            chain(P, &[], "end"),
        ]
    );
    assert!(here.redo().unwrap());
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    assert_eq!(chains(&here), removed);
}

#[test]
fn undoing_an_item_a_peer_nested_a_block_under_unnests_that_block() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut base = testing::fresh();
    base.insert(1, "a").unwrap();
    base.split_block(2, Block::new(P)).unwrap();
    base.insert(3, "b").unwrap();
    let (mut here, mut peer) = replicas(base);
    here.set_block_type(0, Block::new(UL)).unwrap();
    merge_both_ways(&mut peer, &mut here);
    peer.set_block_type(1, Block::new(P).within(UL)).unwrap();
    merge_both_ways(&mut here, &mut peer);
    let nested = vec![chain(UL, &[], "a"), chain(P, &[UL], "b")];
    assert_eq!(chains(&here), nested);

    assert!(here.undo().unwrap());
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    assert_eq!(chains(&here), vec![chain(P, &[], "a"), chain(P, &[], "b")]);
    assert!(here.redo().unwrap());
    assert_eq!(here.validate(), vec![]);
    check_cache(&here);
    assert_eq!(chains(&here), nested);
}

fn repaired_apart(here: &mut Document, peer: &mut Document, k: usize) -> Vec<Chain> {
    let mut all: Vec<Document> = (0..k).map(|_| here.fork().unwrap()).collect();
    for replica in &mut all {
        replica.merge(peer).unwrap();
        assert_eq!(replica.validate(), vec![], "{}", show(replica));
    }
    let (first, rest) = all.split_first_mut().unwrap();
    for other in rest.iter_mut() {
        first.merge(other).unwrap();
    }
    for other in rest.iter_mut() {
        other.merge(first).unwrap();
    }
    for replica in &all {
        assert_eq!(
            replica.spans(),
            all[0].spans(),
            "the replicas read the same"
        );
        assert_eq!(replica.validate(), vec![], "{}", show(replica));
        check_cache(replica);
    }
    chains(&all[0])
}

#[test]
fn replicas_that_repair_the_same_merge_apart_agree() {
    if !testing::skip_unless_merge() {
        return;
    }
    let value_repairs: [fn() -> (Document, Document); 5] = [
        a_block_made_under_an_item_a_peer_unlisted,
        a_block_a_peer_put_in_a_cell_of_a_deleted_table,
        a_block_a_peer_put_in_a_column_here_removed,
        a_block_typed_after_a_table_a_peer_added_to,
        a_table_inserted_after_a_table_a_peer_added_to,
    ];
    for k in [2, 3] {
        for scenario in value_repairs {
            let (mut here, mut peer) = scenario();
            let mut alone = here.fork().unwrap();
            alone.merge(&mut peer).unwrap();
            let together = repaired_apart(&mut here, &mut peer, k);
            let mut texts: Vec<_> = together.iter().map(|(_, _, t)| t.clone()).collect();
            let mut once: Vec<_> = chains(&alone).into_iter().map(|(_, _, t)| t).collect();
            texts.sort();
            once.sort();
            assert_eq!(texts, once, "{k} replicas: {together:?}");
        }
        let (mut here, mut peer) = text_typed_into_a_block_a_peer_made_a_rule();
        let together = repaired_apart(&mut here, &mut peer, k);
        let mut expected = vec![chain(P, &[], "ab"), chain(HR, &[], "")];
        expected.extend((1..k).map(|_| chain(P, &[], "")));
        expected.push(chain(P, &[], "Z"));
        assert_eq!(together, expected, "{k} replicas");
    }
}

const PAD: usize = 40;

fn paragraphs(n: usize) -> Document {
    let mut doc = testing::fresh();
    doc.insert(1, "p0").unwrap();
    for k in 1..n {
        let end = doc.len();
        doc.split_block(end, Block::new(P)).unwrap();
        doc.insert(end + 1, &format!("p{k}")).unwrap();
    }
    testing::without_history(&mut doc)
}

fn padding(range: Range<usize>) -> Vec<Chain> {
    range.map(|k| chain(P, &[], &format!("p{k}"))).collect()
}

fn on_a_failing_store(doc: &mut Document) -> (Document, common::failing::Switch) {
    let (store, switch) = FailingStore::new(testing::load_store(&doc.save().unwrap()).unwrap());
    let doc = Document::open(Box::new(store), Schema::builtin()).unwrap();
    (doc, switch)
}

#[test]
fn an_orphan_right_after_the_blocks_a_merge_touched_loses_the_level_naming_the_item() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut base = paragraphs(2 * PAD);
    base.set_block_type(PAD, Block::new(UL)).unwrap();
    base.set_block_type(PAD + 1, Block::new(P).within(UL))
        .unwrap();
    let (mut here, mut peer) = replicas(base);
    let end = here.block(PAD + 1).unwrap().range.end;
    here.split_block(end, Block::new(P).within(UL)).unwrap();
    here.insert(end + 1, "y").unwrap();
    let mut here = here.fork().unwrap();
    peer.set_block_type(PAD, Block::new(P)).unwrap();

    merge_both_ways(&mut here, &mut peer);
    let merged = &here.take_changes()[0];
    assert_eq!(
        (merged.blocks.start, merged.blocks.end),
        (PAD, PAD + 2),
        "the merge touched the item and its paragraph"
    );
    let mut expected = padding(0..PAD + 2);
    expected.push(chain(P, &[], "y"));
    expected.extend(padding(PAD + 2..2 * PAD));
    assert_eq!(chains(&here), expected);
}

#[test]
fn an_orphan_this_replicas_own_edit_made_is_repaired_by_its_next_merge() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut here, mut peer) = replicas(paragraphs(2 * PAD));
    here.set_block_type(PAD, BlockType::bullet(1)).unwrap();
    assert!(!here.validate().is_empty(), "the edit left an orphan");
    peer.split_block(1, Block::new(P)).unwrap();
    peer.split_block(1, Block::new(P)).unwrap();

    merge_both_ways(&mut here, &mut peer);
    let mut expected = vec![chain(P, &[], ""), chain(P, &[], "")];
    expected.extend(padding(0..2 * PAD));
    expected[PAD + 2] = chain(UL, &[], &format!("p{PAD}"));
    assert_eq!(chains(&here), expected);
}

#[test]
fn a_cell_of_a_removed_column_right_after_the_blocks_a_merge_touched_is_repaired() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut base = paragraphs(2 * PAD);
    let at = base.block(PAD - 1).unwrap().range.end;
    let id = base.insert_table(at, 1, 3).unwrap();
    for (col, text) in ["a", "b", "c"].into_iter().enumerate() {
        let end = cell_end(&base, &id, 0, col);
        base.insert(end, text).unwrap();
    }
    let (mut here, mut peer) = replicas(base);
    let first = cell_block(&here, &id, 0, 0);
    add_to_cell(&mut here, &id, 0, 1, "q");
    let mut here = here.fork().unwrap();
    let col = peer.table(&id).unwrap().cols()[1].clone();
    peer.remove_column(&id, &col).unwrap();

    merge_both_ways(&mut here, &mut peer);
    let merged = &here.take_changes()[0];
    assert_eq!(
        (merged.blocks.start, merged.blocks.end),
        (PAD, PAD + 1),
        "the merge touched the cell before the removed one alone"
    );
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
    let mut expected = padding(0..PAD);
    expected.extend([in_cell("a"), in_cell("q"), in_cell("c")]);
    expected.extend(padding(PAD..2 * PAD));
    assert_eq!(chains(&here), expected);
    assert_eq!(
        here.block(PAD + 1).unwrap().block,
        first,
        "a block of cell a"
    );
}

#[test]
fn a_block_cutting_a_table_beside_the_blocks_a_merge_touched_joins_the_cell_before_it() {
    if !merges_and_saves() {
        return;
    }
    let mut base = paragraphs(2 * PAD);
    let at = base.block(PAD - 1).unwrap().range.end;
    base.insert_table(at, 1, 1).unwrap();
    let cell = base.block(PAD).unwrap().block;
    base.insert(at + 1, "c").unwrap();
    base.split_block(at + 2, cell.clone()).unwrap();
    base.insert(at + 3, "s").unwrap();
    let mut here = testing::without_history(&mut base);
    let peer = written_by_another_app(&mut here, |store| {
        let Some((Element::Block(marker), _)) = store.element_at(at + 2) else {
            panic!("no marker at {}", at + 2);
        };
        store
            .put_tree(&marker, "parents", &Value::List(Vec::new()))
            .unwrap();
        store
            .put_tree(&marker, "attrs", &Value::Map(Map::new()))
            .unwrap();
    });
    let mut peer = Document::open(peer, Schema::builtin()).unwrap();
    assert_eq!(
        peer.validate(),
        vec![],
        "the peer reads a paragraph after the table"
    );
    here.split_block(at + 4, cell.clone()).unwrap();
    here.insert(at + 5, "q").unwrap();
    let mut here = here.fork().unwrap();

    merge_both_ways(&mut here, &mut peer);
    let merged = &here.take_changes()[0];
    assert_eq!(
        (merged.blocks.start, merged.blocks.end),
        (PAD + 1, PAD + 2),
        "the merge touched the block taken out alone"
    );
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
    let mut expected = padding(0..PAD);
    expected.extend([in_cell("c"), in_cell("s"), in_cell("q")]);
    expected.extend(padding(PAD..2 * PAD));
    assert_eq!(chains(&here), expected);
    assert_eq!(
        here.block(PAD + 1).unwrap().block,
        cell,
        "a block of the cell"
    );
}

#[test]
fn a_merge_that_touches_no_block_repairs_the_blocks_naming_a_table_it_removed() {
    if !merges_and_saves() {
        return;
    }
    let mut base = paragraphs(2 * PAD);
    let at = base.block(PAD - 1).unwrap().range.end;
    let id = base.insert_table(at, 2, 1).unwrap();
    base.insert(at + 1, "c").unwrap();
    base.insert(at + 3, "d").unwrap();
    let mut base = testing::without_history(&mut base);
    let (mut here, _) = on_a_failing_store(&mut base);
    let removed = written_by_another_app(&mut base, |store| {
        let Some(Entry::Object(objects, _)) = store.get(&ObjectId::root(), At::Key("objects"))
        else {
            panic!("no objects");
        };
        store
            .delete_key(&objects, At::Key(&id.object_name()))
            .unwrap();
    });
    let (store, switch) = FailingStore::new(removed);
    switch.refuse_writes(true);
    let mut peer = Document::open(Box::new(store), Schema::builtin()).unwrap();
    switch.refuse_writes(false);
    assert!(!peer.validate().is_empty(), "the peer opened unrepaired");
    here.take_changes();

    here.merge(&mut peer).unwrap();
    let changes = here.take_changes();
    assert!(changes[0].blocks.is_empty(), "{changes:?}");
    assert_eq!(changes[0].objects.named(), [id.object_name()]);
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    assert!(here.tables().is_empty());
    let mut expected = padding(0..PAD);
    expected.extend([chain(P, &[], "c"), chain(P, &[], "d")]);
    expected.extend(padding(PAD..2 * PAD));
    assert_eq!(chains(&here), expected);

    peer.merge(&mut here).unwrap();
    assert_eq!(peer.spans(), here.spans());
    assert_eq!(peer.validate(), vec![]);
    check_cache(&peer);
}

fn marker_in_cell(cell: &Block) -> Map {
    let mut attrs = Map::new();
    for (key, value) in [
        ("table", cell.cell_table()),
        ("row", cell.cell_row()),
        ("col", cell.cell_col()),
    ] {
        attrs.insert(key.into(), Value::from(value.unwrap()));
    }
    let mut map = Map::new();
    map.insert("type".into(), Value::from(P));
    map.insert(
        "parents".into(),
        Value::List(vec![Value::from(builtin::TABLE)]),
    );
    map.insert("attrs".into(), Value::Map(attrs));
    map
}

#[test]
fn a_table_cut_far_from_its_cells_keeps_the_run_holding_them() {
    if !merges_and_saves() {
        return;
    }
    let mut base = paragraphs(PAD);
    let at = base.block(PAD - 2).unwrap().range.end;
    base.insert_table(at, 1, 2).unwrap();
    let first = base.block(PAD - 1).unwrap().block;
    base.insert(at + 1, "c").unwrap();
    base.insert(at + 3, "d").unwrap();
    let mut base = testing::without_history(&mut base);
    let (mut here, _) = on_a_failing_store(&mut base);
    let end_of_p0 = base.block(0).unwrap().range.end;
    let stray = written_by_another_app(&mut base, |store| {
        for text in ["s3", "s2", "s1"] {
            store
                .insert_block(end_of_p0, &marker_in_cell(&first))
                .unwrap();
            store.insert_text(end_of_p0 + 1, text).unwrap();
        }
    });
    let (store, switch) = FailingStore::new(stray);
    switch.refuse_writes(true);
    let mut peer = Document::open(Box::new(store), Schema::builtin()).unwrap();
    switch.refuse_writes(false);
    assert!(!peer.validate().is_empty(), "the peer opened unrepaired");

    here.merge(&mut peer).unwrap();
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
    let mut expected = padding(0..1);
    expected.extend(["s1", "s2", "s3"].map(|text| chain(P, &[], text)));
    expected.extend(padding(1..PAD - 1));
    expected.extend([in_cell("c"), in_cell("d")]);
    expected.extend(padding(PAD - 1..PAD));
    assert_eq!(chains(&here), expected);

    peer.merge(&mut here).unwrap();
    assert_eq!(peer.spans(), here.spans());
    assert_eq!(peer.validate(), vec![]);
}

#[test]
fn a_table_cut_between_its_cells_keeps_every_cell_however_long_the_cut() {
    if !merges_and_saves() {
        return;
    }
    let (mut base, _) = a_table_between_paragraphs();
    let at = base.block(1).unwrap().range.end;
    base.insert_column(&base.tables()[0], 1).unwrap();
    base.insert(at + 1, "d").unwrap();
    let mut base = testing::without_history(&mut base);
    let first = base.block(1).unwrap().block;
    let (mut here, _) = on_a_failing_store(&mut base);
    let mut plain = Map::new();
    plain.insert("type".into(), Value::from(P));
    plain.insert("parents".into(), Value::List(Vec::new()));
    plain.insert("attrs".into(), Value::Map(Map::new()));
    let cut = written_by_another_app(&mut base, |store| {
        for text in ["s2", "s1"] {
            store.insert_block(at, &plain).unwrap();
            store.insert_text(at + 1, text).unwrap();
        }
    });
    let (store, switch) = FailingStore::new(cut);
    switch.refuse_writes(true);
    let mut peer = Document::open(Box::new(store), Schema::builtin()).unwrap();
    switch.refuse_writes(false);
    assert!(!peer.validate().is_empty(), "the peer opened unrepaired");

    here.merge(&mut peer).unwrap();
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    let in_cell = |text: &str| chain(P, &[builtin::TABLE], text);
    assert_eq!(
        chains(&here),
        vec![
            chain(P, &[], "x"),
            in_cell("c"),
            in_cell("s1"),
            in_cell("s2"),
            in_cell("d"),
            chain(P, &[], "end"),
        ]
    );
    for index in 2..4 {
        assert_eq!(
            here.block(index).unwrap().block,
            first,
            "blocks of the first cell"
        );
    }

    peer.merge(&mut here).unwrap();
    assert_eq!(peer.spans(), here.spans());
    assert_eq!(peer.validate(), vec![]);
}

#[test]
fn a_repair_the_store_refused_is_written_by_the_next_merge() {
    if !merges_and_saves() {
        return;
    }
    let (mut here, switch) = on_a_failing_store(&mut paragraphs(2 * PAD));
    let mut peer = here.fork().unwrap();
    let text = here.block(PAD).unwrap().text_range();
    here.insert(text.end, "Z").unwrap();
    peer.delete(text).unwrap();
    peer.set_block_type(PAD, Block::new(HR)).unwrap();

    switch.refuse_writes(true);
    here.merge(&mut peer).unwrap();
    switch.refuse_writes(false);
    assert!(!here.validate().is_empty(), "the rule still holds the text");
    check_cache(&here);

    let end = peer.len();
    peer.insert(end, "!").unwrap();
    here.take_changes();
    here.merge(&mut peer).unwrap();
    let merged = &here.take_changes()[0];
    assert_eq!(
        (merged.blocks.start, merged.blocks.end),
        (2 * PAD - 1, 2 * PAD),
        "the merge touched the last paragraph alone"
    );
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    let mut expected = padding(0..PAD);
    expected.extend([chain(HR, &[], ""), chain(P, &[], "Z")]);
    expected.extend(padding(PAD + 1..2 * PAD));
    expected.last_mut().unwrap().2.push('!');
    assert_eq!(chains(&here), expected);
}

fn a_merge_whose_leading_block_the_store_refused() -> (Document, Document, common::failing::Switch)
{
    let (mut here, switch) = on_a_failing_store(&mut first_and_second());
    let peer = written_by_another_app(&mut here, |store| store.delete(0, 6).unwrap());
    let mut peer = Document::open(peer, Schema::builtin()).unwrap();
    here.insert(3, "XX").unwrap();
    switch.refuse_writes(true);
    assert!(here.merge(&mut peer).is_err());
    switch.refuse_writes(false);
    (here, peer, switch)
}

#[test]
fn an_edit_after_a_refused_leading_block_writes_the_block_and_lands_where_the_document_reads() {
    if !merges_and_saves() {
        return;
    }
    let (mut here, _, _switch) = a_merge_whose_leading_block_the_store_refused();
    here.insert(1, "W").unwrap();
    check_cache(&here);
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    assert_eq!(blocks(&here), vec![row(P, "WXX"), row(P, "second")]);
}

#[test]
fn a_position_read_after_a_refused_leading_block_is_where_the_next_edit_lands() {
    if !merges_and_saves() {
        return;
    }
    let (mut here, mut peer, _switch) = a_merge_whose_leading_block_the_store_refused();
    check_cache(&here);
    assert_eq!(blocks(&here), vec![row(P, "XX"), row(P, "second")]);
    let start = here.block(1).unwrap().text_range().start;
    let on_s = here.cursor_at(start).unwrap();
    here.insert(start, "W").unwrap();
    check_cache(&here);
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    assert_eq!(blocks(&here), vec![row(P, "XX"), row(P, "Wsecond")]);
    assert_eq!(here.position(&on_s).unwrap(), start + 1);

    let end = peer.len();
    peer.insert(end, "!").unwrap();
    here.merge(&mut peer).unwrap();
    check_cache(&here);
    assert_eq!(blocks(&here), vec![row(P, "XX"), row(P, "Wsecond!")]);
}

#[test]
fn the_editor_caret_after_a_refused_leading_block_types_where_it_stood() {
    if !merges_and_saves() {
        return;
    }
    let (mut here, switch) = on_a_failing_store(&mut first_and_second());
    let peer = written_by_another_app(&mut here, |store| store.delete(0, 6).unwrap());
    let mut peer = Document::open(peer, Schema::builtin()).unwrap();
    here.insert(3, "XX").unwrap();
    let start = here.block(1).unwrap().text_range().start;
    let mut ed = Editor::with_document(here, SurfaceConfig::rich_text());
    ed.set_selection(Selection::caret(start)).unwrap();

    switch.refuse_writes(true);
    assert!(ed.merge(&mut peer).is_err());
    switch.refuse_writes(false);
    check_cache(ed.document());
    let moved = ed.document().block(1).unwrap().text_range().start;
    assert_eq!((ed.range().start, ed.range().end), (moved, moved));

    ed.execute(Command::InsertText("W".into())).unwrap();
    check_cache(ed.document());
    assert_eq!(blocks(ed.document()), vec![row(P, "XX"), row(P, "Wsecond")]);
}

#[test]
fn a_composition_after_a_refused_leading_block_replaces_the_letters_it_composed() {
    if !merges_and_saves() {
        return;
    }
    let (mut here, switch) = on_a_failing_store(&mut first_and_second());
    let peer = written_by_another_app(&mut here, |store| store.delete(0, 6).unwrap());
    let mut peer = Document::open(peer, Schema::builtin()).unwrap();
    here.insert(3, "XX").unwrap();
    let start = here.block(1).unwrap().text_range().start;
    let mut ed = Editor::with_document(here, SurfaceConfig::rich_text());
    ed.set_selection(Selection::caret(start + 1)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("X", 1).unwrap();

    switch.refuse_writes(true);
    assert!(ed.merge(&mut peer).is_err());
    switch.refuse_writes(false);
    check_cache(ed.document());

    ed.update_composition("W", 1).unwrap();
    ed.end_composition().unwrap();
    check_cache(ed.document());
    assert_eq!(blocks(ed.document()), vec![row(P, "XX"), row(P, "sWecond")]);
}

#[test]
fn the_merge_after_a_refused_leading_block_writes_the_block_and_the_cache_reads_the_store() {
    if !merges_and_saves() {
        return;
    }
    let (mut here, mut peer, _switch) = a_merge_whose_leading_block_the_store_refused();
    let end = peer.len();
    peer.insert(end, "!").unwrap();
    here.merge(&mut peer).unwrap();
    check_cache(&here);
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    assert_eq!(blocks(&here), vec![row(P, "XX"), row(P, "second!")]);
}

#[test]
fn a_merge_answered_as_a_reset_repairs_what_it_left() {
    if !merges_and_saves() {
        return;
    }
    let (mut here, switch) = on_a_failing_store(&mut paragraphs(2 * PAD));
    let mut peer = here.fork().unwrap();
    let text = here.block(PAD).unwrap().text_range();
    here.insert(text.end, "Z").unwrap();
    peer.delete(text).unwrap();
    peer.set_block_type(PAD, Block::new(HR)).unwrap();

    switch.reset_merges();
    here.merge(&mut peer).unwrap();
    assert_eq!(here.validate(), vec![], "{}", show(&here));
    check_cache(&here);
    let mut expected = padding(0..PAD);
    expected.extend([chain(HR, &[], ""), chain(P, &[], "Z")]);
    expected.extend(padding(PAD + 1..2 * PAD));
    assert_eq!(chains(&here), expected);
}
