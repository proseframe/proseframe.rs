use proseframe::model::testing;
use proseframe::model::{
    AttrRef, Block, BlockType, Document, Mark, ModelError, Schema, Span, Splice, builtin,
};

use super::common::{self, check_cache, doc_with, heading, meta, r, show, sync, tags};

type Edit = fn(&mut Document);

fn typed(text: &str, at_ms: &[u64]) -> Document {
    let mut d = doc_with("");
    for (k, (ch, at)) in text.chars().zip(at_ms).enumerate() {
        d.set_time_ms(*at);
        d.insert(1 + k, &ch.to_string()).unwrap();
    }
    d
}

fn undo_all(d: &mut Document) -> usize {
    let mut presses = 0;
    while d.undo().unwrap() {
        presses += 1;
    }
    presses
}

#[test]
fn undo_takes_each_kind_of_edit_back_and_redo_makes_it_again() {
    let cases: [(&str, Edit); 7] = [
        ("typing", |d| d.insert(4, "XY").unwrap()),
        ("a deletion", |d| d.delete(2..6).unwrap()),
        ("a replacement", |d| d.replace(2..6, "wxyz!").unwrap()),
        ("bold", |d| {
            d.set_mark(2..6, &Mark::flag(builtin::BOLD), true).unwrap();
        }),
        ("a split", |d| {
            d.split_block(4, BlockType::Paragraph).unwrap();
        }),
        ("a heading", |d| {
            d.set_block_type(0, BlockType::Heading { level: 2 })
                .unwrap();
        }),
        ("a respelling", |d| d.respell(2..6, "BCDE").unwrap()),
    ];
    for (name, edit) in cases {
        let mut d = doc_with("abcdefgh");
        let before = d.spans();
        edit(&mut d);
        let after = d.spans();
        assert_ne!(before, after, "{name} changed the document");
        assert_eq!((d.undo_depth(), d.can_redo()), (1, false), "{name}");

        assert!(d.undo().unwrap(), "{name}");
        assert_eq!(d.spans(), before, "undo of {name}");
        assert_eq!((d.can_undo(), d.redo_depth()), (false, 1), "{name}");
        check_cache(&d);

        assert!(d.redo().unwrap(), "{name}");
        assert_eq!(d.spans(), after, "redo of {name}");
        assert_eq!((d.undo_depth(), d.can_redo()), (1, false), "{name}");
        check_cache(&d);

        assert!(d.undo().unwrap(), "{name}");
        assert_eq!(d.spans(), before, "a second undo of {name}");
    }
}

#[test]
fn undo_and_redo_with_nothing_to_do_answer_false_and_change_nothing() {
    let mut d = doc_with("abc");
    assert!(!d.undo().unwrap());
    assert!(!d.redo().unwrap());
    assert_eq!(show(&d), "|abc");
    assert_eq!((d.can_undo(), d.can_redo()), (false, false));
}

#[test]
fn edits_join_one_entry_only_when_they_come_soon_and_touch() {
    let cases: [(&str, u64, u64, usize, bool, usize); 5] = [
        ("typing on within the window", 500, 400, 2, false, 1),
        ("typing on after a pause", 500, 501, 2, false, 2),
        ("typing somewhere else at once", 500, 0, 4, false, 2),
        ("typing once the history was closed", 500, 0, 2, true, 2),
        (
            "typing on within a longer window",
            2_000,
            1_900,
            2,
            false,
            1,
        ),
    ];
    for (name, window_ms, wait_ms, pos, close, depth) in cases {
        let mut d = doc_with("xy");
        d.set_group_window_ms(window_ms);
        d.insert(1, "a").unwrap();
        if close {
            d.close_history();
        }
        d.set_time_ms(wait_ms);
        d.insert(pos, "b").unwrap();
        assert_eq!(d.undo_depth(), depth, "{name}");
        assert!(d.undo().unwrap());
        let left = if depth == 1 { "|xy" } else { "|axy" };
        assert_eq!(show(&d), left, "one undo after {name}");
    }

    let mut d = doc_with("xy");
    d.insert(1, "ab").unwrap();
    d.delete(2..3).unwrap();
    assert_eq!(
        d.undo_depth(),
        1,
        "what kind of change it is does not matter"
    );
    assert!(d.undo().unwrap());
    assert_eq!(d.spans(), doc_with("xy").spans());
}

