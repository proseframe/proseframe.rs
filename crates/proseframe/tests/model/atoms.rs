use crate::model::common;
use crate::support::schema_with_atoms;

use common::{check_cache, show_atoms, sync};
use proseframe::model::atoms::SENTINEL;
use proseframe::model::testing;
use proseframe::model::{Document, InstanceId, Mark, ModelError, ObjectValue, Payload, builtin};

fn doc() -> Document {
    let mut d = testing::fresh_with_schema(schema_with_atoms(&["citation", "mention"]));
    d.insert(1, "As shown we agree.").unwrap();
    testing::without_history(&mut d)
}

fn cite(text: &str, key: &str) -> Payload {
    Payload::new().with("text", text).with("key", key)
}

#[test]
fn an_atom_is_a_sentinel_a_mark_and_an_object() {
    let mut d = doc();
    let id = d
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();

    assert_eq!(show_atoms(&d), "|As shown\u{fffc} we agree.");
    assert_eq!(d.len(), 20);
    let atom = d.atom(&id).unwrap();
    assert_eq!(atom.position(), Some(9));
    assert_eq!(atom.meta.str("key"), Some("ford21"));
    assert_eq!(atom.fallback_text(), "(Ford 2021)");
    assert_eq!(d.atoms_at(9), vec![id.clone()]);
    assert!(d.is_atom_at(9));
    assert!(!d.is_atom_at(8));
    assert!(d.has_object(&id.stored_name()));
    assert_eq!(id.family(), "citation");
    let runs = d.block_runs(0).unwrap();
    let atom_run = runs.iter().find(|r| r.atom().is_some()).unwrap();
    assert_eq!(atom_run.text, SENTINEL.to_string());
    assert_eq!(atom_run.atom(), Some(&id));
    check_cache(&d);
}

#[test]
fn insert_is_one_undo_entry_that_restores_all_three() {
    let mut d = doc();
    let before = d.spans();
    let id = d
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();
    assert_eq!(d.undo_depth(), 1, "sentinel, mark and object are one entry");

    assert!(d.undo().unwrap());
    assert_eq!(d.spans(), before);
    assert!(d.atom(&id).is_none(), "the object went with the sentinel");
    assert!(!d.has_object(&id.stored_name()));
    assert!(d.atoms().is_empty());
    check_cache(&d);

    assert!(d.redo().unwrap());
    let atom = d.atom(&id).unwrap();
    assert_eq!(atom.position(), Some(9));
    assert_eq!(atom.meta.str("text"), Some("(Ford 2021)"));
    assert_eq!(d.atoms_at(9), vec![id.clone()]);
    check_cache(&d);

    assert!(d.undo().unwrap());
    assert!(d.atom(&id).is_none());
    assert!(d.redo().unwrap());
    assert_eq!(d.atom(&id).unwrap().position(), Some(9));
    assert_eq!(d.atom_meta(&id).unwrap().str("key"), Some("ford21"));
    check_cache(&d);
}

#[test]
fn deleting_the_sentinel_dangles_and_undo_restores_the_atom() {
    let mut d = doc();
    let id = d
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();

    d.close_history();
    d.delete(9..10).unwrap();
    let atom = d.atom(&id).unwrap();
    assert!(atom.is_dangling());
    assert_eq!(atom.meta.str("key"), Some("ford21"), "metadata is kept");
    assert!(d.atoms_at(9).is_empty());
    check_cache(&d);

    assert!(d.undo().unwrap());
    assert_eq!(d.atom(&id).unwrap().position(), Some(9));
    assert_eq!(d.atoms_at(9), vec![id.clone()]);
    check_cache(&d);
}

