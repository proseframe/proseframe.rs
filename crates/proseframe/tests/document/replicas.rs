use proseframe::Document;
use proseframe::document::testing::Chosen;
use proseframe::document::{Edit, EditOptions, Error, Here, Where};
use proseframe::model::{AnchorRange, Block, BlockId, Fragment, builtin, testing};

use super::{block_on, handle, ids, session, texts};

fn exchanged(a: &Document<Chosen>, b: &Document<Chosen>) {
    let from_a = a.replica_packet().unwrap();
    let from_b = b.replica_packet().unwrap();
    block_on(a.receive(&from_b, Here)).unwrap();
    block_on(b.receive(&from_a, Here)).unwrap();
}

fn saved_text(doc: &Document<Chosen>, name: &str) -> String {
    doc.read(|r| r.text_of(&r.saved_range(name).unwrap()).unwrap())
        .unwrap()
}

#[test]
fn a_range_saved_at_deleted_letters_reads_empty_there_and_holds_what_a_teammate_typed_among_them() {
    let (writer, _clock) = handle(&["Um, so this is"]);
    let teammate = testing::capabilities()
        .merge
        .then(|| writer.fork(session().0).unwrap());
    writer
        .edit(EditOptions::undoable("Correct"), |edit| {
            let read = edit.read();
            let word = read.find("Um").unwrap();
            let first = read.anchor(word.start())?;
            let last = read.anchor(&word.start().after(1)?)?;
            edit.delete(&word)?;
            edit.save_range(
                "fix",
                &AnchorRange {
                    start: first,
                    end: last,
                },
            )
        })
        .unwrap();
    assert_eq!(saved_text(&writer, "fix"), "");
    if !testing::skip_unless_merge() {
        return;
    }
    let teammate = teammate.unwrap();
    teammate
        .edit(EditOptions::undoable("Type"), |edit| {
            let between = edit.read().find("m,").unwrap();
            edit.insert(between.start(), "h")?;
            Ok::<_, Error>(())
        })
        .unwrap();
    exchanged(&writer, &teammate);
    for doc in [&writer, &teammate] {
        assert_eq!(texts(doc), ["h, so this is"]);
        assert_eq!(saved_text(doc, "fix"), "h");
    }
}

