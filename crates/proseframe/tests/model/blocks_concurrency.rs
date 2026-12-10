use crate::model::common;

use common::{check_cache, show, sync};
use proseframe::engine::{Boundary, Command, Editor, NodeRef, Platform, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{Annotation, Block, BlockType, Document, Mark, MarkSpec, builtin};

const TRIALS: usize = 16;

fn blocks(doc: &Document) -> Vec<(String, String)> {
    doc.blocks()
        .map(|b| {
            (
                b.block.type_name,
                doc.block_text(b.index).unwrap_or_default(),
            )
        })
        .collect()
}

fn row(type_name: &str, text: &str) -> (String, String) {
    (type_name.to_owned(), text.to_owned())
}

fn hello() -> (Document, Document) {
    let mut a = testing::fresh();
    a.insert(1, "hello").unwrap();
    let mut a = testing::without_history(&mut a);
    let b = a.fork().unwrap();
    (a, b)
}

#[test]
fn text_typed_at_the_start_stays_in_its_block_when_a_peer_puts_a_block_before_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..TRIALS {
        let (mut a, mut b) = hello();
        a.insert_block_at_start(Block::new(builtin::HORIZONTAL_RULE))
            .unwrap();
        b.insert(1, "TYPED").unwrap();
        sync(&mut a, &mut b);
        assert_eq!(
            blocks(&a),
            vec![
                row(builtin::HORIZONTAL_RULE, ""),
                row(builtin::PARAGRAPH, "TYPEDhello")
            ],
            "{}",
            show(&a)
        );
        assert_eq!(a.validate(), vec![]);
        check_cache(&a);
        check_cache(&b);
    }
}

#[test]
fn a_block_put_before_the_first_keeps_its_own_text_apart_from_a_peers() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..TRIALS {
        let (mut a, mut b) = hello();
        a.insert_block_at_start(Block::new(builtin::HEADING).with_attr("level", 1_i64))
            .unwrap();
        a.insert(1, "Title").unwrap();
        b.insert(1, "TYPED").unwrap();
        sync(&mut a, &mut b);
        assert_eq!(
            blocks(&a),
            vec![
                row(builtin::HEADING, "Title"),
                row(builtin::PARAGRAPH, "TYPEDhello")
            ],
            "{}",
            show(&a)
        );
        check_cache(&a);
    }
}

#[test]
fn undo_and_redo_of_a_block_put_before_the_first() {
    let mut d = testing::fresh();
    d.insert(1, "hello").unwrap();
    let mut d = testing::without_history(&mut d);
    d.set_time_ms(1_000);
    d.set_block_type(0, Block::new(builtin::HEADING).with_attr("level", 2_i64))
        .unwrap();
    d.set_time_ms(5_000);
    d.insert_block_at_start(Block::new(builtin::HORIZONTAL_RULE))
        .unwrap();
    assert_eq!(
        blocks(&d),
        vec![
            row(builtin::HORIZONTAL_RULE, ""),
            row(builtin::HEADING, "hello")
        ]
    );
    assert!(d.undo().unwrap());
    assert_eq!(blocks(&d), vec![row(builtin::HEADING, "hello")]);
    assert_eq!(d.block(0).unwrap().block.int_attr("level"), Some(2));
    check_cache(&d);
    assert!(d.undo().unwrap());
    assert_eq!(blocks(&d), vec![row(builtin::PARAGRAPH, "hello")]);
    assert_eq!(d.block(0).unwrap().block.attrs.len(), 0);
    check_cache(&d);
    assert!(d.redo().unwrap());
    assert!(d.redo().unwrap());
    assert_eq!(
        blocks(&d),
        vec![
            row(builtin::HORIZONTAL_RULE, ""),
            row(builtin::HEADING, "hello")
        ]
    );
    assert_eq!(d.validate(), vec![]);
    check_cache(&d);
}

