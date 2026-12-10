use crate::model::common;

use common::check_cache;
use common::failing::FailingStore;
use proseframe::model::{BlockType, Document, Schema, testing};

#[test]
fn a_merge_answered_as_a_reset_is_read_again_whole() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (store, switch) = FailingStore::new(testing::fresh_store());
    let mut a = Document::with_store(Box::new(store), Schema::builtin()).unwrap();
    a.insert(1, "one").unwrap();
    a.split_block(4, BlockType::Paragraph).unwrap();
    a.insert(5, "two").unwrap();
    let mut b = a.fork().unwrap();
    b.insert(8, " more").unwrap();
    b.split_block(1, BlockType::Heading { level: 1 }).unwrap();
    a.insert(1, "A").unwrap();
    a.take_changes();

    switch.reset_merges();
    a.merge(&mut b).unwrap();

    b.merge(&mut a).unwrap();
    assert_eq!(a.text(), b.text());
    assert_eq!(a.spans(), b.spans());
    check_cache(&a);
    let changes = a.take_changes();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(changes[0].structure_changed, "{changes:?}");
    assert_eq!(changes[0].blocks.start, 0);
    assert_eq!(changes[0].blocks.end, a.block_count());

    a.insert(2, "x").unwrap();
    check_cache(&a);
    let changes = a.take_changes();
    assert_eq!(changes.len(), 1);
    assert!(!changes[0].structure_changed);
}
