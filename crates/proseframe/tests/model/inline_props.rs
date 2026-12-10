use crate::model::common::inline as inline_common;

use crate::model::proptest_config as props;

use inline_common::{attrs, check_inline, schema};
use props::edits::{self, Edit as Op, Step};
use proptest::prelude::*;
use proseframe::model::testing;
use proseframe::model::{BlockType, Document, InstanceId, TokenRole};

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (any::<u8>(), 1..4u8).prop_map(|(pos, len)| Op::Insert { pos, len }),
        2 => (any::<u8>(), 1..5u8).prop_map(|(start, len)| Op::Delete { start, len }),
        1 => any::<u8>().prop_map(|pos| Op::Split { pos, kind: 0 }),
        1 => any::<u8>().prop_map(|which| Op::Join { which }),
        3 => (any::<u8>(), any::<u8>()).prop_map(|(pos, family)| Op::InsertInline { pos, family }),
        3 => (any::<u8>(), 0..8u8, any::<u8>())
            .prop_map(|(start, len, family)| Op::WrapInline { start, len, family }),
        2 => (any::<u8>(), any::<u8>()).prop_map(|(which, how)| Op::Repair { which, how }),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(which, value)| Op::SetAttrs { which, value }),
        1 => any::<u8>().prop_map(|pos| Op::InsertRef { pos }),
        2 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

fn check(d: &Document, restored: Option<&InstanceId>) {
    check_inline(d);
    if let Some(id) = restored {
        let node = d.inline(id);
        assert!(
            node.is_some(),
            "a restore left {id} broken: {:?}",
            d.inline_problems()
        );
    }
    for node in d.inline_nodes() {
        for (pos, role) in [(node.open, TokenRole::Open), (node.close, TokenRole::Close)] {
            assert_eq!(d.inline_token_at(pos).map(|t| t.role), Some(role));
        }
    }
}

fn edit(d: &mut Document, letter: char, op: &Op) {
    let restored = edits::restores(d, op);
    edits::apply(d, letter, op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
    check(d, restored.as_ref());
}

fn edits_on_two_replicas(steps: &[Step]) {
    let mut a = testing::fresh_with_schema(schema());
    a.insert(1, "aaaa").unwrap();
    edits::on_two_replicas(a, steps, edit, |a, b| {
        assert_eq!(a.inline_nodes(), b.inline_nodes());
        assert_eq!(a.inline_problems(), b.inline_problems());
        check(a, None);
        check(b, None);
    });
}

fn undo_everything(ops: &[Op]) {
    let mut setup = testing::fresh_with_schema(schema());
    setup.insert(1, "one two three").unwrap();
    setup.wrap_inline(5..8, "footnote", &attrs(&[])).unwrap();
    setup.split_block(11, BlockType::Paragraph).unwrap();
    let mut d = testing::without_history(&mut setup);
    let state = |d: &Document| (d.spans(), d.inline_nodes(), d.object_names());
    let start = state(&d);
    edits::undone_to_the_start(&mut d, ops, |d, op| edit(d, 'a', op), |d| check(d, None));
    assert_eq!(state(&d), start);
    assert!(d.inline_problems().is_empty());
}

proptest! {
    #![proptest_config(props::config(200))]

    #[test]
    fn random_inline_edits_on_two_replicas(steps in edits::steps(op(), 1..40)) {
        edits_on_two_replicas(&steps);
    }
}

proptest! {
    #![proptest_config(props::config(200))]

    #[test]
    fn undoing_every_inline_edit_restores_the_start(ops in prop::collection::vec(op(), 1..25)) {
        undo_everything(&ops);
    }
}