#[test]
fn undoing_a_retype_from_a_rule_keeps_a_peers_text_out_of_the_rule() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = testing::fresh();
    a.set_block_type(0, Block::new(builtin::HORIZONTAL_RULE))
        .unwrap();
    let mut a = testing::without_history(&mut a);
    let mut b = a.fork().unwrap();
    a.begin_undo_group();
    a.set_block_type(0, Block::new(builtin::PARAGRAPH)).unwrap();
    a.insert(1, "a").unwrap();
    a.end_undo_group();
    sync(&mut a, &mut b);
    b.insert(2, "z").unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    sync(&mut a, &mut b);
    assert_eq!(
        blocks(&a),
        vec![
            row(builtin::HORIZONTAL_RULE, ""),
            row(builtin::PARAGRAPH, "z")
        ]
    );
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
    assert!(a.redo().unwrap());
    assert_eq!(blocks(&a), vec![row(builtin::PARAGRAPH, "az")]);
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
}

#[test]
fn undoing_a_paragraph_after_a_rule_keeps_a_peers_text_out_of_the_rule() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = testing::fresh();
    a.set_block_type(0, Block::new(builtin::HORIZONTAL_RULE))
        .unwrap();
    let mut a = testing::without_history(&mut a);
    let mut b = a.fork().unwrap();
    a.split_block(1, Block::new(builtin::PARAGRAPH)).unwrap();
    sync(&mut a, &mut b);
    b.insert(2, "z").unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    sync(&mut a, &mut b);
    assert_eq!(
        blocks(&a),
        vec![
            row(builtin::HORIZONTAL_RULE, ""),
            row(builtin::PARAGRAPH, "z")
        ]
    );
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
}

#[test]
fn undoing_a_block_put_before_the_first_keeps_a_peers_text_inside_a_block() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..TRIALS {
        let (mut a, mut b) = hello();
        a.insert_block_at_start(Block::new(builtin::HEADING).with_attr("level", 1_i64))
            .unwrap();
        sync(&mut a, &mut b);
        b.insert(1, "peer").unwrap();
        assert!(a.undo().unwrap());
        sync(&mut a, &mut b);
        assert_eq!(
            blocks(&a),
            vec![row(builtin::PARAGRAPH, "peerhello")],
            "{}",
            show(&a)
        );
        assert_eq!(a.validate(), vec![]);
        check_cache(&a);
        check_cache(&b);
    }
}

#[test]
fn concurrent_retypes_read_without_an_attribute_the_merged_type_does_not_have() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, mut b) = hello();
    a.set_block_type(0, Block::new(builtin::HEADING).with_attr("level", 1_i64))
        .unwrap();
    sync(&mut a, &mut b);
    a.set_block_type(0, Block::new(builtin::HEADING).with_attr("level", 3_i64))
        .unwrap();
    b.set_block_type(0, Block::new(builtin::PARAGRAPH)).unwrap();
    sync(&mut a, &mut b);
    for doc in [&a, &b] {
        assert_eq!(doc.block(0).unwrap().block, Block::new(builtin::PARAGRAPH));
        assert_eq!(doc.validate(), vec![]);
        check_cache(doc);
    }
    let carried = a.block(0).unwrap().block;
    a.split_block(3, carried).unwrap();
    assert_eq!(
        blocks(&a),
        vec![
            row(builtin::PARAGRAPH, "he"),
            row(builtin::PARAGRAPH, "llo")
        ]
    );
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
}

fn three_with_the_middle_moved_to_the_end() -> Document {
    let d = three_moved(1, 3);
    assert_eq!(texts(&d), ["aaa", "ccc", "bbb"]);
    d
}

fn three_moved(block: usize, to: usize) -> Document {
    moved(three(Block::new(builtin::PARAGRAPH)), block, to)
}

fn three(middle: Block) -> Document {
    let mut schema = common::schema();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "aaa").unwrap();
    d.split_block(d.len(), middle).unwrap();
    d.insert(d.len(), "bbb").unwrap();
    d.split_block(d.len(), BlockType::Paragraph).unwrap();
    d.insert(d.len(), "ccc").unwrap();
    testing::without_history(&mut d)
}

