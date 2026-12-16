use proseframe::store::yrs::YrsStore;

use crate::conformance::sweep_seeds;

fn checked() -> YrsStore {
    proseframe::store::yrs::set_cache_check(true);
    YrsStore::new()
}

conformance!(checked());

#[test]
fn random_scripts_follow_the_rule_beside_deleted_text() {
    let mut store = checked();
    proseframe::store::testing::random_scripts_by_the_rule(&mut store, 1..13, 150);
}

#[test]
#[ignore = "a long sweep; the shared case runs a short one"]
fn random_scripts_sweep() {
    let mut store = YrsStore::new();
    proseframe::store::testing::random_scripts_by_the_rule(&mut store, sweep_seeds(), 400);
}

#[test]
#[ignore = "a long sweep; the shared case runs a short one"]
fn random_merges_sweep() {
    let mut store = YrsStore::new();
    proseframe::store::testing::random_merges(&mut store, sweep_seeds(), 150);
}
