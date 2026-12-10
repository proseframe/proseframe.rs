use crate::model::common;

use common::{check_cache, doc_with, r, show};
use proseframe::model::testing;
use proseframe::model::{
    Block, BlockType, ListKind, ModelError, PositionedBlock, SchemaError, Span, builtin,
};

#[test]
fn block_types_round_trip_through_attributes() {
    if !testing::skip_unless_persist() {
        return;
    }
    let mut d = doc_with("a");
    let kinds = [
        BlockType::Heading { level: 1 },
        BlockType::Heading { level: 6 },
        BlockType::bullet(0),
        BlockType::bullet(1),
        BlockType::bullet(2),
        BlockType::bullet(3),
        BlockType::ordered(0),
        BlockType::ordered(1),
        BlockType::ordered(2),
        BlockType::Blockquote,
        BlockType::CodeBlock,
        BlockType::Paragraph,
    ];
    for (i, kind) in kinds.iter().enumerate() {
        d.split_block(d.len(), kind.clone()).unwrap();
        assert_eq!(d.block(i + 1).unwrap().block, Block::from(kind));
    }
    check_cache(&d);
    let reloaded =
        testing::reload(&d.save().unwrap(), proseframe::model::Schema::builtin()).unwrap();
    for (i, kind) in kinds.iter().enumerate() {
        assert_eq!(reloaded.block(i + 1).unwrap().block, Block::from(kind));
    }
    assert!(matches!(
        BlockType::heading(7),
        Err(ModelError::Schema(SchemaError::InvalidAttr { .. }))
    ));
    assert!(matches!(
        d.split_block(1, BlockType::Heading { level: 0 }),
        Err(ModelError::Schema(SchemaError::InvalidAttr { .. }))
    ));
    assert_eq!(
        BlockType::bullet(1),
        BlockType::ListItem {
            kind: ListKind::Bullet,
            depth: 1
        }
    );
}

#[test]
fn a_document_without_alignment_language_direction_tab_stops_hanging_indent_or_list_numbering_loads_and_saves_unchanged_and_a_block_with_them_reloads_with_them()
 {
    if !testing::skip_unless_persist() {
        return;
    }
    let schema = proseframe::model::Schema::builtin;
    let mut d = doc_with("a");
    for kind in [
        BlockType::Heading { level: 1 },
        BlockType::bullet(0),
        BlockType::ordered(0),
        BlockType::Paragraph,
    ] {
        d.split_block(d.len(), kind).unwrap();
    }
    let saved = d.save().unwrap();
    let mut reloaded = testing::reload(&saved, schema()).unwrap();
    let keys = [
        builtin::ALIGN,
        builtin::LANG,
        builtin::DIR,
        builtin::TAB_STOPS,
        builtin::HANGING_INDENT,
        builtin::START,
        builtin::CONTINUE,
        builtin::MARKER,
    ];
    assert!((0..reloaded.block_count()).all(|i| {
        let block = reloaded.block(i).unwrap().block;
        keys.iter().all(|key| block.attr(key).is_none())
    }));
    assert_eq!(reloaded.save().unwrap(), saved);
    let centered = Block::new(builtin::PARAGRAPH)
        .with_attr(builtin::ALIGN, proseframe::model::Alignment::Center)
        .with_attr(builtin::LANG, "de-CH")
        .with_attr(builtin::DIR, proseframe::model::TextDirection::Rtl)
        .with_attr(
            builtin::TAB_STOPS,
            &proseframe::model::TabStops::from(vec![
                proseframe::model::TabStop {
                    position: 120.5,
                    kind: proseframe::model::TabKind::Decimal,
                },
                proseframe::model::TabStop {
                    position: 48.0,
                    kind: proseframe::model::TabKind::Start,
                },
            ]),
        )
        .with_attr(
            builtin::HANGING_INDENT,
            &proseframe::model::HangingIndent::from(28.8),
        );
    let numbered = Block::from(BlockType::ordered(0))
        .with_attr(builtin::START, 4i64)
        .with_attr(builtin::CONTINUE, true)
        .with_attr(builtin::MARKER, proseframe::model::ListMarker::UpperRoman);
    reloaded.set_block_type(4, centered.clone()).unwrap();
    reloaded.set_block_type(3, numbered.clone()).unwrap();
    let again = testing::reload(&reloaded.save().unwrap(), schema()).unwrap();
    assert_eq!(again.block(4).unwrap().block, centered);
    assert_eq!(again.block(3).unwrap().block, numbered);
}