fn moved(d: Document, block: usize, to: usize) -> Document {
    let mut ed = Editor::with_document(d, SurfaceConfig::rich_text_for(Platform::Mac));
    let marker = ed.document().block(block).unwrap().range.start;
    assert!(
        ed.execute(Command::MoveNode {
            node: NodeRef::block(marker),
            to: Boundary::new(to, 0),
        })
        .unwrap()
        .is_applied()
    );
    ed.into_document()
}

fn texts(d: &Document) -> Vec<String> {
    blocks(d).into_iter().map(|(_, text)| text).collect()
}

#[derive(Clone, Copy, Debug)]
enum Typed {
    Start,
    Inside,
    End,
    Split,
    Replace,
}

type MoveCase = (
    usize,
    usize,
    usize,
    Typed,
    &'static [&'static str],
    &'static [&'static str],
);

#[test]
fn undo_and_redo_of_a_move_take_whatever_a_teammate_wrote_in_the_moved_block() {
    if !testing::skip_unless_merge() {
        return;
    }
    let cases: [MoveCase; 8] = [
        (
            1,
            3,
            2,
            Typed::End,
            &["aaa", "ccc", "bbbY"],
            &["aaa", "bbbY", "ccc"],
        ),
        (
            1,
            3,
            2,
            Typed::Start,
            &["aaa", "ccc", "Ybbb"],
            &["aaa", "Ybbb", "ccc"],
        ),
        (
            1,
            3,
            2,
            Typed::Inside,
            &["aaa", "ccc", "bbYb"],
            &["aaa", "bbYb", "ccc"],
        ),
        (
            1,
            3,
            2,
            Typed::Split,
            &["aaa", "ccc", "b", "bb"],
            &["aaa", "b", "bb", "ccc"],
        ),
        (
            0,
            2,
            1,
            Typed::End,
            &["bbb", "aaaY", "ccc"],
            &["aaaY", "bbb", "ccc"],
        ),
        (
            0,
            2,
            1,
            Typed::Split,
            &["bbb", "a", "aa", "ccc"],
            &["a", "aa", "bbb", "ccc"],
        ),
        (
            0,
            2,
            1,
            Typed::Replace,
            &["bbb", "peer", "ccc"],
            &["peer", "bbb", "ccc"],
        ),
        (
            1,
            3,
            2,
            Typed::Replace,
            &["aaa", "ccc", "peer"],
            &["aaa", "peer", "ccc"],
        ),
    ];
    for (block, to, landed, typed, moved, back) in cases {
        let mut a = three_moved(block, to);
        let mut b = a.fork().unwrap();
        let text = b.block(landed).unwrap().text_range();
        match typed {
            Typed::Start => b.insert(text.start, "Y").unwrap(),
            Typed::Inside => b.insert(text.end - 1, "Y").unwrap(),
            Typed::End => b.insert(text.end, "Y").unwrap(),
            Typed::Split => b
                .split_block(text.start + 1, BlockType::Paragraph)
                .map(|_| ())
                .unwrap(),
            Typed::Replace => {
                b.delete(text).unwrap();
                b.insert(text.start, "peer").unwrap();
            }
        }
        sync(&mut a, &mut b);
        assert_eq!(texts(&a), moved, "{typed:?}");
        assert!(a.undo().unwrap(), "{typed:?}");
        assert_eq!(texts(&a), back, "{typed:?} {}", show(&a));
        assert_eq!(a.validate(), vec![], "{typed:?}");
        check_cache(&a);
        sync(&mut a, &mut b);
        assert_eq!(texts(&b), back, "{typed:?}");
        assert!(a.redo().unwrap(), "{typed:?}");
        assert_eq!(texts(&a), moved, "{typed:?} {}", show(&a));
        assert_eq!(a.validate(), vec![], "{typed:?}");
        check_cache(&a);
    }
}

