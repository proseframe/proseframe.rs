use crate::model::common;

use crate::model::proptest_config as props;

use common::{TAG, meta, tags};
use props::edits::{self, Edit as Op, Step};
use proptest::prelude::*;
use proseframe::model::atoms::SENTINEL;
use proseframe::model::testing;
use proseframe::model::{
    BlockType, Document, InstanceKind, Mark, MarkSpec, Payload, Schema, Span, builtin,
};

fn prop_schema() -> Schema {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag(TAG).annotated()).unwrap();
    schema
        .add_mark(MarkSpec::flag("citation").atomic())
        .unwrap();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    schema
}

fn prop_doc() -> Document {
    testing::fresh_with_schema(prop_schema())
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (any::<u8>(), 1..6u8).prop_map(|(pos, len)| Op::Insert { pos, len }),
        2 => (any::<u8>(), 1..8u8).prop_map(|(start, len)| Op::Delete { start, len }),
        2 => (any::<u8>(), 0..4u8).prop_map(|(pos, kind)| Op::Split { pos, kind }),
        1 => any::<u8>().prop_map(|which| Op::Join { which }),
        1 => (any::<u8>(), 0..4u8).prop_map(|(which, kind)| Op::SetBlockType { which, kind }),
        2 => (any::<u8>(), 1..10u8, any::<bool>(), any::<bool>())
            .prop_map(|(start, len, bold, on)| Op::Format { start, len, bold, on }),
        2 => (any::<u8>(), 1..10u8, 0..4u8)
            .prop_map(|(start, len, label)| Op::Tag { start, len, label }),
        1 => any::<u8>().prop_map(|which| Op::Untag { which }),
        3 => (any::<u8>(), any::<bool>(), any::<u8>())
            .prop_map(|(pos, family, key)| Op::InsertAtom { pos, family, key }),
        1 => any::<u8>().prop_map(|which| Op::RemoveAtom { which }),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(which, value)| Op::SetAtomMeta { which, value }),
        2 => (any::<u8>(), 1..10u8, any::<u8>())
            .prop_map(|(start, len, body)| Op::Annotate { start, len, body }),
        1 => any::<u8>().prop_map(|which| Op::RemoveAnnotation { which }),
        2 => (any::<u8>(), any::<u8>())
            .prop_map(|(which, value)| Op::SetAnnotationPayload { which, value }),
        1 => any::<u8>().prop_map(|which| Op::RemoveAnnotationPayload { which }),
        3 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

fn count(d: &Document, ch: char) -> usize {
    d.text().chars().filter(|&c| c == ch).count()
}

fn check_no_ghost_atoms(d: &Document) {
    for atom in d.atoms() {
        if atom.range.is_some() {
            assert!(
                d.has_object(&atom.id.stored_name()),
                "an atom with a range has its metadata object: {atom:?}"
            );
        }
    }
}

fn check_invariants(d: &Document) {
    props::whole::document(d).unwrap();
    let spans = d.spans();
    let mut claimed: Vec<usize> = Vec::new();
    let text: Vec<char> = d.text().chars().collect();
    for atom in d.atoms() {
        let Some(range) = atom.range else { continue };
        assert_eq!(range.len(), 1, "an atom is one character: {atom:?}");
        assert!(range.start >= 1 && range.end <= d.len(), "{atom:?}");
        assert_eq!(
            text.get(range.start).copied(),
            Some(SENTINEL),
            "an atom stands on a sentinel: {atom:?}"
        );
        assert!(
            !claimed.contains(&range.start),
            "two atoms claim position {}: {atom:?}",
            range.start
        );
        claimed.push(range.start);
        assert_eq!(
            d.atoms_at(range.start),
            vec![atom.id.clone()],
            "the sentinel answers exactly its own atom"
        );
        let runs = d.block_runs(d.block_at(range.start).index).unwrap();
        let marked: Vec<_> = runs
            .iter()
            .filter(|run| run.atom() == Some(&atom.id))
            .collect();
        assert_eq!(
            marked.len(),
            1,
            "one run carries the atom: {atom:?} {runs:?}"
        );
        assert_eq!(
            marked[0].text,
            SENTINEL.to_string(),
            "an atom's run is exactly its sentinel: {atom:?} {runs:?}"
        );
        assert_eq!(
            marked[0].of_kind(InstanceKind::Atomic).count(),
            1,
            "an atom's run carries no other atom: {atom:?} {runs:?}"
        );
    }
    assert_eq!(
        d.atoms(),
        d.atoms_uncached().unwrap(),
        "the cached atoms are the ones a fresh read gives"
    );
    for app in tags(d) {
        if let Some(range) = &app.range {
            assert!(
                range.start < range.end,
                "non-dangling range is non-empty: {app:?}"
            );
            assert!(range.end <= d.len(), "range within document: {app:?}");
            assert!(
                range.start >= 1,
                "range never covers the root marker: {app:?}"
            );
            let covered = spans
                .iter()
                .any(|s| matches!(s, Span::Text(run) if run.annotations().any(|a| *a == app.id)));
            assert!(covered, "non-dangling tag must show up in spans: {app:?}");
        }
    }
}

