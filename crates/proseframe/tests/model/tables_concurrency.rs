use crate::model::common;

use common::tables::{cell, grid, shape, texts, type_in, with_table, with_table_in_history};
use common::{check_cache, sync};
use proseframe::model::tablemap::CellRef;
use proseframe::model::testing;
use proseframe::model::{Document, TableId};

#[test]
fn concurrent_row_or_column_inserts_keep_both() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut wrong = Vec::new();
    for rows in [true, false] {
        let what = if rows { "rows" } else { "columns" };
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
        for (name, d) in [("a", &a), ("b", &b)] {
            let map = d.table(&id).expect("a table");
            let (lines, across) = if rows {
                (map.rows(), map.width())
            } else {
                (map.cols(), map.height())
            };
            let size = (map.height(), map.width());
            if size != if rows { (4, 2) } else { (2, 4) } {
                wrong.push(format!("{what}, {name}: the table is {size:?}"));
            }
            if !(lines.contains(&mine) && lines.contains(&theirs)) {
                wrong.push(format!("{what}, {name}: not both new {what}: {lines:?}"));
            }
            if !map.problems().is_empty() || !map.orphans().is_empty() {
                wrong.push(format!("{what}, {name}: {:?}", map.problems()));
            }
            for new in [&mine, &theirs] {
                let index = if rows {
                    map.row_index(new)
                } else {
                    map.col_index(new)
                };
                let Some(index) = index else { continue };
                for other in 0..across {
                    let (r, c) = if rows { (index, other) } else { (other, index) };
                    if !matches!(map.cell_at(r, c), Some(cell) if !cell.phantom) {
                        wrong.push(format!("{what}, {name}: no real cell at ({r}, {c})"));
                    }
                }
            }
        }
        if spans(&a, &id) != spans(&b, &id) || texts(&a) != texts(&b) {
            wrong.push(format!("{what}: the replicas derive different grids"));
        }
        check_cache(&a);
        check_cache(&b);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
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

    for d in [&a, &b] {
        let map = d.table(&id).expect("a table");
        assert_eq!((map.height(), map.width()), (2, 4), "the column is there");
        let survivor = map.cell(&left).expect("the survivor");
        assert_eq!(
            survivor.stored_colspan, 3,
            "what the merge wrote is still what it wrote"
        );
        assert_eq!(
            survivor.colspan(),
            1,
            "and what it gets is what the new column left free"
        );
        for row in 0..2 {
            for col in 0..4 {
                assert!(map.cell_at(row, col).is_some(), "slot {row},{col}");
            }
        }
        check_cache(d);
    }
    assert_eq!(grid(&a, &id), grid(&b, &id));
}

#[test]
fn a_row_deleted_while_a_peer_types_in_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(3, 2);
    let mut b = a.fork().unwrap();

    let rows = a.table(&id).expect("a table").rows().to_vec();
    let doomed = cell(&a, &id, 1, 0);
    a.remove_row(&id, &rows[1]).unwrap();
    type_in(&mut b, &id, 1, 0, "typed while it went");
    sync(&mut a, &mut b);

    for d in [&a, &b] {
        let map = d.table(&id).expect("a table");
        assert_eq!(map.height(), 2, "the row is gone from the order list");
        assert!(map.find_cell(&doomed).is_none(), "and so is its cell");
        assert!(
            d.text().contains("typed while it went"),
            "and what was typed is still in the document"
        );
        assert!(map.problems().is_empty(), "{:?}", map.problems());
        check_cache(d);
    }
    assert_eq!(grid(&a, &id), grid(&b, &id));
    assert_eq!(texts(&a), texts(&b));
}

#[test]
fn a_row_deleted_while_a_peer_adds_a_block_to_one_of_its_cells() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(3, 2);
    let mut b = a.fork().unwrap();

    let rows = a.table(&id).expect("a table").rows().to_vec();
    let doomed = cell(&a, &id, 1, 0);
    let above = cell(&a, &id, 0, 1);
    let index = b
        .table(&id)
        .expect("a table")
        .cell_at(1, 0)
        .expect("in the grid")
        .blocks[0];
    let info = b.block(index).expect("a block");
    let at = info.text_range().end;
    let same = info.block.clone();
    b.split_block(at, same).unwrap();
    b.insert(at + 1, "survives the row").unwrap();

    a.remove_row(&id, &rows[1]).unwrap();
    sync(&mut a, &mut b);

    for d in [&a, &b] {
        let map = d.table(&id).expect("a table");
        assert_eq!(map.height(), 2, "the row is gone");
        assert!(
            map.find_cell(&doomed).is_none(),
            "so the cell is not in the grid"
        );
        assert!(map.problems().is_empty(), "{:?}", map.problems());
        assert!(
            map.cell(&above)
                .expect("the cell above")
                .blocks
                .iter()
                .any(|&i| d.block_text(i).as_deref() == Some("survives the row")),
            "the block the delete never saw joined the cell before it"
        );
        check_cache(d);
    }
    assert_eq!(grid(&a, &id), grid(&b, &id));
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

    for d in [&a, &b] {
        let map = d.table(&id).expect("a table");
        assert_eq!((map.height(), map.width()), (2, 2));
        assert!(map.find_cell(&left).is_some(), "the survivor kept its slot");
        for row in 0..2 {
            for col in 0..2 {
                assert!(map.cell_at(row, col).is_some(), "slot {row},{col}");
            }
        }
        check_cache(d);
    }
    assert_eq!(
        grid(&a, &id),
        grid(&b, &id),
        "the derivation is a function of the merged document"
    );
}

