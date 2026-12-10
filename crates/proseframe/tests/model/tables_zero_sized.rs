use crate::model::common;

use common::tables::{texts, type_in, with_table};
use common::{check_cache, sync};
use proseframe::model::testing;

#[test]
fn a_row_inserted_while_a_peer_removes_the_table() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(2, 2);
    type_in(&mut a, &id, 0, 0, "kept");
    let mut b = a.fork().unwrap();

    a.insert_row(&id, 1).unwrap();
    b.remove_table(&id).unwrap();
    sync(&mut a, &mut b);

    for d in [&a, &b] {
        assert!(!d.tables().contains(&id), "the object went");
        assert!(
            d.table(&id).is_none(),
            "and `table()` agrees with `tables()`"
        );
        check_cache(d);
    }
    assert_eq!(texts(&a), texts(&b));
}

#[test]
fn a_cell_left_by_a_removed_table_is_reported_as_an_orphan() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(2, 2);
    let mut b = a.fork().unwrap();

    let index = b
        .table(&id)
        .expect("a table")
        .cell_at(1, 1)
        .expect("in the grid")
        .blocks[0];
    let info = b.block(index).expect("a block");
    let at = info.text_range().end;
    let same = info.block.clone();
    b.split_block(at, same).unwrap();
    b.insert(at + 1, "orphaned words").unwrap();

    a.remove_table(&id).unwrap();
    sync(&mut a, &mut b);

    for d in [&a, &b] {
        assert!(
            (0..d.block_count()).any(|i| d.block_text(i).as_deref() == Some("orphaned words")),
            "the text is still in the document"
        );
        let Some(map) = d.table(&id) else { continue };
        let orphans = map.orphans();
        assert_eq!(
            orphans.len(),
            1,
            "a zero-sized grid still reports the cells it could not place"
        );
        assert!(
            orphans[0]
                .blocks
                .iter()
                .any(|&i| d.block_text(i).as_deref() == Some("orphaned words")),
            "and says where their text is"
        );
        check_cache(d);
    }
}

#[test]
fn remove_table_takes_the_cells_of_a_zero_sized_table() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, id) = with_table(2, 2);
    let mut b = a.fork().unwrap();
    let mut c = a.fork().unwrap();

    let index = c
        .table(&id)
        .expect("a table")
        .cell_at(0, 0)
        .expect("in the grid")
        .blocks[0];
    let info = c.block(index).expect("a block");
    let at = info.text_range().end;
    let same = info.block.clone();
    c.split_block(at, same).unwrap();
    c.insert(at + 1, "stranded").unwrap();

    let rows = a.table(&id).expect("a table").rows().to_vec();
    a.remove_row(&id, &rows[0]).unwrap();
    b.remove_row(&id, &rows[1]).unwrap();
    sync(&mut a, &mut b);
    sync(&mut a, &mut c);

    assert_eq!(a.table(&id).expect("a table").height(), 0, "zero-sized");

    a.remove_table(&id).unwrap();
    for i in 0..a.block_count() {
        let block = a.block(i).expect("a block").block;
        assert!(
            block.cell_table().is_none(),
            "block {i} still names a table that is gone: {block:?}"
        );
    }
}