#[test]
fn an_undo_or_redo_ends_the_entry_so_typing_after_it_starts_another() {
    let mut d = typed("abc", &[0, 100, 200]);
    assert_eq!(d.undo_depth(), 1);
    assert!(d.undo().unwrap());
    assert!(d.redo().unwrap());
    d.insert(4, "d").unwrap();
    assert_eq!(d.undo_depth(), 2);
    assert!(d.undo().unwrap());
    assert_eq!(show(&d), "|abc");
}

#[test]
fn a_new_edit_after_undo_leaves_nothing_to_redo() {
    let mut d = typed("ab", &[0, 1_000]);
    assert!(d.undo().unwrap());
    assert_eq!((show(&d).as_str(), d.redo_depth()), ("|a", 1));
    d.insert(2, "z").unwrap();
    assert!(!d.can_redo());
    assert!(!d.redo().unwrap());
    assert_eq!(show(&d), "|az");
    assert_eq!(undo_all(&mut d), 2);
    assert_eq!(show(&d), "|");
}

#[test]
fn undo_puts_the_selection_back_where_it_was_and_redo_where_undo_found_it() {
    let mut d = doc_with("abcdefgh");
    d.set_selection(2..6).unwrap();
    d.delete(2..6).unwrap();
    d.set_selection(3..3).unwrap();

    assert!(d.undo().unwrap());
    assert_eq!(d.selection(), Some((2..6).into()));

    d.set_selection(1..1).unwrap();
    assert!(d.redo().unwrap());
    assert_eq!(d.selection(), Some((3..3).into()));

    assert!(d.undo().unwrap());
    assert_eq!(d.selection(), Some((1..1).into()));
}

#[test]
fn a_group_is_one_press_of_undo_however_much_it_holds() {
    let mut d = doc_with("abc");
    d.begin_undo_group();
    d.insert(4, "def").unwrap();
    d.begin_undo_group();
    d.split_block(4, BlockType::Paragraph).unwrap();
    assert_eq!(d.undo_group_depth(), 2);
    assert!(!d.end_undo_group(), "the inner level closes nothing");
    d.set_block_type(1, BlockType::Heading { level: 1 })
        .unwrap();
    assert!(d.in_undo_group());
    assert!(d.end_undo_group());
    assert!(!d.in_undo_group());
    assert_eq!((show(&d).as_str(), d.undo_depth()), ("|abc|def", 1));

    assert!(d.undo().unwrap());
    assert_eq!(d.spans(), doc_with("abc").spans());
    assert!(d.redo().unwrap());
    assert_eq!(show(&d), "|abc|def");
    assert!(d.spans().contains(&heading(1)));

    d.begin_undo_group();
    assert!(!d.end_undo_group(), "an empty group records nothing");
    assert_eq!(d.undo_depth(), 1);
}

#[test]
fn undo_and_redo_are_refused_while_a_group_is_open() {
    let mut d = typed("ab", &[0, 1_000]);
    assert!(d.undo().unwrap());
    d.begin_undo_group();
    assert!(matches!(d.undo(), Err(ModelError::Invariant(_))));
    assert!(matches!(d.redo(), Err(ModelError::Invariant(_))));
    assert_eq!((show(&d).as_str(), d.redo_depth()), ("|a", 1));
    d.end_undo_group();
    assert!(d.redo().unwrap());
    assert_eq!(show(&d), "|ab");
}

