use crate::model::common;

use common::tables::{cell, shape, texts, type_in, with_table, with_table_in_history};
use common::{check_cache, sync};
use proseframe::model::tablemap::CellRef;
use proseframe::model::testing;
use proseframe::model::{Document, TableId};

fn numbered(rows: usize, cols: usize) -> (Document, TableId) {
    let (mut doc, id) = with_table(rows, cols);
    for r in 0..rows {
        for c in 0..cols {
            type_in(&mut doc, &id, r, c, &format!("{r}{c}"));
        }
    }
    (testing::without_history(&mut doc), id)
}

fn replicas_of_numbered(rows: usize, cols: usize) -> (Document, Document, TableId) {
    let (mut a, id) = numbered(rows, cols);
    let b = a.fork().unwrap();
    (a, b, id)
}

fn settled(a: &Document, b: &Document, id: &TableId) {
    for d in [a, b] {
        if let Some(map) = d.table(id) {
            for row in 0..map.height() {
                for col in 0..map.width() {
                    assert!(map.cell_at(row, col).is_some(), "slot {row},{col}");
                }
            }
        }
        check_cache(d);
    }
    assert_eq!(spans(a, id), spans(b, id), "the replicas derive one grid");
    assert_eq!(texts(a), texts(b), "and hold the same text");
}

fn clean(a: &Document, id: &TableId) {
    let map = a.table(id).expect("a table");
    assert!(map.problems().is_empty(), "{:?}", map.problems());
    assert!(map.orphans().is_empty(), "{:?}", map.orphans());
}

fn size(d: &Document, id: &TableId) -> (usize, usize) {
    let map = d.table(id).expect("a table");
    (map.height(), map.width())
}

#[test]
fn concurrent_row_or_column_inserts_keep_both() {
    if !testing::skip_unless_merge() {
        return;
    }
    for rows in [true, false] {
        let (mut a, id) = with_table(2, 2);
        let mut b = a.fork().unwrap();
        let insert = |d: &mut Document| {
            if rows {
                d.insert_row(&id, 1).unwrap()
            } else {
                d.insert_column(&id, 1).unwrap()
            }
        };
        let (mine, theirs) = (insert(&mut a), insert(&mut b));
        sync(&mut a, &mut b);
        settled(&a, &b, &id);
        clean(&a, &id);
        let map = a.table(&id).unwrap();
        let (lines, grown) = if rows {
            (map.rows(), (4, 2))
        } else {
            (map.cols(), (2, 4))
        };
        assert_eq!(size(&a, &id), grown, "rows: {rows}");
        assert!(
            lines.contains(&mine) && lines.contains(&theirs),
            "{lines:?}"
        );
        assert!(
            map.grid_cells().iter().all(|c| !c.phantom),
            "every slot a real cell"
        );
    }
}

#[test]
fn a_column_inserted_while_a_peer_merges_across_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(2, 3);
    let mut b = a.fork().unwrap();
    a.insert_column(&id, 1).unwrap();
    let left = cell(&b, &id, 0, 0);
    let right = cell(&b, &id, 0, 2);
    b.merge_cells(&id, &left, &right).unwrap();
    sync(&mut a, &mut b);
    settled(&a, &b, &id);
    assert_eq!(size(&a, &id), (2, 4), "the column is there");
    let map = a.table(&id).unwrap();
    let survivor = map.cell(&left).expect("the survivor");
    assert_eq!(
        survivor.stored_colspan, 3,
        "what the merge wrote stays written"
    );
    assert_eq!(
        survivor.colspan(),
        1,
        "what it gets is what the new column left free"
    );
}