#[test]
fn remove_atom_takes_the_sentinel_and_the_object() {
    let mut d = doc();
    let id = d
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();
    let with_atom = d.spans();

    d.remove_atom(&id).unwrap();
    assert_eq!(show_atoms(&d), "|As shown we agree.");
    assert!(d.atom(&id).is_none());
    assert!(!d.has_object(&id.stored_name()));
    assert_eq!(d.undo_depth(), 2, "insert, then remove");
    check_cache(&d);

    assert!(d.undo().unwrap());
    assert_eq!(d.spans(), with_atom);
    assert_eq!(d.atom_meta(&id).unwrap().str("key"), Some("ford21"));
    check_cache(&d);

    d.delete(9..10).unwrap();
    assert!(d.atom(&id).unwrap().is_dangling());
    d.remove_atom(&id).unwrap();
    assert!(d.atom(&id).is_none());
    assert!(matches!(
        d.remove_atom(&id),
        Err(ModelError::UnknownAtom(_))
    ));
}

#[test]
fn metadata_is_journalled_and_takes_nested_values() {
    let mut d = doc();
    let id = d
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();

    d.set_atom_meta(&id, "page", 214_i64).unwrap();
    assert_eq!(d.atom_meta(&id).unwrap().int("page"), Some(214));
    assert!(d.undo().unwrap());
    assert_eq!(d.atom_meta(&id).unwrap().get("page"), None);
    assert!(d.redo().unwrap());
    assert_eq!(d.atom_meta(&id).unwrap().int("page"), Some(214));

    d.set_atom_meta(
        &id,
        "authors",
        ObjectValue::List(vec!["Ford".into(), "Katz".into()]),
    )
    .unwrap();
    let meta = d.atom_meta(&id).unwrap();
    assert_eq!(meta.list("authors").map(|a| a.len()), Some(2), "{meta:?}");
    assert_eq!(d.undo_depth(), 3, "each metadata write is one entry");
    assert!(d.undo().unwrap());
    assert_eq!(d.atom_meta(&id).unwrap().get("authors"), None);

    assert!(d.remove_atom_meta(&id, "page").unwrap());
    assert!(!d.remove_atom_meta(&id, "page").unwrap());
    assert!(matches!(
        d.set_atom_meta(&InstanceId::from_parts("citation", "nope"), "x", 1_i64),
        Err(ModelError::UnknownAtom(_))
    ));
    check_cache(&d);
}

#[test]
fn typing_at_either_edge_stays_outside_the_atom() {
    let mut d = doc();
    let id = d
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();

    d.insert(9, "X").unwrap();
    d.insert(11, "Y").unwrap();
    assert_eq!(show_atoms(&d), "|As shownX\u{fffc}Y we agree.");
    assert_eq!(d.atoms_at(10), vec![id.clone()]);
    assert!(
        d.atoms_at(9).is_empty(),
        "the character before is not the atom"
    );
    assert!(d.atoms_at(11).is_empty(), "nor the one after");
    assert_eq!(d.atom(&id).unwrap().range.unwrap().len(), 1);
    check_cache(&d);
}

#[test]
fn an_atom_keeps_the_formatting_around_it_and_can_be_marked() {
    let mut d = doc();
    d.set_mark(1..19, &Mark::flag(builtin::BOLD), true).unwrap();
    let id = d
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();
    let runs = d.block_runs(0).unwrap();
    let run = runs.iter().find(|r| r.atom().is_some()).unwrap();
    assert!(
        run.formatting.contains(&Mark::flag(builtin::BOLD)),
        "a sentinel inside bold text is bold: {run:?}"
    );
    assert_eq!(run.atom(), Some(&id));
    check_cache(&d);
}

