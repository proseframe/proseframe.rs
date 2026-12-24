use proseframe::store::automerge::AutomergeStore;

use crate::conformance::sweep_seeds;

conformance!(AutomergeStore::new());

#[test]
#[ignore = "a long sweep; the shared case runs a short one"]
fn random_scripts_sweep() {
    let mut store = AutomergeStore::new();
    proseframe::store::testing::random_scripts(&mut store, sweep_seeds(), 400);
}

#[test]
fn automerge_gives_the_pinned_answers() {
    let failed = crate::pinned::failures(crate::pinned::CASES, &|| Box::new(AutomergeStore::new()));
    assert!(failed.is_empty(), "{failed:?}");
}

mod pinned {
    use proseframe::adapter::store::{Side, Store};
    use proseframe::store::automerge::AutomergeStore;
    use proseframe::store::testing::{layout, text};

    #[test]
    fn a_before_cursor_on_the_deleted_tail_walks_back_to_a_survivor() {
        let mut store = AutomergeStore::new();
        let store: &mut dyn Store = &mut store;
        layout(store);
        store.insert_text(1, "abcd").unwrap();
        store.commit();
        let d = store.cursor_at(4, Side::Before).unwrap();
        store.delete(2, 3).unwrap();
        assert_eq!(text(store), "\u{fffc}a");
        assert_eq!(store.position(&d), Ok(1), "back through c and b to a");
        store.insert_text(2, "XY").unwrap();
        assert_eq!(
            store.position(&d),
            Ok(1),
            "text typed later in between does not count"
        );
    }
}