#[test]
fn canceling_a_group_takes_back_only_what_that_level_did() {
    let mut d = doc_with("abc");
    d.set_selection(4..4).unwrap();
    d.begin_undo_group();
    d.insert(4, "d").unwrap();
    d.set_selection(5..5).unwrap();
    d.begin_undo_group();
    d.insert(5, "e").unwrap();
    d.delete(1..2).unwrap();
    assert!(d.cancel_undo_group().unwrap());
    assert_eq!(show(&d), "|abcd", "the outer level's edit stays");
    assert_eq!(d.selection(), Some((5..5).into()));
    assert!(d.in_undo_group());
    assert!(d.end_undo_group());
    assert_eq!(d.undo_depth(), 1);

    d.begin_undo_group();
    d.insert(5, "xyz").unwrap();
    assert!(d.cancel_undo_group().unwrap());
    assert_eq!(show(&d), "|abcd");
    assert_eq!(
        (d.undo_depth(), d.can_redo(), d.in_undo_group()),
        (1, false, false),
        "a canceled group leaves no entry and nothing to redo"
    );
    assert!(!d.cancel_undo_group().unwrap(), "no group is open");

    assert!(d.undo().unwrap());
    assert_eq!(show(&d), "|abc");
    assert_eq!(d.selection(), Some((4..4).into()));
}

#[test]
fn grouped_keeps_a_successful_edit_as_one_entry_and_rolls_a_failed_one_back() {
    let mut d = doc_with("abc");
    let wrote = d.grouped(|d| {
        d.insert(4, "d")?;
        d.insert(1, "z")?;
        Ok(7)
    });
    assert_eq!(wrote.unwrap(), 7);
    assert_eq!((show(&d).as_str(), d.undo_depth()), ("|zabcd", 1));

    let failed: Result<(), ModelError> = d.grouped(|d| {
        d.insert(1, "y")?;
        d.grouped(|d| d.delete(3..5))?;
        d.insert(99, "out of range")
    });
    assert!(failed.is_err());
    assert_eq!(show(&d), "|zabcd", "everything the failed edit did is gone");
    assert_eq!(
        (d.undo_depth(), d.can_redo(), d.in_undo_group()),
        (1, false, false)
    );
    check_cache(&d);

    assert!(d.undo().unwrap());
    assert_eq!(show(&d), "|abc");
}

#[test]
fn reopening_the_newest_entry_folds_a_late_edit_into_it() {
    let mut d = doc_with("abc");
    assert!(!d.reopen_undo_group(), "there is no entry to join");
    d.insert(4, "d").unwrap();
    d.set_time_ms(60_000);

    assert!(d.reopen_undo_group());
    assert!(!d.reopen_undo_group(), "a group is already open");
    d.insert(1, "z").unwrap();
    assert!(d.end_undo_group());
    assert_eq!((show(&d).as_str(), d.undo_depth()), ("|zabcd", 1));

    assert!(d.reopen_undo_group());
    d.insert(1, "y").unwrap();
    assert!(d.cancel_undo_group().unwrap());
    assert_eq!(
        (show(&d).as_str(), d.undo_depth()),
        ("|zabcd", 1),
        "the entry it joined stays as it was"
    );

    assert!(d.undo().unwrap());
    assert_eq!(show(&d), "|abc");
}

#[test]
fn the_history_keeps_only_its_depth_and_none_when_turned_off() {
    let mut d = doc_with("");
    d.set_history_depth(3);
    for k in 0..23 {
        d.close_history();
        d.insert(1 + k, "x").unwrap();
    }
    assert_eq!(d.undo_depth(), 23, "twenty past the depth is kept");
    d.close_history();
    d.insert(24, "x").unwrap();
    assert_eq!(d.undo_depth(), 3, "one more cuts back to the depth");
    assert_eq!(undo_all(&mut d), 3);
    assert_eq!(show(&d).len(), 1 + 24 - 3, "the oldest edits stay");

    let mut d = typed("ab", &[0, 1_000]);
    assert!(d.undo().unwrap());
    d.set_history_enabled(false);
    assert!(!d.history_enabled());
    d.insert(2, "c").unwrap();
    assert_eq!(
        (d.undo_depth(), d.can_undo(), d.can_redo()),
        (0, false, false)
    );
    assert!(!d.undo().unwrap());
    assert!(!d.redo().unwrap());
    assert_eq!(show(&d), "|ac");

    let failed: Result<(), ModelError> = d.grouped(|d| {
        d.insert(1, "y")?;
        d.insert(99, "out of range")
    });
    assert!(failed.is_err());
    assert_eq!(show(&d), "|ac", "a failed group still rolls back");

    d.set_history_enabled(true);
    assert!(!d.can_undo(), "what was typed while off is not undoable");
    d.insert(3, "d").unwrap();
    assert!(d.undo().unwrap());
    assert_eq!(show(&d), "|ac");
}