#[test]
fn set_block_type_rewrites_attributes_in_place() {
    let mut d = doc_with("item");
    d.set_block_type(0, BlockType::ordered(2)).unwrap();
    d.set_block_type(0, BlockType::Heading { level: 3 })
        .unwrap();
    assert_eq!(d.spans()[0], Span::block(BlockType::Heading { level: 3 }));
    let depth = d.undo_depth();
    d.set_block_type(0, BlockType::Heading { level: 3 })
        .unwrap();
    assert_eq!(d.undo_depth(), depth);
    assert!(matches!(
        d.set_block_type(5, BlockType::Paragraph),
        Err(ModelError::UnknownBlock(5))
    ));
    check_cache(&d);
}

#[test]
fn layout_queries() {
    let mut d = doc_with("one");
    d.split_block(4, BlockType::bullet(0)).unwrap();
    d.insert(5, "two").unwrap();
    assert_eq!(show(&d), "|one|two");

    let blocks: Vec<PositionedBlock> = d.blocks().collect();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].range, r(0, 4));
    assert_eq!(blocks[0].text_range(), r(1, 4));
    assert_eq!(blocks[1].range, r(4, 8));
    assert_eq!(blocks[1].block, Block::from(&BlockType::bullet(0)));

    assert_eq!(d.block_at(0).index, 0);
    assert_eq!(d.block_at(3).index, 0);
    assert_eq!(d.block_at(4).index, 1);
    assert_eq!(
        d.block_at(8).index,
        1,
        "the end position belongs to the last block"
    );
    assert_eq!(d.block_text(1).as_deref(), Some("two"));
    assert_eq!(d.block_text(2), None);
    assert_eq!(d.text_range(4..8), "\u{fffc}two");
    assert_eq!(
        d.spans_in(5..6),
        vec![Span::block(BlockType::bullet(0)), Span::text("two")]
    );
    assert_eq!(
        d.spans_in(3..5).len(),
        4,
        "a range across the boundary gives both blocks"
    );
    assert_eq!(
        d.spans_in(4..4),
        d.spans_in(4..5),
        "an empty range selects its block"
    );
    assert!(d.is_block(4) && !d.is_block(5));
}

#[test]
fn the_root_marker_is_never_removable() {
    let mut d = doc_with("x");
    assert!(matches!(d.join_block(0), Err(ModelError::RootMarker)));
    assert!(matches!(d.join_block(1), Err(ModelError::NotABlock(1))));
    assert!(matches!(d.delete(0..1), Err(ModelError::InvalidRange(_))));
    assert!(matches!(
        d.insert(0, "y"),
        Err(ModelError::InvalidPosition(0))
    ));
    assert!(matches!(
        d.insert(3, "y"),
        Err(ModelError::InvalidPosition(3))
    ));
    assert!(matches!(d.delete(1..3), Err(ModelError::InvalidRange(_))));
    assert_eq!(d.undo_depth(), 0, "rejected edits leave no trace");
    assert_eq!(show(&d), "|x");

    d.split_block(2, BlockType::Heading { level: 1 }).unwrap();
    d.insert(3, "yy").unwrap();
    d.delete(1..d.len()).unwrap();
    assert_eq!(d.spans(), vec![Span::block(BlockType::Paragraph)]);
    assert!(d.is_empty());
    assert_eq!(d.len(), 1);
    check_cache(&d);
}

