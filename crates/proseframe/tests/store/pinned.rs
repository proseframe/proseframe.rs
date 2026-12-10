use std::panic::{AssertUnwindSafe, catch_unwind};

use proseframe::adapter::store::{At, Expand, Kind, Side, Store};
use proseframe::store::testing::{ConformanceCase, effective, layout, paragraph, text};
use proseframe::store::{Scalar, Value};

pub(crate) fn failures(
    cases: &[(&'static str, ConformanceCase)],
    make: &dyn Fn() -> Box<dyn Store>,
) -> Vec<&'static str> {
    cases
        .iter()
        .filter(|(_, case)| {
            let mut store = make();
            catch_unwind(AssertUnwindSafe(|| case(store.as_mut()))).is_err()
        })
        .map(|(name, _)| *name)
        .collect()
}

pub(crate) const CASES: &[(&str, ConformanceCase)] = &[
    (
        "where_the_run_meets_the_clearing_the_run_decides",
        where_the_run_meets_the_clearing_the_run_decides,
    ),
    (
        "text_appended_at_a_deleted_runs_place_counts_before_it",
        text_appended_at_a_deleted_runs_place_counts_before_it,
    ),
    (
        "an_insert_at_a_deleted_place_does_not_capture_the_cursor",
        an_insert_at_a_deleted_place_does_not_capture_the_cursor,
    ),
    (
        "abandon_restores_what_it_deleted_under_the_same_ids",
        abandon_restores_what_it_deleted_under_the_same_ids,
    ),
];

fn where_the_run_meets_the_clearing_the_run_decides(store: &mut dyn Store) {
    layout(store);
    let on = || Some(Scalar::Bool(true));
    let base = store.len() + 1;
    store.insert_block(store.len(), &paragraph()).unwrap();
    store.insert_text(base, "-hello-").unwrap();
    store
        .mark(base + 1..base + 6, "bold", on(), Expand::After)
        .unwrap();
    store
        .mark(base + 4..base + 6, "bold", None, Expand::None)
        .unwrap();
    store.insert_text(base + 4, "X").unwrap();
    let probe = effective(&store.marks_at(base + 4)).get("bold").cloned();
    assert_eq!(probe, on(), "where the run meets the clearing");
}

fn text_appended_at_a_deleted_runs_place_counts_before_it(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "hello").unwrap();
    let e = store.cursor_at(2, Side::After).unwrap();
    store.delete(2, 1).unwrap();
    store.delete(2, 2).unwrap();
    store.delete(2, 1).unwrap();
    assert_eq!(store.position(&e), Ok(2), "nothing follows: the end");
    store.insert_text(2, "Z").unwrap();
    assert_eq!(
        store.position(&e),
        Ok(3),
        "text appended after the deleted run's place counts as before it"
    );
}

fn an_insert_at_a_deleted_place_does_not_capture_the_cursor(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "hello").unwrap();
    let e = store.cursor_at(2, Side::After).unwrap();
    store.delete(2, 1).unwrap();
    store.insert_text(2, "Q").unwrap();
    assert_eq!(text(store), "\u{fffc}hQllo");
    assert_eq!(store.position(&e), Ok(3), "the l, not the Q");
}

fn abandon_restores_what_it_deleted_under_the_same_ids(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "hello").unwrap();
    store.put(&l.meta, "keep", Scalar::from("yes")).unwrap();
    let rows = store.put_object(&l.objects, "rows", Kind::List).unwrap();
    let kept = store.list_insert(&rows, 0, Scalar::from("r0")).unwrap();
    store.commit();
    let c = store.cursor_at(3, Side::After).unwrap();

    store.insert_text(1, "XX").unwrap();
    store
        .mark(1..4, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.insert_block(4, &paragraph()).unwrap();
    store.delete(6, 2).unwrap();
    store.put(&l.meta, "keep", Scalar::from("no")).unwrap();
    store.put(&l.meta, "extra", Scalar::Int(1)).unwrap();
    let sub = store.put_object(&l.meta, "sub", Kind::Map).unwrap();
    store.put(&sub, "k", Scalar::Null).unwrap();
    store.list_insert(&rows, 1, Scalar::from("r1")).unwrap();
    store.delete_key(&rows, At::Index(0)).unwrap();
    store.delete_key(&l.objects, At::Key("rows")).unwrap();
    store
        .put_tree(&l.objects, "t", &Value::List(vec![Value::from(1i64)]))
        .unwrap();

    store.abandon();
    assert_eq!(store.list_ids(&rows), vec![kept]);
    assert_eq!(store.position(&c), Ok(3));
}
