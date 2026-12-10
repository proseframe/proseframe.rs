use std::collections::BTreeMap;

use proseframe::model::testing;
use proseframe::model::{
    Document, InlineFragment, InlineSpec, MarkSpec, ModelError, Payload, Schema,
};

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("reference").atomic())
        .unwrap();
    schema
        .add_inline(InlineSpec::container("note").content("text*").unwrap())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("member")
                .content("reference text*")
                .unwrap(),
        )
        .unwrap();
    schema
}

fn document() -> Document {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "abcd").unwrap();
    testing::without_history(&mut d)
}

fn member() -> InlineFragment {
    InlineFragment::new()
        .atom("reference", Payload::new().with("text", "Smith"))
        .text(", 41")
}

#[test]
fn content_goes_in_as_one_undo_entry() {
    let mut d = document();
    let content = InlineFragment::new()
        .text("see ")
        .inline("member", BTreeMap::new(), member())
        .text(" and ")
        .inline("note", BTreeMap::new(), InlineFragment::new().text("n"));
    assert_eq!(content.len(), 4 + 2 + 5 + 5 + 3);
    let end = d.insert_inline_fragment(3, &content).unwrap();
    assert_eq!(end, 3 + content.len());
    let nodes = d.inline_nodes();
    assert_eq!(nodes.len(), 2);
    assert_eq!((nodes[0].open, nodes[0].close), (7, 13));
    assert!(d.inline_problems().is_empty());
    d.undo().unwrap();
    assert_eq!(d.block_text(0).unwrap(), "abcd");
    assert!(d.inline_nodes().is_empty());
}

#[test]
fn what_a_type_or_its_parent_refuses_is_refused_with_nothing_written() {
    let mut d = document();
    let bad =
        InlineFragment::new().inline("member", BTreeMap::new(), InlineFragment::new().text("x"));
    assert!(matches!(
        d.check_inline_fragment(3, &bad),
        Err(ModelError::InlineContent { .. })
    ));
    assert!(d.insert_inline_fragment(3, &bad).is_err());
    assert_eq!(d.block_text(0).unwrap(), "abcd");
    d.insert_inline_with(
        3,
        "note",
        &BTreeMap::new(),
        &InlineFragment::new().text("xy"),
    )
    .unwrap();
    let inside = 5;
    let node = InlineFragment::new().inline("member", BTreeMap::new(), member());
    assert!(d.check_inline_fragment(inside, &node).is_err());
    assert!(
        d.check_inline_fragment(inside, &InlineFragment::new().text("z"))
            .is_ok()
    );
    assert_eq!(
        d.insert_inline_fragment(inside, &InlineFragment::new())
            .unwrap(),
        inside
    );
}

#[test]
fn a_node_keeps_its_id_only_where_no_token_of_it_stands() {
    let mut d = document();
    let id = d
        .insert_inline_with(
            3,
            "note",
            &BTreeMap::new(),
            &InlineFragment::new().text("x"),
        )
        .unwrap();
    let again = InlineFragment::new().inline_with_id(
        id.instance(),
        "note",
        BTreeMap::new(),
        InlineFragment::new().text("y"),
    );
    d.insert_inline_fragment(1, &again).unwrap();
    let nodes = d.inline_nodes();
    assert_eq!(nodes.len(), 2);
    assert_ne!(nodes[0].id, id);
    assert_eq!(nodes[1].id, id);
    let node = d.inline(&id).unwrap();
    d.delete(node.range()).unwrap();
    let twice = again.clone().item(again.items()[0].clone());
    d.insert_inline_fragment(1, &twice).unwrap();
    let kept: Vec<_> = d
        .inline_nodes()
        .into_iter()
        .filter(|n| n.id == id)
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(d.inline_nodes().len(), 3);
}