fn rule_between_paragraphs() -> proseframe::model::Document {
    let mut d = doc_with("ab");
    d.split_block(3, Block::new(builtin::HORIZONTAL_RULE))
        .unwrap();
    d.split_block(4, BlockType::Paragraph).unwrap();
    d.insert(5, "cd").unwrap();
    assert_eq!(d.validate(), vec![]);
    d
}

#[test]
fn no_structural_edit_puts_text_into_an_atom_block() {
    let mut d = doc_with("abcd");
    assert!(matches!(
        d.split_block(3, Block::new(builtin::HORIZONTAL_RULE)),
        Err(ModelError::AtomBlock(1))
    ));
    assert_eq!(show(&d), "|abcd");

    assert!(matches!(
        d.set_block_type(0, Block::new(builtin::HORIZONTAL_RULE)),
        Err(ModelError::AtomBlock(0))
    ));
    assert_eq!(d.block(0).unwrap().block, Block::new(builtin::PARAGRAPH));

    let mut d = rule_between_paragraphs();
    let depth = d.undo_depth();
    assert!(matches!(d.join_block(4), Err(ModelError::AtomBlock(1))));
    assert!(matches!(d.delete(4..5), Err(ModelError::AtomBlock(1))));
    assert!(matches!(d.delete(4..6), Err(ModelError::AtomBlock(1))));
    assert!(matches!(
        d.replace(4..5, "x"),
        Err(ModelError::AtomBlock(1))
    ));
    assert_eq!(show(&d), "|ab||cd");
    assert_eq!(d.undo_depth(), depth, "a refused edit leaves no entry");
    check_cache(&d);

    let mut d = doc_with("ab");
    d.split_block(3, Block::new(builtin::HORIZONTAL_RULE))
        .unwrap();
    let mut e = doc_with("");
    e.set_block_type(0, Block::new(builtin::HORIZONTAL_RULE))
        .unwrap();
    let mut f = rule_between_paragraphs();
    f.delete(3..5).unwrap();
    assert_eq!(show(&f), "|abcd");
    let mut g = rule_between_paragraphs();
    g.delete(3..4).unwrap();
    assert_eq!(show(&g), "|ab|cd");
    for doc in [&d, &e, &f, &g] {
        assert_eq!(doc.validate(), vec![]);
        check_cache(doc);
    }
}