#[test]
fn an_unrecorded_change_is_not_undone_and_keeps_what_can_be_redone() {
    let mut d = typed("ab", &[0, 1_000]);
    assert!(d.undo().unwrap());
    d.unrecorded(|d| d.insert(1, "> ")).unwrap();
    assert_eq!((d.undo_depth(), d.redo_depth()), (1, 1));

    assert!(d.redo().unwrap());
    assert_eq!(show(&d), "|> ab");
    d.insert(5, "c").unwrap();
    assert_eq!(undo_all(&mut d), 3);
    assert_eq!(show(&d), "|> ", "the reader's undo leaves it alone");
    check_cache(&d);

    d.grouped(|d| {
        d.insert(3, "x")?;
        d.unrecorded(|d| d.insert(1, "!"))
    })
    .unwrap();
    assert!(d.undo().unwrap());
    assert_eq!(show(&d), "|> ", "inside a group it is the group's");
}

#[test]
fn undo_and_redo_leave_what_a_collaborator_wrote() {
    if !testing::skip_unless_merge() {
        return;
    }
    type Case = (&'static str, Edit, Edit, &'static str, &'static str);
    let cases: [Case; 4] = [
        (
            "my typing, their typing in front",
            |a| a.insert(6, " there").unwrap(),
            |b| b.insert(1, "oh ").unwrap(),
            "|oh hello",
            "|oh hello there",
        ),
        (
            "my deletion, their typing beside it",
            |a| a.delete(2..5).unwrap(),
            |b| b.insert(6, "!").unwrap(),
            "|hello!",
            "|ho!",
        ),
        (
            "my deletion, their typing inside it",
            |a| a.delete(2..5).unwrap(),
            |b| b.insert(3, "EY").unwrap(),
            "|heEYllo",
            "|hEYo",
        ),
        (
            "my split, their typing in the second half",
            |a| {
                a.split_block(3, BlockType::Paragraph).unwrap();
            },
            |b| b.insert(6, "!").unwrap(),
            "|hello!",
            "|he|llo!",
        ),
    ];
    for (name, mine, theirs, undone, redone) in cases {
        let mut a = doc_with("hello");
        let mut b = a.fork().unwrap();
        mine(&mut a);
        theirs(&mut b);
        sync(&mut a, &mut b);

        assert!(a.undo().unwrap(), "{name}");
        assert_eq!(show(&a), undone, "undo of {name}");
        check_cache(&a);
        sync(&mut a, &mut b);

        assert!(a.redo().unwrap(), "{name}");
        assert_eq!(show(&a), redone, "redo of {name}");
        check_cache(&a);
        sync(&mut a, &mut b);
    }
}

#[test]
fn undo_after_a_merge_skips_what_a_collaborator_already_removed_and_keeps_their_formatting() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc_with("hello");
    let mut b = a.fork().unwrap();
    a.insert(6, "xyz").unwrap();
    sync(&mut a, &mut b);
    b.delete(7..8).unwrap();
    b.set_mark(1..6, &Mark::flag(builtin::BOLD), true).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(show(&a), "|helloxz");

    a.set_time_ms(10);
    a.insert(8, "!").unwrap();
    assert_eq!(a.undo_depth(), 2, "a merge in between starts a new entry");
    assert!(a.undo().unwrap());
    assert!(a.undo().unwrap());
    assert_eq!(
        show(&a),
        "|hello",
        "no neighbor went with the missing letter"
    );
    assert!(
        a.spans()
            .iter()
            .any(|span| matches!(span, Span::Text(run) if run.text == "hello" && !run.formatting.is_empty())),
        "their bold stays: {:?}",
        a.spans()
    );
    sync(&mut a, &mut b);

    assert!(b.undo().unwrap());
    assert!(b.undo().unwrap());
    sync(&mut a, &mut b);
    assert_eq!(show(&b), "|helloy", "their undo restores what they deleted");
    assert_eq!(
        a.spans(),
        doc_with("helloy").spans(),
        "and takes their bold off"
    );
}