#[test]
fn undo_and_redo_of_a_move_out_of_a_quote_take_a_teammates_replacement_of_every_letter() {
    if !testing::skip_unless_merge() {
        return;
    }
    let quoted = Block::new(builtin::PARAGRAPH).with_parents([builtin::BLOCKQUOTE]);
    let mut a = moved(three(quoted.clone()), 1, 3);
    assert_eq!(texts(&a), ["aaa", "", "ccc", "bbb"]);
    let mut b = a.fork().unwrap();
    let text = b.block(3).unwrap().text_range();
    b.delete(text).unwrap();
    b.insert(text.start, "peer").unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    assert_eq!(texts(&a), ["aaa", "peer", "ccc"], "{}", show(&a));
    assert_eq!(a.block(1).unwrap().block, quoted);
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
    sync(&mut a, &mut b);
    assert!(a.redo().unwrap());
    assert_eq!(texts(&a), ["aaa", "", "ccc", "peer"], "{}", show(&a));
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
}

#[test]
fn undo_and_redo_of_a_move_of_an_empty_first_paragraph_take_a_teammates_typing_in_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut d = testing::fresh_with_schema(common::schema());
    d.split_block(d.len(), BlockType::Paragraph).unwrap();
    d.insert(d.len(), "bbb").unwrap();
    d.split_block(d.len(), BlockType::Paragraph).unwrap();
    d.insert(d.len(), "ccc").unwrap();
    let mut a = moved(testing::without_history(&mut d), 0, 3);
    assert_eq!(texts(&a), ["bbb", "ccc", ""]);
    let mut b = a.fork().unwrap();
    b.insert(b.block(2).unwrap().text_range().start, "X")
        .unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    assert_eq!(texts(&a), ["X", "bbb", "ccc"], "{}", show(&a));
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
    sync(&mut a, &mut b);
    assert!(a.redo().unwrap());
    assert_eq!(texts(&a), ["bbb", "ccc", "X"], "{}", show(&a));
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
}

type RedoCase = (
    usize,
    usize,
    usize,
    &'static [&'static str],
    &'static [&'static str],
);

#[test]
fn redo_of_a_move_takes_what_a_teammate_wrote_at_the_start_of_the_block_undo_put_back() {
    if !testing::skip_unless_merge() {
        return;
    }
    let cases: [RedoCase; 2] = [
        (
            0,
            2,
            0,
            &["bbb", "peer-aaa", "ccc"],
            &["peer-aaa", "bbb", "ccc"],
        ),
        (
            1,
            3,
            1,
            &["aaa", "ccc", "peer-bbb"],
            &["aaa", "peer-bbb", "ccc"],
        ),
    ];
    for (block, to, back_at, moved, back) in cases {
        let mut a = three_moved(block, to);
        assert!(a.undo().unwrap());
        let mut b = a.fork().unwrap();
        let start = b.block(back_at).unwrap().text_range().start;
        b.insert(start, "peer-").unwrap();
        sync(&mut a, &mut b);
        assert!(a.redo().unwrap());
        assert_eq!(texts(&a), moved, "{}", show(&a));
        assert_eq!(a.validate(), vec![]);
        check_cache(&a);
        sync(&mut a, &mut b);
        assert!(a.undo().unwrap());
        assert_eq!(texts(&a), back, "{}", show(&a));
        check_cache(&a);
    }
}

#[test]
fn undo_and_redo_of_a_move_and_recase_in_one_group_take_both_back() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = three(Block::new(builtin::PARAGRAPH));
    a.begin_undo_group();
    let mut a = moved(a, 1, 3);
    let text = a.block(2).unwrap().text_range();
    a.respell(text, "BBB").unwrap();
    assert!(a.end_undo_group());
    let mut b = a.fork().unwrap();
    let end = b.block(2).unwrap().text_range().end;
    b.insert(end, " peer").unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    assert_eq!(texts(&a), ["aaa", "bbb peer", "ccc"], "{}", show(&a));
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
    sync(&mut a, &mut b);
    assert!(a.redo().unwrap());
    assert_eq!(texts(&a), ["aaa", "ccc", "BBB peer"], "{}", show(&a));
    assert_eq!(a.validate(), vec![]);
    check_cache(&a);
}