#[test]
fn both_replicas_insert_a_table_at_the_same_position() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut doc = testing::fresh();
    doc.insert(1, "here").unwrap();
    let mut a = doc.fork().unwrap();
    let mut b = a.fork().unwrap();

    let at = a.len();
    let one = a.insert_table(at, 2, 2).unwrap();
    let two = b.insert_table(at, 1, 3).unwrap();
    sync(&mut a, &mut b);

    for d in [&a, &b] {
        let mut ids = d.tables();
        ids.sort();
        let mut want = vec![one.clone(), two.clone()];
        want.sort();
        assert_eq!(ids, want, "both tables, both named");
        let first = d.table(&one).expect("a table");
        let second = d.table(&two).expect("a table");
        assert_eq!((first.height(), first.width()), (2, 2));
        assert_eq!((second.height(), second.width()), (1, 3));
        assert!(first.problems().is_empty(), "{:?}", first.problems());
        assert!(second.problems().is_empty(), "{:?}", second.problems());
        assert!(first.orphans().is_empty() && second.orphans().is_empty());
        check_cache(d);
    }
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
    assert_eq!(a.table(&id).expect("a table").height(), 4);

    a.undo().unwrap();
    let map = a.table(&id).expect("a table");
    assert_eq!(map.height(), 3, "mine went, theirs stayed");
    assert!(!map.rows().contains(&mine));
    assert!(map.rows().contains(&theirs));
    assert!(map.problems().is_empty(), "{:?}", map.problems());
    assert!(map.orphans().is_empty(), "my row's cells went with it");
    check_cache(&a);

    sync(&mut a, &mut b);
    for d in [&a, &b] {
        assert_eq!(d.table(&id).expect("a table").height(), 3);
        check_cache(d);
    }
    assert_eq!(grid(&a, &id), grid(&b, &id));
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

    for d in [&a, &b] {
        let map = d.table(&id).expect("a table");
        assert!(map.problems().is_empty(), "{:?}", map.problems());
        check_cache(d);
    }
    let mut got = texts(&a);
    got.sort();
    assert_eq!(got, ["before", "left", "right"]);
    assert_eq!(texts(&a), texts(&b));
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

    for d in [&a, &b] {
        assert!(!d.tables().contains(&id));
        assert!(d.table(&id).is_none());
        assert!(d.text().contains("still here"));
        check_cache(d);
    }
    assert_eq!(texts(&a), texts(&b));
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
        let (mut a, id) = filled(3, 3);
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

fn filled(rows: usize, cols: usize) -> (Document, TableId) {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), rows, cols).unwrap();
    for r in 0..rows {
        for c in 0..cols {
            type_in(&mut doc, &id, r, c, &format!("r{r}c{c}"));
        }
    }
    (testing::without_history(&mut doc), id)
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

fn agree(a: &Document, b: &Document, id: &TableId) {
    assert_eq!(spans(a, id), spans(b, id), "the replicas derive one grid");
    assert_eq!(texts(a), texts(b), "and hold the same text");
    check_cache(a);
    check_cache(b);
}

#[test]
fn two_overlapping_merges_at_once() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(3, 3);
    for row in 0..3 {
        for col in 0..3 {
            type_in(&mut a, &id, row, col, &format!("{row}{col}"));
        }
    }
    let mut b = a.fork().unwrap();

    let a0 = cell(&a, &id, 0, 0);
    let a1 = cell(&a, &id, 1, 1);
    a.merge_cells(&id, &a0, &a1).unwrap();

    let b0 = cell(&b, &id, 1, 1);
    let b1 = cell(&b, &id, 2, 2);
    b.merge_cells(&id, &b0, &b1).unwrap();

    sync(&mut a, &mut b);

    for d in [&a, &b] {
        let map = d.table(&id).expect("a table");
        assert_eq!((map.height(), map.width()), (3, 3));
        for row in 0..3 {
            for col in 0..3 {
                assert!(map.cell_at(row, col).is_some(), "slot {row},{col}");
            }
        }
        for row in 0..3 {
            for col in 0..3 {
                assert!(
                    d.text().contains(&format!("{row}{col}")),
                    "the text of {row},{col}"
                );
            }
        }
    }
    agree(&a, &b, &id);
}