fn edits_on_two_replicas(steps: &[Step]) {
    let mut a = prop_doc();
    a.insert(1, "aaaa").unwrap();
    let edit = |d: &mut Document, mine: char, op: &Op| {
        let theirs = if mine == 'a' { 'b' } else { 'a' };
        let theirs_before = count(d, theirs);
        edits::apply(d, mine, op).unwrap();
        if matches!(op, Op::Undo) {
            assert!(
                count(d, theirs) >= theirs_before,
                "undo removed the other replica's text"
            );
        }
        check_invariants(d);
    };
    edits::on_two_replicas(a, steps, edit, |a, b| {
        assert_eq!(tags(a).len(), tags(b).len());
        assert_eq!(a.atoms(), b.atoms());
        check_invariants(a);
        check_invariants(b);
    });
}

fn undo_everything(ops: &[Op]) {
    let mut setup = prop_doc();
    setup.insert(1, "aaaa").unwrap();
    setup
        .split_block(3, BlockType::Heading { level: 1 })
        .unwrap();
    setup.annotate(1..3, &meta("label-x", "prop")).unwrap();
    setup
        .set_mark(3..5, &Mark::flag(builtin::BOLD), true)
        .unwrap();
    setup
        .insert_atom(2, "citation", &Payload::new().with("text", "[c]"))
        .unwrap();
    let mut d = testing::without_history(&mut setup);
    let state = |d: &Document| (d.spans(), tags(d), d.atoms(), d.object_names());
    let initial = state(&d);
    let check = |d: &Document| {
        check_invariants(d);
        check_no_ghost_atoms(d);
    };
    let edit = |d: &mut Document, op: &Op| {
        edits::apply(d, 'a', op).unwrap();
        check(d);
    };
    edits::undone_to_the_start(&mut d, ops, edit, check);
    assert_eq!(state(&d), initial);
}

fn save_and_load(ops: &[Op], more: &[Op]) {
    if !testing::skip_unless_persist() || !testing::skip_unless_merge() {
        return;
    }
    let mut d = prop_doc();
    d.insert(1, "aaaa").unwrap();
    for op in ops {
        edits::apply(&mut d, 'a', op).unwrap();
    }
    let bytes = d.save().unwrap();
    let mut loaded = testing::reload(&bytes, prop_schema()).unwrap();
    assert_eq!(loaded.id(), d.id());
    if d.validate().is_empty() {
        assert_eq!(loaded.spans(), d.spans());
    } else {
        assert_eq!(loaded.validate(), vec![]);
        assert_eq!(loaded.text(), d.text());
    }
    assert_eq!(loaded.annotations(), d.annotations());
    assert_eq!(loaded.atoms(), d.atoms());
    check_invariants(&loaded);

    for op in more {
        edits::apply(&mut loaded, 'b', op).unwrap();
        check_invariants(&loaded);
    }
    d.merge(&mut loaded).unwrap();
    loaded.merge(&mut d).unwrap();
    assert_eq!(loaded.spans(), d.spans());
    check_invariants(&d);
    check_invariants(&loaded);
}

proptest! {
    #![proptest_config(props::config(300))]

    #[test]
    fn random_edits_on_two_replicas(steps in edits::steps(op(), 1..40)) {
        edits_on_two_replicas(&steps);
    }
}

proptest! {
    #![proptest_config(props::config(300))]

    #[test]
    fn undoing_everything_restores_initial_state(ops in prop::collection::vec(op(), 1..25)) {
        undo_everything(&ops);
    }
}

proptest! {
    #![proptest_config(props::config(100))]

    #[test]
    fn save_load_round_trips(ops in prop::collection::vec(op(), 1..20), more in prop::collection::vec(op(), 0..5)) {
        save_and_load(&ops, &more);
    }
}

const MERGE: Step = Step::Merge;

fn a(op: Op) -> Step {
    Step::Edit {
        replica_a: true,
        op,
    }
}

fn b(op: Op) -> Step {
    Step::Edit {
        replica_a: false,
        op,
    }
}