#[test]
fn a_teammates_undo_of_their_letters_in_a_block_my_undo_moved_back_does_nothing() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = three_with_the_middle_moved_to_the_end();
    let mut b = a.fork().unwrap();
    let text = b.block(2).unwrap().text_range();
    b.insert(text.start + 1, "Y").unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    sync(&mut a, &mut b);
    assert_eq!(texts(&b), ["aaa", "bYbb", "ccc"]);
    assert!(b.undo().unwrap());
    assert_eq!(texts(&b), ["aaa", "bYbb", "ccc"]);
    check_cache(&b);
}

#[test]
fn undo_and_redo_of_a_move_keep_a_teammates_later_block_type() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = three_with_the_middle_moved_to_the_end();
    let mut b = a.fork().unwrap();
    let heading = Block::new(builtin::HEADING).with_attr("level", 2_i64);
    b.set_block_type(2, heading).unwrap();
    let retyped = b.block(2).unwrap().block;
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    assert_eq!(texts(&a), ["aaa", "bbb", "ccc"]);
    assert_eq!(a.block(1).unwrap().block, retyped);
    check_cache(&a);
    sync(&mut a, &mut b);
    assert_eq!(b.block(1).unwrap().block, retyped);
    assert!(a.redo().unwrap());
    assert_eq!(texts(&a), ["aaa", "ccc", "bbb"]);
    assert_eq!(a.block(2).unwrap().block, retyped);
    check_cache(&a);
}

#[test]
fn undo_and_redo_of_a_move_keep_a_teammates_later_formatting() {
    if !testing::skip_unless_merge() {
        return;
    }
    let italic = Mark::flag(builtin::ITALIC);
    let italics = |d: &Document, block: usize| {
        let text = d.block(block).unwrap().text_range();
        (text.start..text.end)
            .map(|p| d.marks_at(p).contains(&italic))
            .collect::<Vec<_>>()
    };
    let mut a = three_with_the_middle_moved_to_the_end();
    let mut b = a.fork().unwrap();
    let moved = b.block(2).unwrap().text_range();
    b.set_mark(moved.start + 1..moved.end, &italic, true)
        .unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    assert_eq!(texts(&a), ["aaa", "bbb", "ccc"]);
    assert_eq!(italics(&a, 1), [false, true, true]);
    check_cache(&a);
    sync(&mut a, &mut b);
    assert_eq!(italics(&b, 1), [false, true, true]);
    assert!(a.redo().unwrap());
    assert_eq!(texts(&a), ["aaa", "ccc", "bbb"]);
    assert_eq!(italics(&a, 2), [false, true, true]);
    check_cache(&a);
}

#[test]
fn undo_of_a_move_keeps_a_teammates_later_annotation_on_the_block_it_puts_back() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = three_with_the_middle_moved_to_the_end();
    let mut b = a.fork().unwrap();
    let moved = b.block(2).unwrap().text_range();
    let id = b
        .annotate(moved, &Annotation::of_kind("comment").with("body", "hm"))
        .unwrap();
    sync(&mut a, &mut b);
    assert!(a.undo().unwrap());
    assert_eq!(texts(&a), ["aaa", "bbb", "ccc"]);
    let covered = |d: &Document| {
        let range = d.annotation(&id).unwrap().range.expect("covers text");
        d.text_range(range)
    };
    assert_eq!(covered(&a), "bbb");
    check_cache(&a);
    sync(&mut a, &mut b);
    assert_eq!(covered(&b), "bbb");
    assert!(a.redo().unwrap());
    assert_eq!(texts(&a), ["aaa", "ccc", "bbb"]);
    assert_eq!(covered(&a), "bbb");
    check_cache(&a);
}