#[test]
fn a_row_deleted_while_a_peer_types_in_it_or_adds_a_block_to_one_of_its_cells() {
    if !testing::skip_unless_merge() {
        return;
    }
    for add_a_block in [false, true] {
        let (mut a, id) = with_table(3, 2);
        let mut b = a.fork().unwrap();
        let rows = a.table(&id).unwrap().rows().to_vec();
        let doomed = cell(&a, &id, 1, 0);
        let above = cell(&a, &id, 0, 1);
        if add_a_block {
            let index = b.table(&id).unwrap().cell_at(1, 0).unwrap().blocks[0];
            let info = b.block(index).unwrap();
            let at = info.text_range().end;
            b.split_block(at, info.block.clone()).unwrap();
            b.insert(at + 1, "kept").unwrap();
        } else {
            type_in(&mut b, &id, 1, 0, "kept");
        }
        a.remove_row(&id, &rows[1]).unwrap();
        sync(&mut a, &mut b);
        settled(&a, &b, &id);
        clean(&a, &id);
        let map = a.table(&id).unwrap();
        assert_eq!(map.height(), 2, "the row is gone");
        assert!(map.find_cell(&doomed).is_none(), "and so is its cell");
        assert!(a.text().contains("kept"), "what the peer wrote stays");
        if add_a_block {
            let above = map.cell(&above).expect("the cell above");
            assert!(
                above
                    .blocks
                    .iter()
                    .any(|&i| a.block_text(i).as_deref() == Some("kept")),
                "the block the delete never saw joined the cell before it"
            );
        }
    }
}

#[test]
fn a_merge_and_a_split_of_the_same_cells() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(2, 2);
    let left = cell(&a, &id, 0, 0);
    let right = cell(&a, &id, 0, 1);
    a.merge_cells(&id, &left, &right).unwrap();
    let mut b = a.fork().unwrap();
    b.split_cell(&id, &left).unwrap();
    let below = cell(&a, &id, 1, 0);
    a.merge_cells(&id, &left, &below).unwrap();
    sync(&mut a, &mut b);
    settled(&a, &b, &id);
    assert_eq!(size(&a, &id), (2, 2));
    assert!(
        a.table(&id).unwrap().find_cell(&left).is_some(),
        "the survivor kept its slot"
    );
}

type Op = fn(&mut Document, &TableId);

fn merge(d: &mut Document, id: &TableId, from: (usize, usize), to: (usize, usize)) {
    let (from, to) = (cell(d, id, from.0, from.1), cell(d, id, to.0, to.1));
    d.merge_cells(id, &from, &to).unwrap();
}

type AtOnce = (
    usize,
    usize,
    Op,
    Op,
    Op,
    (usize, usize),
    &'static [&'static str],
);

#[test]
fn merges_splits_and_removals_at_once_keep_every_slot_and_the_text_they_hold() {
    if !testing::skip_unless_merge() {
        return;
    }
    let nothing: Op = |_, _| {};
    let cases: [AtOnce; 3] = [
        (
            3,
            3,
            nothing,
            |d, id| merge(d, id, (0, 0), (1, 1)),
            |d, id| merge(d, id, (1, 1), (2, 2)),
            (3, 3),
            &["00", "01", "02", "10", "11", "12", "20", "21", "22"],
        ),
        (
            3,
            2,
            nothing,
            |d, id| merge(d, id, (0, 0), (1, 1)),
            |d, id| {
                let row = d.table(id).unwrap().rows()[1].clone();
                d.remove_row(id, &row).unwrap();
            },
            (2, 2),
            &["00", "01"],
        ),
        (
            2,
            3,
            |d, id| merge(d, id, (0, 0), (0, 1)),
            |d, id| {
                let left = cell(d, id, 0, 0);
                d.split_cell(id, &left).unwrap();
            },
            |d, id| merge(d, id, (0, 0), (0, 2)),
            (2, 3),
            &["00", "01", "02", "10", "11", "12"],
        ),
    ];
    for (rows, cols, base, mine, theirs, grown, kept) in cases {
        let (mut a, id) = numbered(rows, cols);
        base(&mut a, &id);
        let mut b = a.fork().unwrap();
        mine(&mut a, &id);
        theirs(&mut b, &id);
        sync(&mut a, &mut b);
        settled(&a, &b, &id);
        assert_eq!(size(&a, &id), grown);
        for text in kept {
            assert!(a.text().contains(text), "the text of {text}");
        }
    }
}