#[test]
fn atoms_survive_a_fork_and_a_merge_and_never_share_a_sentinel() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc();
    let mut b = a.fork().unwrap();
    let one = a
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();
    let two = b
        .insert_atom(9, "mention", &Payload::new().with("text", "@kim"))
        .unwrap();
    sync(&mut a, &mut b);

    let atoms = a.atoms();
    assert_eq!(atoms.len(), 2, "{atoms:?}");
    for atom in &atoms {
        let pos = atom.position().expect("both sentinels survive");
        assert_eq!(a.atoms_at(pos).len(), 1, "one atomic mark per sentinel");
        assert_eq!(atom.range.unwrap().len(), 1);
    }
    assert!(a.atom(&one).is_some() && a.atom(&two).is_some());
    assert_eq!(a.atoms(), b.atoms());
    check_cache(&a);
    check_cache(&b);

    assert_eq!(
        a.atom_meta(&two).unwrap().str("text"),
        b.atom_meta(&two).unwrap().str("text")
    );
}

#[test]
fn a_concurrent_insert_at_an_atom_does_not_widen_its_run() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut inside = 0;
    for _ in 0..40 {
        let mut base = doc();
        let mut a = base.fork().unwrap();
        let mut b = base.fork().unwrap();
        let id = a
            .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
            .unwrap();
        b.insert(9, "xy").unwrap();
        sync(&mut a, &mut b);

        for d in [&a, &b] {
            check_cache(d);
            let pos = d.atom(&id).unwrap().position().unwrap();
            let runs = d.block_runs(0).unwrap();
            let marked: Vec<_> = runs.iter().filter(|r| r.atom().is_some()).collect();
            assert_eq!(marked.len(), 1, "one run carries the mark: {runs:?}");
            assert_eq!(
                marked[0].text,
                SENTINEL.to_string(),
                "the atom's run is exactly its sentinel: {runs:?}"
            );
            assert_eq!(marked[0].atom(), Some(&id));
            assert_eq!(marked[0].instances.len(), 1);
            assert_eq!(d.block_text(0).unwrap().matches("xy").count(), 1);
            assert!(!d.is_atom_at(pos - 1));
            assert_eq!(d.atoms_at(pos), vec![id.clone()]);
            assert_eq!(d.atoms(), d.atoms_uncached().unwrap());
        }
        if a.atom(&id).unwrap().position() == Some(11) {
            inside += 1;
        }
    }
    assert!(
        inside > 0,
        "the concurrent insert never landed inside the mark"
    );
}

#[test]
fn undoing_your_own_atom_after_a_merge_leaves_the_others_alone() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut covered_theirs = 0;
    for _ in 0..40 {
        let mut a = doc();
        let mut b = a.fork().unwrap();
        let mine = a
            .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
            .unwrap();
        let theirs = b
            .insert_atom(9, "mention", &Payload::new().with("text", "@kim"))
            .unwrap();
        sync(&mut a, &mut b);
        if a.atom(&theirs).unwrap().position() < a.atom(&mine).unwrap().position() {
            covered_theirs += 1;
        }

        a.undo().unwrap();
        check_cache(&a);
        assert_eq!(a.atom(&mine), None, "the undone atom is gone");
        assert!(!a.has_object(&mine.stored_name()));
        let survivor = a.atom(&theirs).expect("the other replica's atom");
        assert!(!survivor.is_dangling(), "{survivor:?}");
        assert_eq!(survivor.meta.str("text"), Some("@kim"));
        assert_eq!(
            a.atoms_at(survivor.position().unwrap()),
            vec![theirs.clone()]
        );
        assert_eq!(a.block_text(0).unwrap().matches(SENTINEL).count(), 1);
        assert_eq!(a.atoms(), a.atoms_uncached().unwrap());

        a.redo().unwrap();
        check_cache(&a);
        assert_eq!(a.atom(&mine).unwrap().meta.str("key"), Some("ford21"));
        assert!(!a.atom(&theirs).unwrap().is_dangling());
        assert_eq!(a.atoms().len(), 2);
    }
    assert!(
        covered_theirs > 0,
        "the other replica's sentinel was never the covered one"
    );
}