#[test]
fn edits_on_two_replicas_it_once_failed_on_converge() {
    let cases: Vec<Vec<Step>> = vec![
        vec![b(Op::Delete { start: 0, len: 1 }), b(Op::Undo)],
        vec![
            a(Op::Delete { start: 252, len: 7 }),
            MERGE,
            b(Op::Split { pos: 194, kind: 1 }),
            a(Op::Insert { pos: 194, len: 3 }),
            b(Op::Untag { which: 93 }),
            a(Op::Tag {
                start: 155,
                len: 1,
                label: 0,
            }),
            MERGE,
            a(Op::Join { which: 246 }),
            MERGE,
            a(Op::Tag {
                start: 64,
                len: 5,
                label: 1,
            }),
            b(Op::Undo),
            MERGE,
            a(Op::Undo),
            a(Op::Insert { pos: 204, len: 3 }),
            a(Op::Split { pos: 168, kind: 1 }),
            a(Op::Delete { start: 180, len: 3 }),
            a(Op::Undo),
            a(Op::Untag { which: 219 }),
            a(Op::Undo),
            b(Op::Undo),
            a(Op::Insert { pos: 15, len: 1 }),
            MERGE,
            b(Op::Split { pos: 236, kind: 1 }),
            MERGE,
            a(Op::Undo),
            b(Op::Join { which: 227 }),
        ],
        vec![
            b(Op::Split { pos: 0, kind: 0 }),
            b(Op::Delete { start: 168, len: 4 }),
            b(Op::Insert { pos: 0, len: 1 }),
            b(Op::Undo),
            a(Op::Insert { pos: 0, len: 1 }),
            b(Op::Insert { pos: 223, len: 1 }),
            a(Op::Tag {
                start: 0,
                len: 5,
                label: 0,
            }),
            b(Op::Delete { start: 0, len: 1 }),
            b(Op::Insert { pos: 152, len: 1 }),
            b(Op::Delete { start: 3, len: 1 }),
            b(Op::Insert { pos: 0, len: 1 }),
            b(Op::Undo),
            MERGE,
            b(Op::Undo),
            b(Op::Undo),
        ],
        vec![
            b(Op::Insert { pos: 0, len: 2 }),
            b(Op::Delete { start: 0, len: 2 }),
            b(Op::InsertAtom {
                pos: 0,
                family: false,
                key: 0,
            }),
            a(Op::RemoveAtom { which: 0 }),
            b(Op::Insert { pos: 0, len: 3 }),
            MERGE,
            b(Op::Insert { pos: 0, len: 2 }),
            b(Op::InsertAtom {
                pos: 0,
                family: false,
                key: 0,
            }),
            a(Op::RemoveAtom { which: 0 }),
            b(Op::Delete { start: 12, len: 7 }),
            b(Op::Undo),
        ],
    ];
    for steps in &cases {
        edits_on_two_replicas(steps);
    }
}

#[test]
fn edits_it_once_failed_on_undo_back_to_the_start() {
    let cases: Vec<Vec<Op>> = vec![
        vec![
            Op::Insert { pos: 15, len: 5 },
            Op::Delete { start: 58, len: 5 },
            Op::Split { pos: 38, kind: 0 },
            Op::Insert { pos: 0, len: 1 },
            Op::Undo,
            Op::Delete { start: 63, len: 4 },
        ],
        vec![
            Op::Insert { pos: 183, len: 1 },
            Op::Insert { pos: 151, len: 1 },
        ],
        vec![
            Op::SetBlockType { which: 5, kind: 0 },
            Op::Delete { start: 79, len: 2 },
        ],
        vec![
            Op::InsertAtom {
                pos: 3,
                family: false,
                key: 0,
            },
            Op::Split { pos: 5, kind: 0 },
            Op::Undo,
            Op::InsertAtom {
                pos: 8,
                family: false,
                key: 0,
            },
            Op::InsertAtom {
                pos: 0,
                family: false,
                key: 0,
            },
            Op::InsertAtom {
                pos: 0,
                family: false,
                key: 0,
            },
            Op::Delete { start: 30, len: 2 },
            Op::Insert { pos: 0, len: 3 },
            Op::SetBlockType { which: 49, kind: 0 },
            Op::Split { pos: 166, kind: 0 },
        ],
    ];
    for ops in &cases {
        undo_everything(ops);
    }
}

#[test]
fn documents_it_once_failed_on_save_and_load_as_they_are() {
    let cases: Vec<(Vec<Op>, Vec<Op>)> = vec![
        (
            vec![
                Op::Delete { start: 63, len: 1 },
                Op::Join { which: 0 },
                Op::Split { pos: 89, kind: 0 },
                Op::Split { pos: 211, kind: 1 },
            ],
            vec![],
        ),
        (
            vec![
                Op::Insert { pos: 0, len: 1 },
                Op::Format {
                    start: 133,
                    len: 2,
                    bold: false,
                    on: true,
                },
                Op::Tag {
                    start: 91,
                    len: 1,
                    label: 0,
                },
                Op::Delete { start: 6, len: 3 },
                Op::Delete { start: 78, len: 2 },
                Op::Insert { pos: 0, len: 1 },
                Op::Insert { pos: 0, len: 1 },
                Op::Insert { pos: 0, len: 1 },
                Op::Insert { pos: 0, len: 1 },
                Op::Insert { pos: 0, len: 1 },
            ],
            vec![],
        ),
    ];
    for (ops, more) in &cases {
        save_and_load(ops, more);
    }
}