#[test]
fn extreme_positions_and_indices_are_answered_without_panicking() {
    use proseframe::model::{Annotation, Mark, MarkSpec, Payload, Range, Schema};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut base = testing::fresh_with_schema(schema);
    base.insert(1, "ab😀").unwrap();
    base.split_block(3, BlockType::Paragraph).unwrap();
    let len = base.len();
    let big = usize::MAX;
    type Call = (&'static str, Box<dyn Fn(&mut proseframe::model::Document)>);
    let calls: Vec<Call> = vec![
        (
            "insert 0",
            Box::new(|d| {
                let _ = d.insert(0, "x");
            }),
        ),
        (
            "insert past end",
            Box::new(move |d| {
                let _ = d.insert(len + 1, "x");
            }),
        ),
        (
            "insert MAX",
            Box::new(move |d| {
                let _ = d.insert(big, "x");
            }),
        ),
        (
            "delete reversed",
            Box::new(|d| {
                let _ = d.delete(Range::new(3, 2));
            }),
        ),
        (
            "delete MAX",
            Box::new(move |d| {
                let _ = d.delete(Range::new(1, big));
            }),
        ),
        (
            "delete MAX..MAX",
            Box::new(move |d| {
                let _ = d.delete(Range::new(big, big));
            }),
        ),
        (
            "replace past end",
            Box::new(move |d| {
                let _ = d.replace(Range::new(len, len + 2), "x");
            }),
        ),
        (
            "split 0",
            Box::new(|d| {
                let _ = d.split_block(0, BlockType::Paragraph);
            }),
        ),
        (
            "split MAX",
            Box::new(move |d| {
                let _ = d.split_block(big, BlockType::Paragraph);
            }),
        ),
        (
            "join MAX",
            Box::new(move |d| {
                let _ = d.join_block(big);
            }),
        ),
        (
            "delete_leading MAX",
            Box::new(move |d| {
                let _ = d.delete_leading(big);
            }),
        ),
        (
            "delete_block MAX",
            Box::new(move |d| {
                let _ = d.delete_block(big);
            }),
        ),
        (
            "set_block_type MAX",
            Box::new(move |d| {
                let _ = d.set_block_type(big, BlockType::Paragraph);
            }),
        ),
        (
            "set_block_type_orphans MAX",
            Box::new(move |d| {
                let _ = d.set_block_type_orphans(big, &Block::new("paragraph"));
            }),
        ),
        (
            "block_at MAX",
            Box::new(move |d| {
                let _ = d.block_at(big);
            }),
        ),
        (
            "block MAX",
            Box::new(move |d| {
                let _ = d.block(big);
            }),
        ),
        (
            "block_runs MAX",
            Box::new(move |d| {
                let _ = d.block_runs(big);
            }),
        ),
        (
            "block_text MAX",
            Box::new(move |d| {
                let _ = d.block_text(big);
            }),
        ),
        (
            "spans_in past end",
            Box::new(move |d| {
                let _ = d.spans_in(Range::new(len + 5, len + 9));
            }),
        ),
        (
            "spans_in reversed",
            Box::new(|d| {
                let _ = d.spans_in(Range::new(5, 1));
            }),
        ),
        (
            "spans_in MAX",
            Box::new(move |d| {
                let _ = d.spans_in(Range::new(0, big));
            }),
        ),
        (
            "text_range MAX",
            Box::new(move |d| {
                let _ = d.text_range(Range::new(big - 1, big));
            }),
        ),
        (
            "marks_at MAX",
            Box::new(move |d| {
                let _ = d.marks_at(big);
            }),
        ),
        (
            "annotations_at MAX",
            Box::new(move |d| {
                let _ = d.annotations_at(big);
            }),
        ),
        (
            "atoms_at MAX",
            Box::new(move |d| {
                let _ = d.atoms_at(big);
            }),
        ),
        (
            "is_block MAX",
            Box::new(move |d| {
                let _ = d.is_block(big);
            }),
        ),
        (
            "byte_offset MAX",
            Box::new(move |d| {
                let _ = d.byte_offset(big);
            }),
        ),
        (
            "position_from_byte MAX",
            Box::new(move |d| {
                let _ = d.position_from_byte(0, big);
            }),
        ),
        (
            "cursor_at MAX",
            Box::new(move |d| {
                let _ = d.cursor_at(big);
            }),
        ),
        (
            "set_selection MAX",
            Box::new(move |d| {
                let _ = d.set_selection(Range::new(big, big));
            }),
        ),
        (
            "set_mark MAX",
            Box::new(move |d| {
                let _ = d.set_mark(Range::new(1, big), &Mark::flag("bold"), true);
            }),
        ),
        (
            "annotate MAX",
            Box::new(move |d| {
                let _ = d.annotate(Range::new(1, big), &Annotation::of_kind("comment"));
            }),
        ),
        (
            "insert_atom MAX",
            Box::new(move |d| {
                let _ = d.insert_atom(big, "mention", &Payload::new());
            }),
        ),
        (
            "open_block_at MAX",
            Box::new(move |d| {
                let _ = d.open_block_at(big, BlockType::Paragraph);
            }),
        ),
        (
            "subtree MAX",
            Box::new(move |d| {
                let _ = d.subtree(big);
            }),
        ),
        (
            "adopt_orphans MAX",
            Box::new(move |d| {
                let _ = d.adopt_orphans(big);
            }),
        ),
        (
            "range len MAX",
            Box::new(move |_| {
                let _ = Range::new(0, big).len();
            }),
        ),
    ];
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut panicked = Vec::new();
    for (name, call) in &calls {
        let mut d = base.scratch_copy();
        if catch_unwind(AssertUnwindSafe(|| call(&mut d))).is_err() {
            panicked.push(*name);
        }
    }
    std::panic::set_hook(previous);
    assert!(panicked.is_empty(), "panicked: {panicked:?}");
}