struct Newer {
    name: &'static str,
    start: fn() -> Document,
    mine: Edit,
    theirs: &'static [Edit],
    then: Edit,
    read: fn(&Document) -> String,
    undone: &'static str,
    redone: &'static str,
}

fn tagged_fox() -> Document {
    let mut d = doc_with("the quick brown fox jumps over the lazy dog");
    let id = d.annotate(1..5, &meta("theme-1", "alice")).unwrap();
    d.annotate(36..40, &meta("theme-2", "alice")).unwrap();
    d.set_annotation_payload(&id, "code", "W").unwrap();
    d
}

fn tag_at(d: &Document, k: usize) -> proseframe::model::Annotated {
    let mut all = tags(d);
    all.sort_by_key(|a| a.payload().str("label").map(str::to_owned));
    all.swap_remove(k)
}

fn tag_reads(d: &Document) -> String {
    let (first, second) = (tag_at(d, 0), tag_at(d, 1));
    let at = |a: &proseframe::model::Annotated| a.range.map_or(0..0, |r| r.start..r.end);
    format!(
        "{:?} code {} note {} | {:?}",
        at(&first),
        first.payload().str("code").unwrap_or("-"),
        first.payload().str("note").unwrap_or("-"),
        at(&second),
    )
}

fn titled() -> Document {
    let mut d = doc_with("title");
    d.set_block_type(0, BlockType::Heading { level: 1 })
        .unwrap();
    d
}

fn title_reads(d: &Document) -> String {
    let block = d.block(0).unwrap().block;
    let level = (1..=6).find(|level| block == Block::from(&BlockType::Heading { level: *level }));
    format!("h{} {}", level.unwrap_or(0), show(d))
}

const NOTES: [&str; 2] = ["card", "notes"];
const NOTE: [&str; 2] = ["card", "note"];
const TITLE: [&str; 2] = ["card", "title"];
const BOX: [&str; 2] = ["card", "box"];
const BOX_NOTES: [&str; 3] = ["card", "box", "notes"];
const BOX_TITLE: [&str; 3] = ["card", "box", "title"];

fn card() -> Document {
    let mut d = doc_with("the quick fox");
    d.create_object("card").unwrap();
    d.object_put(&TITLE, "first").unwrap();
    d.object_put_list(&NOTES).unwrap();
    d.list_push(&NOTES, "old sentence").unwrap();
    d.object_put_text(&NOTE, "old sentence").unwrap();
    d.object_put_map(&BOX).unwrap();
    d.object_put_list(&BOX_NOTES).unwrap();
    d.list_push(&BOX_NOTES, "old sentence").unwrap();
    d.object_put(&BOX_TITLE, "first").unwrap();
    d
}

fn card_reads(d: &Document) -> String {
    let string = |path: &[&str]| {
        d.object_get(path)
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "-".to_owned())
    };
    let list = |path: &[&str]| {
        d.list(path)
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "title {} | notes [{}] | note {} | box {} [{}]",
        string(&TITLE),
        list(&NOTES),
        d.text_attr(&AttrRef::object("card", "note")),
        string(&BOX_TITLE),
        list(&BOX_NOTES),
    )
}

fn many_other_keys(d: &mut Document) {
    for k in 0..270 {
        d.object_put(&["card", &format!("key {k}")], "theirs")
            .unwrap();
    }
}