#[test]
fn both_replicas_insert_a_table_at_the_same_position() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = testing::fresh();
    a.insert(1, "here").unwrap();
    let mut b = a.fork().unwrap();
    let at = a.len();
    let one = a.insert_table(at, 2, 2).unwrap();
    let two = b.insert_table(at, 1, 3).unwrap();
    sync(&mut a, &mut b);
    let mut ids = a.tables();
    ids.sort();
    let mut want = vec![one.clone(), two.clone()];
    want.sort();
    assert_eq!(ids, want, "both tables, both named");
    for id in [&one, &two] {
        settled(&a, &b, id);
        clean(&a, id);
    }
    assert_eq!((size(&a, &one), size(&a, &two)), ((2, 2), (1, 3)));
}

#[test]
fn undo_of_an_own_row_insert_after_a_merge() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(2, 2);
    let mut b = a.fork().unwrap();
    let mine = a.insert_row(&id, 1).unwrap();
    let theirs = b.insert_row(&id, 2).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(size(&a, &id).0, 4);
    a.undo().unwrap();
    let map = a.table(&id).unwrap();
    assert_eq!(map.height(), 3, "mine went, theirs stayed");
    assert!(!map.rows().contains(&mine) && map.rows().contains(&theirs));
    assert!(map.orphans().is_empty(), "my row's cells went with it");
    sync(&mut a, &mut b);
    settled(&a, &b, &id);
    clean(&a, &id);
    assert_eq!(size(&b, &id).0, 3);
}

#[test]
fn typing_in_two_cells_at_once_is_two_block_edits() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(2, 2);
    let mut b = a.fork().unwrap();
    type_in(&mut a, &id, 0, 0, "left");
    type_in(&mut b, &id, 0, 1, "right");
    sync(&mut a, &mut b);
    settled(&a, &b, &id);
    clean(&a, &id);
    assert_eq!(sorted_texts(&a), ["before", "left", "right"]);
}

#[test]
fn a_table_removed_while_a_peer_types_in_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(2, 2);
    let mut b = a.fork().unwrap();
    type_in(&mut b, &id, 1, 1, "still here");
    a.remove_table(&id).unwrap();
    sync(&mut a, &mut b);
    settled(&a, &b, &id);
    assert!(!a.tables().contains(&id) && a.table(&id).is_none());
    assert!(a.text().contains("still here"));
}

#[test]
fn a_column_inserted_after_a_merge_that_interleaved_the_cells_cuts_no_text() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    let top = cell(&doc, &id, 0, 1);
    let below = cell(&doc, &id, 1, 1);
    doc.merge_cells(&id, &top, &below).unwrap();
    type_in(&mut doc, &id, 0, 1, "M");
    type_in(&mut doc, &id, 1, 0, "low");
    let mut a = testing::without_history(&mut doc);
    let mut b = a.fork().unwrap();

    let rows = a.table(&id).unwrap().rows().to_vec();
    a.remove_row(&id, &rows[0]).unwrap();
    b.insert_row(&id, 1).unwrap();
    type_in(&mut b, &id, 1, 0, "XY");
    sync(&mut a, &mut b);

    let before = sorted_texts(&a);
    a.insert_column(&id, 1).unwrap();
    assert_eq!(
        sorted_texts(&a),
        before,
        "an empty column cut a cell's text"
    );
    check_cache(&a);
}