#[test]
fn a_block_put_before_the_first_keeps_a_teammates_typing_and_split_in_the_old_first_block() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (writer, _clock) = handle(&["Um, so this is"]);
    let teammate = writer.fork(session().0).unwrap();
    let label = Fragment::build(|f| {
        f.block(Block::new(builtin::HEADING).with_attr("level", 1i64));
    });
    writer
        .edit(EditOptions::undoable("Label"), |edit| {
            let first = edit.read().first_block().id().clone();
            edit.insert_blocks(Where::Before(first), &label)
        })
        .unwrap();
    teammate
        .edit(EditOptions::undoable("Type"), |edit| {
            let start = edit.read().start();
            edit.insert(&start, "So ")?;
            let after = edit.read().find(" so").unwrap();
            edit.split(after.start(), Block::new(builtin::PARAGRAPH))?;
            Ok::<_, Error>(())
        })
        .unwrap();
    exchanged(&writer, &teammate);
    for doc in [&writer, &teammate] {
        assert_eq!(texts(doc), ["", "So Um,", " so this is"]);
        let kinds = doc
            .read(|r| {
                (0..r.block_count())
                    .map(|i| r.nth_block(i).unwrap().kind().type_name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(
            kinds,
            [builtin::HEADING, builtin::PARAGRAPH, builtin::PARAGRAPH]
        );
    }
}

fn kinds(doc: &Document<Chosen>) -> Vec<String> {
    doc.read(|r| r.blocks().map(|b| b.kind().type_name.clone()).collect())
        .unwrap()
}

fn first_block_removed_by_a_teammate(
    mine: impl FnOnce(&mut Edit<'_>, &[BlockId]) -> Result<(), Error>,
) -> (Document<Chosen>, Document<Chosen>, Vec<BlockId>) {
    let (writer, _clock) = handle(&["one", "two", "three"]);
    let teammate = writer.fork(session().0).unwrap();
    let before = ids(&writer);
    teammate
        .edit(EditOptions::undoable("Cut"), |w| w.remove_block(&before[0]))
        .unwrap();
    writer
        .edit(EditOptions::undoable("Write"), |w| mine(w, &before))
        .unwrap();
    exchanged(&writer, &teammate);
    (writer, teammate, before)
}

type Mine = Box<dyn FnOnce(&mut Edit<'_>, &[BlockId]) -> Result<(), Error>>;

struct Scene {
    name: &'static str,
    mine: Mine,
    after: Vec<(&'static str, &'static str, Option<usize>)>,
}

#[test]
fn a_teammate_removing_the_first_block_keeps_what_i_did_at_once_to_the_blocks_around_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let heading = || Block::new(builtin::HEADING).with_attr("level", 1i64);
    let (p, h) = (builtin::PARAGRAPH, builtin::HEADING);
    let scenes = [
        Scene {
            name: "typed in the second block",
            mine: Box::new(|w, ids| {
                let end = w.read().block(&ids[1]).unwrap().end();
                w.insert(&end, "!").map(|_| ())
            }),
            after: vec![("two!", p, Some(1)), ("three", p, Some(2))],
        },
        Scene {
            name: "made the second block a heading",
            mine: Box::new(move |w, ids| w.set_block(&ids[1], heading())),
            after: vec![("two", h, Some(1)), ("three", p, Some(2))],
        },
        Scene {
            name: "made the removed block a heading",
            mine: Box::new(move |w, ids| w.set_block(&ids[0], heading())),
            after: vec![("two", p, Some(1)), ("three", p, Some(2))],
        },
        Scene {
            name: "put a paragraph after the removed block",
            mine: Box::new(|w, ids| {
                let new = super::paragraphs_of(&["new"]);
                w.insert_blocks(Where::After(ids[0].clone()), &new)
                    .map(|_| ())
            }),
            after: vec![("new", p, None), ("two", p, Some(1)), ("three", p, Some(2))],
        },
        Scene {
            name: "removed the second block",
            mine: Box::new(|w, ids| w.remove_block(&ids[1])),
            after: vec![("three", p, Some(2))],
        },
    ];
    for Scene { name, mine, after } in scenes {
        let (writer, teammate, before) = first_block_removed_by_a_teammate(mine);
        let want_texts: Vec<&str> = after.iter().map(|(text, _, _)| *text).collect();
        let want_kinds: Vec<&str> = after.iter().map(|(_, kind, _)| *kind).collect();
        for doc in [&writer, &teammate] {
            assert_eq!(texts(doc), want_texts, "{name}");
            assert_eq!(kinds(doc), want_kinds, "{name}");
            for (id, (_, _, kept)) in ids(doc).iter().zip(&after) {
                match kept {
                    Some(i) => assert_eq!(id, &before[*i], "{name}"),
                    None => assert!(!before.contains(id), "{name}"),
                }
            }
        }
    }
}

#[test]
fn letters_typed_in_a_removed_first_block_keep_one_paragraph() {
    if !testing::skip_unless_merge() {
        return;
    }
    let typed = |doc: &Document<Chosen>, text: &str| {
        doc.edit(EditOptions::undoable("Write"), |w| {
            let start = w.read().first_block().start();
            w.insert(&start, text).map(|_| ())
        })
        .unwrap();
    };
    for typed_before_they_meet in [None, Some("a"), Some("b"), Some("ab")] {
        let what = format!("{typed_before_they_meet:?}");
        let (writer, teammate, _) = first_block_removed_by_a_teammate(|w, ids| {
            let end = w.read().block(&ids[0]).unwrap().end();
            w.insert(&end, "!").map(|_| ())
        });
        for doc in [&writer, &teammate] {
            assert_eq!(texts(doc), ["!", "two", "three"], "{what}");
        }
        let typists = typed_before_they_meet.unwrap_or_default();
        if typists.contains('a') {
            typed(&writer, "A");
        }
        if typists.contains('b') {
            typed(&teammate, "B");
        }
        for _ in 0..3 {
            exchanged(&writer, &teammate);
        }
        assert_eq!(texts(&writer), texts(&teammate), "{what}");
        let now = texts(&writer);
        assert_eq!(now.len(), 3, "{what}: {now:?}");
        let mut letters: Vec<char> = now[0].chars().collect();
        letters.sort_unstable();
        let wanted = format!("!{}", typists.to_uppercase());
        assert_eq!(String::from_iter(letters), wanted, "{what}");
        assert_eq!(now[1..], ["two", "three"], "{what}");
    }
}