fn newer_values() -> Vec<Newer> {
    let nothing: Edit = |_| {};
    vec![
        Newer {
            name: "a payload key",
            start: tagged_fox,
            mine: |d| {
                let id = tag_at(d, 0).id;
                d.set_annotation_payload(&id, "code", "X").unwrap();
                d.set_annotation_payload(&id, "note", "mine").unwrap();
            },
            theirs: &[|d| {
                let id = tag_at(d, 0).id;
                d.set_annotation_payload(&id, "code", "Y").unwrap();
            }],
            then: nothing,
            read: tag_reads,
            undone: "1..5 code Y note - | 36..40",
            redone: "1..5 code Y note mine | 36..40",
        },
        Newer {
            name: "a comment's extent",
            start: tagged_fox,
            mine: |d| {
                let id = tag_at(d, 0).id;
                d.move_annotation(&id, 6..10).unwrap();
                d.set_annotation_payload(&id, "note", "wider").unwrap();
            },
            theirs: &[|d| {
                let id = tag_at(d, 0).id;
                d.move_annotation(&id, 21..30).unwrap();
            }],
            then: nothing,
            read: tag_reads,
            undone: "21..30 code W note - | 36..40",
            redone: "21..30 code W note wider | 36..40",
        },
        Newer {
            name: "a comment's extent only I changed",
            start: tagged_fox,
            mine: |d| {
                let id = tag_at(d, 0).id;
                d.move_annotation(&id, 6..10).unwrap();
            },
            theirs: &[|d| {
                let (id, other) = (tag_at(d, 0).id, tag_at(d, 1).id);
                d.move_annotation(&other, 31..34).unwrap();
                d.set_annotation_payload(&id, "note", "theirs").unwrap();
            }],
            then: nothing,
            read: tag_reads,
            undone: "1..5 code W note theirs | 31..34",
            redone: "6..10 code W note theirs | 31..34",
        },
        Newer {
            name: "a heading level",
            start: titled,
            mine: |d| {
                d.set_block_type(0, BlockType::Heading { level: 2 })
                    .unwrap();
            },
            theirs: &[|d| {
                d.set_block_type(0, BlockType::Heading { level: 3 })
                    .unwrap();
            }],
            then: nothing,
            read: title_reads,
            undone: "h3 |title",
            redone: "h3 |title",
        },
        Newer {
            name: "a value they wrote that reads as mine",
            start: card,
            mine: |d| d.object_put(&TITLE, "second").unwrap(),
            theirs: &[|d| {
                d.object_put(&TITLE, "third").unwrap();
                d.object_put(&TITLE, "second").unwrap();
            }],
            then: nothing,
            read: card_reads,
            undone: "title second | notes [old sentence] | note old sentence | box first [old sentence]",
            redone: "title second | notes [old sentence] | note old sentence | box first [old sentence]",
        },
        Newer {
            name: "a value they wrote that reads as mine, in a large change",
            start: card,
            mine: |d| d.object_put(&TITLE, "second").unwrap(),
            theirs: &[|d| {
                d.object_put(&TITLE, "third").unwrap();
                d.object_put(&TITLE, "second").unwrap();
                many_other_keys(d);
            }],
            then: nothing,
            read: card_reads,
            undone: "title second | notes [old sentence] | note old sentence | box first [old sentence]",
            redone: "title second | notes [old sentence] | note old sentence | box first [old sentence]",
        },
        Newer {
            name: "a key I removed, they wrote and then removed",
            start: card,
            mine: |d| assert!(d.object_delete(&TITLE).unwrap()),
            theirs: &[
                |d| d.object_put(&TITLE, "theirs").unwrap(),
                |d| assert!(d.object_delete(&TITLE).unwrap()),
            ],
            then: nothing,
            read: card_reads,
            undone: "title - | notes [old sentence] | note old sentence | box first [old sentence]",
            redone: "title - | notes [old sentence] | note old sentence | box first [old sentence]",
        },
        Newer {
            name: "a key I removed, they wrote and removed in one change",
            start: card,
            mine: |d| assert!(d.object_delete(&TITLE).unwrap()),
            theirs: &[|d| {
                d.object_put(&TITLE, "theirs").unwrap();
                assert!(d.object_delete(&TITLE).unwrap());
            }],
            then: nothing,
            read: card_reads,
            undone: "title - | notes [old sentence] | note old sentence | box first [old sentence]",
            redone: "title - | notes [old sentence] | note old sentence | box first [old sentence]",
        },
        Newer {
            name: "a key I removed, they wrote and removed in a large change",
            start: card,
            mine: |d| assert!(d.object_delete(&TITLE).unwrap()),
            theirs: &[|d| {
                d.object_put(&TITLE, "theirs").unwrap();
                assert!(d.object_delete(&TITLE).unwrap());
                many_other_keys(d);
            }],
            then: nothing,
            read: card_reads,
            undone: "title - | notes [old sentence] | note old sentence | box first [old sentence]",
            redone: "title - | notes [old sentence] | note old sentence | box first [old sentence]",
        },
        Newer {
            name: "a list I replaced",
            start: card,
            mine: |d| d.object_put_list(&NOTES).unwrap(),
            theirs: &[|d| d.list_push(&NOTES, "their sentence").unwrap()],
            then: nothing,
            read: card_reads,
            undone: "title first | notes [their sentence] | note old sentence | box first [old sentence]",
            redone: "title first | notes [their sentence] | note old sentence | box first [old sentence]",
        },
        Newer {
            name: "a field I replaced",
            start: card,
            mine: |d| d.object_put_text(&NOTE, "local").unwrap(),
            theirs: &[|d| {
                let note = AttrRef::object("card", "note");
                d.edit_text_attr(&note, &[Splice::insert(5, " and theirs")])
                    .unwrap();
            }],
            then: nothing,
            read: card_reads,
            undone: "title first | notes [old sentence] | note local and theirs | box first [old sentence]",
            redone: "title first | notes [old sentence] | note local and theirs | box first [old sentence]",
        },
        Newer {
            name: "a list and a field only I wrote in",
            start: card,
            mine: |d| {
                let note = AttrRef::object("card", "note");
                d.object_put_list(&NOTES).unwrap();
                d.object_put_text(&NOTE, "local").unwrap();
                d.list_push(&NOTES, "mine").unwrap();
                d.edit_text_attr(&note, &[Splice::insert(5, " and mine")])
                    .unwrap();
            },
            theirs: &[|d| d.object_put(&TITLE, "theirs").unwrap()],
            then: nothing,
            read: card_reads,
            undone: "title theirs | notes [old sentence] | note old sentence | box first [old sentence]",
            redone: "title theirs | notes [mine] | note local and mine | box first [old sentence]",
        },
        Newer {
            name: "an object an earlier undo brought back",
            start: card,
            mine: |d| {
                d.object_put_list(&BOX_NOTES).unwrap();
                d.object_put(&BOX_TITLE, "second").unwrap();
            },
            theirs: &[|d| {
                d.list_push(&BOX_NOTES, "their sentence").unwrap();
                d.object_put(&BOX_TITLE, "third").unwrap();
                d.object_put(&BOX_TITLE, "second").unwrap();
            }],
            then: |d| {
                d.close_history();
                assert!(d.object_delete(&BOX).unwrap());
                assert!(d.undo().unwrap());
            },
            read: card_reads,
            undone: "title first | notes [old sentence] | note old sentence | box second [their sentence]",
            redone: "title first | notes [old sentence] | note old sentence | box second [their sentence]",
        },
    ]
}