#[test]
fn inserts_and_splits_after_a_merge_only_add_empty_cells() {
    if !testing::skip_unless_merge() {
        return;
    }
    type Probe = Box<dyn Fn(&mut Document) -> proseframe::model::Result<()>>;
    let mut failures: Vec<String> = Vec::new();
    for seed in 0..200u64 {
        let mut rng = Lcg(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xAB_CDEF);
        let (mut a, id) = numbered(3, 3);
        let mut b = a.fork().unwrap();
        let mut token = 0;
        let mut log = Vec::new();
        for _ in 0..=rng.below(3) {
            log.push(format!(
                "A {}",
                random_op(&mut a, &id, &mut rng, &mut token)
            ));
        }
        for _ in 0..=rng.below(3) {
            log.push(format!(
                "B {}",
                random_op(&mut b, &id, &mut rng, &mut token)
            ));
        }
        sync(&mut a, &mut b);
        let Some(map) = a.table(&id) else { continue };
        let before = sorted_texts(&a);
        let mut probes: Vec<(String, Probe)> = Vec::new();
        for at in 0..=map.height() {
            let id = id.clone();
            probes.push((
                format!("insert_row({at})"),
                Box::new(move |d| d.insert_row(&id, at).map(|_| ())),
            ));
        }
        for at in 0..=map.width() {
            let id = id.clone();
            probes.push((
                format!("insert_column({at})"),
                Box::new(move |d| d.insert_column(&id, at).map(|_| ())),
            ));
        }
        for c in map
            .grid_cells()
            .iter()
            .filter(|c| c.is_merged() && !c.phantom)
        {
            let id = id.clone();
            let key = c.cell.clone();
            probes.push((
                format!("split({key})"),
                Box::new(move |d| d.split_cell(&id, &key)),
            ));
        }
        for (name, op) in probes {
            let mut scratch = a.fork().unwrap();
            if op(&mut scratch).is_ok() && sorted_texts(&scratch) != before {
                failures.push(format!(
                    "seed {seed}: {name} changed {before:?} into {:?}; history {log:?}",
                    sorted_texts(&scratch)
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn sorted_texts(doc: &Document) -> Vec<String> {
    let mut t = texts(doc);
    t.sort();
    t
}

struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        if n == 0 {
            0
        } else {
            (self.0 >> 33) as usize % n
        }
    }
}

fn random_op(doc: &mut Document, id: &TableId, rng: &mut Lcg, token: &mut usize) -> String {
    let Some(map) = doc.table(id) else {
        return "no table".into();
    };
    let (h, w) = (map.height(), map.width());
    match rng.below(7) {
        0 => {
            let at = rng.below(h + 1);
            format!("insert_row({at}) {:?}", doc.insert_row(id, at).map(|_| ()))
        }
        1 => {
            let at = rng.below(w + 1);
            format!(
                "insert_column({at}) {:?}",
                doc.insert_column(id, at).map(|_| ())
            )
        }
        2 if h > 1 => {
            let row = map.rows()[rng.below(h)].clone();
            format!("remove_row({row}) {:?}", doc.remove_row(id, &row))
        }
        3 if w > 1 => {
            let col = map.cols()[rng.below(w)].clone();
            format!("remove_column({col}) {:?}", doc.remove_column(id, &col))
        }
        4 => {
            let a = map
                .cell_at(rng.below(h), rng.below(w))
                .unwrap()
                .cell
                .clone();
            let b = map
                .cell_at(rng.below(h), rng.below(w))
                .unwrap()
                .cell
                .clone();
            format!(
                "merge({a}, {b}) {:?}",
                doc.merge_cells(id, &a, &b).map(|_| ())
            )
        }
        5 => {
            let merged: Vec<CellRef> = map
                .grid_cells()
                .iter()
                .filter(|c| c.is_merged() && !c.phantom)
                .map(|c| c.cell.clone())
                .collect();
            if merged.is_empty() {
                return "split: none".into();
            }
            let c = merged[rng.below(merged.len())].clone();
            format!("split({c}) {:?}", doc.split_cell(id, &c))
        }
        _ => {
            let cell = map.cell_at(rng.below(h), rng.below(w)).unwrap();
            if cell.phantom {
                return "type: phantom".into();
            }
            *token += 1;
            let t = format!("t{token}");
            let (r, c) = (cell.rect.top, cell.rect.left);
            type_in(doc, id, r, c, &t);
            format!("type({r},{c},{t})")
        }
    }
}

fn spans(doc: &Document, id: &TableId) -> Vec<String> {
    let Some(map) = doc.table(id) else {
        return vec!["<no table>".to_owned()];
    };
    (0..map.height())
        .flat_map(|row| {
            let map = map.clone();
            (0..map.width())
                .map(move |col| {
                    let cell = map.cell_at(row, col).expect("in the grid");
                    format!(
                        "{}{}+{}x{}",
                        cell.cell,
                        if cell.phantom { "?" } else { "" },
                        cell.rowspan(),
                        cell.colspan()
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn undo_of_remove_table_brings_back_the_merged_shape() {
    let (mut doc, id) = with_table(2, 2);
    type_in(&mut doc, &id, 0, 0, "one");
    type_in(&mut doc, &id, 0, 1, "two");
    let a = cell(&doc, &id, 0, 0);
    let b = cell(&doc, &id, 0, 1);
    doc.merge_cells(&id, &a, &b).unwrap();
    let before = spans(&doc, &id);
    let before_text = texts(&doc);

    doc.close_history();
    doc.remove_table(&id).unwrap();
    assert!(doc.table(&id).is_none());

    doc.undo().unwrap();
    assert_eq!(spans(&doc, &id), before, "the grid the merge left");
    assert_eq!(texts(&doc), before_text, "and every word in it");
    check_cache(&doc);
}

#[test]
fn undo_of_a_merge_after_a_peer_typed_in_the_absorbed_cell() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(2, 2);
    type_in(&mut a, &id, 0, 0, "left");
    type_in(&mut a, &id, 0, 1, "right");
    let mut b = a.fork().unwrap();
    let left = cell(&a, &id, 0, 0);
    let right = cell(&a, &id, 0, 1);
    a.close_history();
    a.merge_cells(&id, &left, &right).unwrap();
    type_in(&mut b, &id, 0, 1, " more");
    sync(&mut a, &mut b);
    assert!(a.text().contains("right more"), "the peer's text landed");
    a.undo().unwrap();
    sync(&mut a, &mut b);
    settled(&a, &b, &id);
    assert_eq!(size(&a, &id), (2, 2));
    assert!(
        !a.table(&id).unwrap().cell(&left).unwrap().is_merged(),
        "the merge is undone"
    );
    assert!(
        a.text().contains("right more"),
        "and the peer's text survived the undo"
    );
}

#[test]
fn two_replicas_undoing_the_same_row_removal_get_two_rows_back() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, mut b, id) = replicas_of_numbered(3, 2);
    let row = a.table(&id).unwrap().rows()[1].clone();
    a.remove_row(&id, &row).unwrap();
    b.remove_row(&id, &row).unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    assert!(b.undo().unwrap());
    sync(&mut a, &mut b);
    assert_eq!(shape(&a, &id), ["00 01", "10 11", "10 11", "20 21"]);
    assert_eq!(shape(&b, &id), shape(&a, &id));
    assert!(a.validate().is_empty(), "{:?}", a.validate());
    let rows = a.list(&[id.object_name().as_str(), "rows"]).unwrap();
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .all(|r| rows.iter().filter(|other| *other == r).count() == 1),
        "every row has an id of its own: {rows:?}"
    );
    check_cache(&a);
    check_cache(&b);

    assert!(a.redo().unwrap());
    assert!(b.redo().unwrap());
    sync(&mut a, &mut b);
    assert_eq!(shape(&a, &id), ["00 01", "20 21"]);
    assert!(a.validate().is_empty(), "{:?}", a.validate());
    check_cache(&a);
}

#[test]
fn undoing_a_row_removal_a_merge_already_undid_gives_a_second_row() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, mut b, id) = replicas_of_numbered(3, 2);
    let row = a.table(&id).unwrap().rows()[1].clone();
    a.remove_row(&id, &row).unwrap();
    b.remove_row(&id, &row).unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    sync(&mut a, &mut b);
    assert!(b.undo().unwrap());
    assert_eq!(shape(&b, &id), ["00 01", "10 11", "10 11", "20 21"]);
    assert!(b.validate().is_empty(), "{:?}", b.validate());
    check_cache(&b);
    sync(&mut a, &mut b);
    assert_eq!(shape(&a, &id), shape(&b, &id));
    check_cache(&a);
}

#[test]
fn two_replicas_undoing_the_same_column_removal_get_two_columns_back() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, _, id) = replicas_of_numbered(3, 2);
    let col = a.table(&id).unwrap().cols()[0].clone();
    a.set_column_width(&id, &col, Some(140)).unwrap();
    let mut a = testing::without_history(&mut a);
    let mut b = a.fork().unwrap();
    a.remove_column(&id, &col).unwrap();
    b.remove_column(&id, &col).unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    assert!(b.undo().unwrap());
    sync(&mut a, &mut b);
    assert_eq!(shape(&a, &id), ["00 00 01", "10 10 11", "20 20 21"]);
    assert!(a.validate().is_empty(), "{:?}", a.validate());
    let map = a.table(&id).unwrap();
    let widths: Vec<Option<i64>> = map.cols()[..2]
        .iter()
        .map(|c| {
            a.object_get(&[id.object_name().as_str(), "widths", c.as_str()])
                .and_then(|w| w.as_int())
        })
        .collect();
    assert_eq!(widths, [Some(140), Some(140)]);
    check_cache(&a);
    check_cache(&b);
}

fn new_row_at(b: &mut Document, id: &TableId, at: usize) {
    b.insert_row(id, at).unwrap();
    type_in(b, id, at, 0, "t");
}

#[test]
fn undo_of_a_row_removal_keeps_the_rows_order_beside_what_a_teammate_did_to_the_rows() {
    if !testing::skip_unless_merge() {
        return;
    }
    type Theirs = fn(&mut Document, &TableId, &[String]);
    let cases: [(Theirs, &[&str]); 3] = [
        (
            |b, id, _| new_row_at(b, id, 2),
            &["00 01", "10 11", "t .", "20 21"],
        ),
        (
            |b, id, _| new_row_at(b, id, 1),
            &["00 01", "t .", "10 11", "20 21"],
        ),
        (
            |b, id, rows| {
                new_row_at(b, id, 2);
                b.remove_row(id, &rows[0]).unwrap();
            },
            &["10 11", "t .", "20 21"],
        ),
    ];
    for mine_first in [true, false] {
        for (theirs, expected) in cases {
            let (mut a, mut b, id) = replicas_of_numbered(3, 2);
            let rows = a.table(&id).unwrap().rows().to_vec();
            a.remove_row(&id, &rows[1]).unwrap();
            theirs(&mut b, &id, &rows);
            if mine_first {
                sync(&mut a, &mut b);
            } else {
                sync(&mut b, &mut a);
            }
            assert!(a.undo().unwrap());
            assert_eq!(shape(&a, &id), expected, "mine merged first: {mine_first}");
            assert!(a.validate().is_empty(), "{:?}", a.validate());
            check_cache(&a);
        }
    }
}

#[test]
fn a_table_a_peer_grew_still_takes_column_widths_after_its_insert_is_undone() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table_in_history(2, 2);
    a.close_history();
    let mut b = a.fork().unwrap();
    b.insert_column(&id, 0).unwrap();
    b.insert_column(&id, 0).unwrap();
    b.insert_row(&id, 0).unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    let cols = a
        .table(&id)
        .expect("the peer's cells keep the table")
        .cols()
        .to_vec();
    let name = id.object_name();
    a.remove_column(&id, &cols[0]).unwrap();
    for col in &cols[1..] {
        a.set_column_width(&id, col, None).unwrap();
        a.set_column_width(&id, col, Some(120)).unwrap();
        let width = a.object_get(&[name.as_str(), "widths", col.as_str()]);
        assert_eq!(width.and_then(|w| w.as_int()), Some(120));
    }
    assert!(a.validate().is_empty(), "{:?}", a.validate());
    check_cache(&a);
}