#[test]
fn removing_an_atom_takes_its_mark_off_a_concurrent_sentinel() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut both_ways = 0;
    for _ in 0..40 {
        let mut a = doc();
        let mut b = a.fork().unwrap();
        let mine = a
            .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
            .unwrap();
        let theirs = b
            .insert_atom(9, "mention", &Payload::new().with("text", "@kim"))
            .unwrap();
        sync(&mut a, &mut b);
        if a.atom(&theirs).unwrap().position() < a.atom(&mine).unwrap().position() {
            both_ways += 1;
        }

        a.remove_atom(&mine).unwrap();
        check_cache(&a);
        assert_eq!(a.atom(&mine), None, "the removed atom is gone");
        let survivor = a.atom(&theirs).expect("the other atom");
        assert!(!survivor.is_dangling(), "{survivor:?}");
        assert_eq!(
            a.atoms_at(survivor.position().unwrap()),
            vec![theirs.clone()]
        );
        assert_eq!(a.atoms().len(), 1);
        a.undo().unwrap();
        check_cache(&a);
        assert_eq!(a.atom(&mine).unwrap().meta.str("key"), Some("ford21"));
        assert!(!a.atom(&mine).unwrap().is_dangling());
        assert!(!a.atom(&theirs).unwrap().is_dangling());
    }
    assert!(
        both_ways > 0,
        "the other replica's sentinel was never the covered one"
    );
}

#[test]
fn undo_of_an_insert_keeps_a_concurrent_edit() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc();
    let mut b = a.fork().unwrap();
    let id = a
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();
    b.insert(19, " Indeed.").unwrap();
    sync(&mut a, &mut b);
    assert_eq!(show_atoms(&a), "|As shown\u{fffc} we agree. Indeed.");

    assert!(a.undo().unwrap());
    assert_eq!(show_atoms(&a), "|As shown we agree. Indeed.");
    assert!(a.atom(&id).is_none());
    check_cache(&a);
}

#[test]
fn a_change_names_the_atoms_object() {
    let mut d = doc();
    d.take_changes();
    let id = d
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();
    let changes = d.take_changes();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(!changes[0].objects.is_empty());
    assert_eq!(changes[0].objects.named(), [id.stored_name()]);
    assert!(changes[0].blocks.contains(0));

    d.set_atom_meta(&id, "page", 3_i64).unwrap();
    let changes = d.take_changes();
    assert_eq!(changes[0].objects.named(), [id.stored_name()]);

    d.remove_atom(&id).unwrap();
    let changes = d.take_changes();
    assert!(
        changes
            .iter()
            .any(|c| c.objects.named() == [id.stored_name()])
    );
}

#[test]
fn an_atom_cannot_go_into_an_atom_block() {
    let mut schema = schema_with_atoms(&["citation", "mention"]);
    schema
        .add_block(proseframe::model::BlockSpec::atom("divider"))
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "text").unwrap();
    d.split_block(5, proseframe::model::Block::new("divider"))
        .unwrap();
    assert!(matches!(
        d.insert_atom(6, "citation", &Payload::new()),
        Err(ModelError::AtomBlock(_))
    ));
}

#[test]
fn save_and_load_keep_atoms() {
    if !testing::skip_unless_persist() {
        return;
    }
    let mut d = doc();
    let id = d
        .insert_atom(9, "citation", &cite("(Ford 2021)", "ford21"))
        .unwrap();
    let bytes = d.save().unwrap();
    let loaded = testing::reload(&bytes, schema_with_atoms(&["citation", "mention"])).unwrap();
    assert_eq!(loaded.atoms(), d.atoms());
    assert_eq!(loaded.atom(&id).unwrap().position(), Some(9));
    check_cache(&loaded);

    let plain = testing::reload(&bytes, proseframe::model::Schema::builtin()).unwrap();
    assert!(plain.atoms().is_empty());
    assert!(plain.has_object(&id.stored_name()));
    assert_eq!(
        plain.text().matches(SENTINEL).count(),
        2,
        "root marker + sentinel"
    );
}
