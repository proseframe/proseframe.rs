#![allow(dead_code)]
#![allow(unreachable_pub)]

pub(crate) use crate::support::attrs;
use proseframe::model::testing;
use proseframe::model::{
    AttrKind, AttrSpec, Document, InlineSpec, MarkSpec, Range, Schema, TokenRole,
};

pub fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_inline(
            InlineSpec::container("footnote")
                .attr(AttrSpec::new("label", AttrKind::Str).with_default("")),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("group")
                .attr(AttrSpec::new("style", AttrKind::Str).with_default(""))
                .attr(AttrSpec::new("prefix", AttrKind::Str).with_default("")),
        )
        .unwrap();
    schema.add_inline(InlineSpec::container("member")).unwrap();
    schema.add_mark(MarkSpec::flag("ref").atomic()).unwrap();
    schema
}

pub fn doc_with(text: &str) -> Document {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, text).unwrap();
    testing::without_history(&mut d)
}

pub fn show(d: &Document) -> String {
    let mut out = String::new();
    for block in d.blocks() {
        out.push('|');
        let text = d.block_text(block.index).unwrap_or_default();
        for (k, ch) in text.chars().enumerate() {
            let pos = block.range.start + 1 + k;
            match d.inline_token_at(pos) {
                Some(token) if !token.paired => out.push('¦'),
                Some(token) if token.role == TokenRole::Open => out.push('['),
                Some(_) => out.push(']'),
                None if d.is_atom_at(pos) => out.push('◆'),
                None => out.push(ch),
            }
        }
    }
    out
}

pub fn check_inline(d: &Document) {
    super::check_cache(d);
    let nodes = d.inline_nodes();
    assert_eq!(
        nodes,
        d.inline_nodes_uncached().unwrap(),
        "inline tree out of sync"
    );
    assert_eq!(
        d.inline_problems(),
        d.inline_problems_uncached().unwrap(),
        "inline problems out of sync"
    );
    for node in &nodes {
        assert_eq!(d.inline(&node.id).as_ref(), Some(node));
        let open = d.inline_token_at(node.open).expect("an open token");
        let close = d.inline_token_at(node.close).expect("a close token");
        assert_eq!((open.role, open.paired), (TokenRole::Open, true));
        assert_eq!((close.role, close.paired), (TokenRole::Close, true));
        assert_eq!((&open.id, &close.id), (&node.id, &node.id));
        assert!(node.open < node.close);
        assert_eq!(d.block_at(node.open).index, node.block);
        assert_eq!(d.block_at(node.close).index, node.block);
        match &node.parent {
            Some(parent) => {
                let parent = d.inline(parent).expect("a parent that is a node");
                assert!(parent.open < node.open && node.close < parent.close);
                assert_eq!(node.depth, parent.depth + 1);
            }
            None => assert_eq!(node.depth, 0),
        }
        assert_eq!(d.inline_at(node.open + 1).first(), Some(node));
    }
    for (a, b) in nodes.iter().zip(nodes.iter().skip(1)) {
        assert!(a.open < b.open, "in document order");
    }
    let len = d.len();
    let step = (len / 48).max(1);
    for from in (0..=len).step_by(step) {
        for to in (from..=len).step_by(step) {
            let want: Vec<_> = nodes
                .iter()
                .filter(|n| (from..to).contains(&n.open))
                .cloned()
                .collect();
            assert_eq!(
                d.inline_nodes_in(Range::new(from, to)),
                want,
                "nodes opened in {from}..{to}"
            );
        }
    }
    for problem in d.inline_problems() {
        assert!(d.inline(&problem.id).is_none());
        for pos in [problem.open, problem.close].into_iter().flatten() {
            let token = d.inline_token_at(pos).expect("a reported token stands");
            assert!(!token.paired);
            assert_eq!(token.id, problem.id);
        }
    }
}