#[test]
fn undo_and_redo_leave_a_newer_value_a_teammate_wrote_and_take_back_the_rest_of_my_step() {
    for merged in [false, true] {
        if merged && !testing::skip_unless_merge() {
            continue;
        }
        let how = if merged { "merged" } else { "unrecorded" };
        for row in newer_values() {
            let name = row.name;
            let mut a = (row.start)();
            a.close_history();
            a.grouped(|d| {
                (row.mine)(d);
                Ok(())
            })
            .unwrap();
            for change in row.theirs {
                if merged {
                    let mut b = a.fork().unwrap();
                    change(&mut b);
                    sync(&mut a, &mut b);
                } else {
                    a.unrecorded(|d| {
                        change(d);
                        Ok(())
                    })
                    .unwrap();
                }
            }
            (row.then)(&mut a);

            assert!(a.undo().unwrap(), "{name}, {how}");
            assert_eq!((row.read)(&a), row.undone, "undo of {name}, {how}");
            check_cache(&a);
            assert!(a.redo().unwrap(), "{name}, {how}");
            assert_eq!((row.read)(&a), row.redone, "redo of {name}, {how}");
            check_cache(&a);
        }
    }
}

fn hello_with_a_float_mark() -> Document {
    use proseframe::adapter::store::{Expand, Kind, ObjectId};
    use proseframe::store::{Map, Scalar, Value};
    let mut store = testing::fresh_store();
    let root = ObjectId::root();
    store
        .put(&root, "id", Scalar::from("another-writer"))
        .unwrap();
    store.put_object(&root, "content", Kind::Text).unwrap();
    store.put_object(&root, "meta", Kind::Map).unwrap();
    store.put_object(&root, "objects", Kind::Map).unwrap();
    let mut block = Map::new();
    block.insert(
        "type".into(),
        Value::Scalar(Scalar::from(builtin::PARAGRAPH)),
    );
    store.insert_block(0, &block).unwrap();
    store.insert_text(1, "hello").unwrap();
    store
        .mark(1..6, "font-size", Some(Scalar::F64(12.5)), Expand::After)
        .unwrap();
    store.commit();
    Document::open(store, Schema::builtin()).unwrap()
}