#[test]
fn a_merge_while_a_peer_deletes_a_row_inside_the_rectangle() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(3, 2);
    for row in 0..3 {
        for col in 0..2 {
            type_in(&mut a, &id, row, col, &format!("{row}{col}"));
        }
    }
    let mut b = a.fork().unwrap();

    let top = cell(&a, &id, 0, 0);
    let bottom = cell(&a, &id, 1, 1);
    a.merge_cells(&id, &top, &bottom).unwrap();

    let rows = b.table(&id).expect("a table").rows().to_vec();
    b.remove_row(&id, &rows[1]).unwrap();

    sync(&mut a, &mut b);

    for d in [&a, &b] {
        let map = d.table(&id).expect("a table");
        assert_eq!(map.height(), 2, "the row went");
        for row in 0..map.height() {
            for col in 0..map.width() {
                assert!(map.cell_at(row, col).is_some(), "slot {row},{col}");
            }
        }
        assert!(d.text().contains("00"), "the survivor's own text");
        assert!(d.text().contains("01"));
    }
    agree(&a, &b, &id);
}

#[test]
fn a_split_while_a_peer_merges_the_same_cell_with_its_neighbor() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut base, id) = with_table(2, 3);
    for row in 0..2 {
        for col in 0..3 {
            type_in(&mut base, &id, row, col, &format!("{row}{col}"));
        }
    }
    let left = cell(&base, &id, 0, 0);
    let mid = cell(&base, &id, 0, 1);
    let right = cell(&base, &id, 0, 2);
    base.merge_cells(&id, &left, &mid).unwrap();
    let mut a = base.fork().unwrap();
    let mut b = a.fork().unwrap();

    a.split_cell(&id, &left).unwrap();
    b.merge_cells(&id, &left, &right).unwrap();

    sync(&mut a, &mut b);

    for d in [&a, &b] {
        let map = d.table(&id).expect("a table");
        assert_eq!((map.height(), map.width()), (2, 3));
        for row in 0..2 {
            for col in 0..3 {
                assert!(map.cell_at(row, col).is_some(), "slot {row},{col}");
            }
        }
        for row in 0..2 {
            for col in 0..3 {
                assert!(
                    d.text().contains(&format!("{row}{col}")),
                    "the text of {row},{col}"
                );
            }
        }
    }
    agree(&a, &b, &id);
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

    for d in [&a, &b] {
        let map = d.table(&id).expect("a table");
        assert_eq!((map.height(), map.width()), (2, 2));
        assert!(
            !map.cell(&left).expect("the cell").is_merged(),
            "the merge is undone"
        );
        assert!(
            d.text().contains("right more"),
            "and the peer's text survived the undo"
        );
        check_cache(d);
    }
    agree(&a, &b, &id);
}

fn two_replicas_of_a_filled_table() -> (Document, Document, TableId) {
    let (mut a, id) = with_table(3, 2);
    for row in 0..3 {
        for col in 0..2 {
            type_in(&mut a, &id, row, col, &format!("{row}{col}"));
        }
    }
    let mut a = testing::without_history(&mut a);
    let b = a.fork().unwrap();
    (a, b, id)
}

#[test]
fn two_replicas_undoing_the_same_row_removal_get_two_rows_back() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, mut b, id) = two_replicas_of_a_filled_table();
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
    let (mut a, mut b, id) = two_replicas_of_a_filled_table();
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
    let (mut a, _, id) = two_replicas_of_a_filled_table();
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

#[test]
fn undo_of_a_row_removal_keeps_the_rows_order_beside_a_teammates_new_row() {
    if !testing::skip_unless_merge() {
        return;
    }
    for mine_first in [true, false] {
        for (at, expected) in [
            (2, ["00 01", "10 11", "t .", "20 21"]),
            (1, ["00 01", "t .", "10 11", "20 21"]),
        ] {
            let (mut a, mut b, id) = two_replicas_of_a_filled_table();
            let row = a.table(&id).unwrap().rows()[1].clone();
            a.remove_row(&id, &row).unwrap();
            b.insert_row(&id, at).unwrap();
            type_in(&mut b, &id, at, 0, "t");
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
fn undo_of_a_row_removal_keeps_the_rows_order_when_a_teammate_removed_the_row_before_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    for mine_first in [true, false] {
        let (mut a, mut b, id) = two_replicas_of_a_filled_table();
        let rows = a.table(&id).unwrap().rows().to_vec();
        a.remove_row(&id, &rows[1]).unwrap();
        b.insert_row(&id, 2).unwrap();
        type_in(&mut b, &id, 2, 0, "t");
        b.remove_row(&id, &rows[0]).unwrap();
        if mine_first {
            sync(&mut a, &mut b);
        } else {
            sync(&mut b, &mut a);
        }
        assert!(a.undo().unwrap());
        assert_eq!(
            shape(&a, &id),
            ["10 11", "t .", "20 21"],
            "mine merged first: {mine_first}"
        );
        assert!(a.validate().is_empty(), "{:?}", a.validate());
        check_cache(&a);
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