#[test]
fn undo_of_a_deletion_restores_what_another_writer_stored_that_this_schema_cannot_read() {
    let mut writer = testing::fresh_with_schema(common::schema());
    writer.insert(1, "hello world").unwrap();
    let id = writer.annotate(1..6, &meta("theme", "alice")).unwrap();
    let mut here = testing::reload_with_schema(&mut writer, Schema::builtin());
    here.delete(1..6).unwrap();
    assert!(here.undo().unwrap());
    assert_eq!(show(&here), "|hello world");
    check_cache(&here);
    let back = testing::reload_with_schema(&mut here, common::schema());
    assert_eq!(
        back.annotation(&id).and_then(|a| a.range),
        Some(r(1, 6)),
        "an annotation of a kind this schema does not declare"
    );

    let mut d = hello_with_a_float_mark();
    d.delete(1..6).unwrap();
    assert!(d.undo().unwrap());
    assert_eq!(show(&d), "|hello");
    check_cache(&d);
    assert!(d.marks_at(2).iter().any(|m| m.name == "font-size"));
    if !testing::skip_unless_persist() {
        return;
    }
    let stored = testing::load_store(&d.save().unwrap()).unwrap();
    assert_eq!(
        stored.marks_at(2).get("font-size"),
        Some(&proseframe::store::Scalar::F64(12.5)),
        "a mark value this schema has no type for"
    );
}

#[test]
fn undo_of_a_mixed_mark_change_follows_the_letters_through_a_teammates_insert() {
    if !testing::skip_unless_merge() {
        return;
    }
    let marks = [
        Mark::flag(builtin::BOLD),
        Mark::with_attr(builtin::LINK, "href", "https://example.com"),
    ];
    for mark in marks {
        let mut a = doc_with("abcd");
        a.set_mark(1..3, &mark, true).unwrap();
        let mut a = testing::without_history(&mut a);
        let mut b = a.fork().unwrap();
        a.set_mark(1..5, &mark, false).unwrap();
        b.insert(2, "X").unwrap();
        sync(&mut a, &mut b);
        assert_eq!(show(&a), "|aXbcd");
        let marked = |d: &Document| -> Vec<bool> {
            (1..6).map(|pos| d.marks_at(pos).contains(&mark)).collect()
        };
        let merged = marked(&a);

        assert!(a.undo().unwrap());
        assert_eq!(
            marked(&a),
            [true, merged[1], true, false, false],
            "a and b get {mark:?} back; their X keeps what the merge gave it"
        );
        check_cache(&a);
        assert!(a.redo().unwrap());
        assert_eq!(marked(&a), merged, "redo of {mark:?}");
        check_cache(&a);
        sync(&mut a, &mut b);
    }
}

#[test]
fn undo_over_an_unrecorded_rule_gives_the_restored_text_a_paragraph() {
    let mut d = doc_with("ab");
    d.split_block(3, BlockType::Paragraph).unwrap();
    d.insert(4, "cd").unwrap();
    d.close_history();
    d.delete(4..6).unwrap();
    d.unrecorded(|d| d.set_block_type(1, Block::new(builtin::HORIZONTAL_RULE)))
        .unwrap();
    assert_eq!(d.validate(), vec![]);

    assert!(d.undo().unwrap());
    assert_eq!(d.validate(), vec![], "after undo");
    assert!(show(&d).ends_with("cd"), "{}", show(&d));
    check_cache(&d);
    assert!(d.redo().unwrap());
    assert_eq!(d.validate(), vec![], "after redo");
    check_cache(&d);
}
