use std::cell::RefCell;

use proseframe::document::{Feature, Kit, Plugin, PluginKey, Read, suggest as feature};
use proseframe::engine::suggest::{
    self, DELETION, INSERTION, PartKind, accept_command, reject_command,
};
use proseframe::engine::{Command, Editor, Granularity, Selection};
use proseframe::model::{Block, Document, Mark, Schema, builtin, testing};

use crate::engine::common::editors::{document_of, every_block};

type Doc = RefCell<Editor>;

fn schema() -> Schema {
    Kit::new(Schema::builtin(), every_block(&Schema::builtin()))
        .with(feature::feature())
        .unwrap()
        .schema()
        .clone()
}

fn editor(texts: &[&str], author: &str) -> Doc {
    let blocks: Vec<(Block, &str)> = texts
        .iter()
        .map(|text| (Block::new(builtin::PARAGRAPH), *text))
        .collect();
    suggesting(document_of(schema(), &blocks), author)
}

fn suggesting(doc: Document, author: &str) -> Doc {
    let config = every_block(doc.schema());
    let mut editor = Editor::with_document(doc, config);
    editor.add_feature(feature::feature()).unwrap();
    editor.set_author(author);
    editor.set_time_ms(1_000);
    let doc = RefCell::new(editor);
    set_suggesting(&doc, true);
    doc
}

fn set_suggesting(doc: &Doc, on: bool) {
    doc.borrow_mut()
        .plugin_mut(&feature::KEY)
        .unwrap()
        .set_suggesting(on);
}

fn on<T>(doc: &Doc, f: impl FnOnce(&mut Editor) -> T) -> T {
    f(&mut doc.borrow_mut())
}

fn fork(doc: &Doc) -> Document {
    on(doc, |ed| ed.document_mut().fork().unwrap())
}

fn take_in(doc: &Doc, other: &mut Document) {
    on(doc, |ed| ed.merge(other)).unwrap();
}

fn give(doc: &Doc, other: &mut Document) {
    on(doc, |ed| other.merge(ed.document_mut())).unwrap();
}

fn caret(doc: &Doc, pos: usize) {
    on(doc, |ed| ed.set_selection(Selection::caret(pos))).unwrap();
}

fn select(doc: &Doc, from: usize, to: usize) {
    on(doc, |ed| ed.set_selection(Selection::new(from, to))).unwrap();
}

fn run(doc: &Doc, command: Command) {
    let outcome = on(doc, |ed| ed.execute(command)).unwrap();
    assert!(outcome.is_applied(), "{outcome:?}");
}

fn shown(doc: &Doc) -> String {
    on(doc, |ed| marked(ed.document()))
}

fn plain(doc: &Doc) -> String {
    on(doc, |ed| text(ed.document()))
}

fn all(doc: &Doc) -> Vec<suggest::Suggestion> {
    on(doc, |ed| suggest::suggestions(ed.document()))
}

fn text(doc: &Document) -> String {
    (0..doc.block_count())
        .map(|i| doc.block_text(i).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("|")
}

fn marked(doc: &Document) -> String {
    let mut out = String::new();
    for block in doc.blocks() {
        if block.index > 0 {
            out.push('|');
        }
        for run in doc.block_runs(block.index).unwrap().iter() {
            let ins = run.formatting.iter().any(|m| m.name == INSERTION);
            let del = run.formatting.iter().any(|m| m.name == DELETION);
            let t = run.text.clone();
            match (ins, del) {
                (true, true) => out.push_str(&format!("±[{t}]")),
                (true, false) => out.push_str(&format!("+[{t}]")),
                (false, true) => out.push_str(&format!("-[{t}]")),
                _ => out.push_str(&t),
            }
        }
    }
    out
}

#[test]
fn typing_while_suggesting_inserts_marked_text_as_one_suggestion() {
    let ed = editor(&["The rent came first."], "ana");
    caret(&ed, 9);
    for c in ["n", "e", "w", " "] {
        run(&ed, Command::InsertText(c.into()));
    }
    assert_eq!(shown(&ed), "The rent+[new ] came first.");
    let all = all(&ed);
    assert_eq!(all.len(), 1, "one suggestion while typing on: {all:?}");
    assert_eq!(all[0].author.as_deref(), Some("ana"));
    assert_eq!(all[0].time, Some(1_000));
}

#[test]
fn deleting_marks_text_and_keeps_it_until_decided() {
    let ed = editor(&["The rent came first."], "ana");
    caret(&ed, 10);
    for _ in 0..5 {
        run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    }
    assert_eq!(plain(&ed), "The rent came first.", "nothing removed");
    assert_eq!(shown(&ed), "The -[rent ]came first.");
    assert_eq!(
        on(&ed, |e| e.selection().head()),
        5,
        "the caret before the struck text"
    );
    assert_eq!(all(&ed).len(), 1, "one deletion");
}

#[test]
fn backspace_steps_over_text_already_deleted() {
    let ed = editor(&["abcdef"], "ana");
    select(&ed, 3, 5);
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(shown(&ed), "ab-[cd]ef");
    caret(&ed, 5);
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(shown(&ed), "a-[bcd]ef", "the b went, past cd");
}

#[test]
fn typing_over_a_selection_is_one_replace() {
    let ed = editor(&["The rent came first."], "ana");
    select(&ed, 5, 9);
    run(&ed, Command::InsertText("bills".into()));
    assert_eq!(shown(&ed), "The -[rent]+[bills] came first.");
    let all = all(&ed);
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(all[0].has(PartKind::Deletion) && all[0].has(PartKind::Insertion));
}

#[test]
fn deleting_ones_own_insertion_removes_it_for_real() {
    let ed = editor(&["abc"], "ana");
    caret(&ed, 4);
    run(&ed, Command::InsertText("xyz".into()));
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(shown(&ed), "abc+[xy]");
    select(&ed, 1, 6);
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(shown(&ed), "-[abc]", "own text gone, the rest struck");
}

fn ab_inserted_with_x_typed_inside() -> (Doc, Document) {
    let ed = editor(&["cd"], "ann");
    caret(&ed, 1);
    run(&ed, Command::InsertText("ab".into()));
    let mut ben = fork(&ed);
    ben.insert(2, "X").unwrap();
    (ed, ben)
}

#[test]
fn deleting_ones_own_insertion_marks_a_teammates_letters_inside_it_deleted() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (ed, mut ben) = ab_inserted_with_x_typed_inside();
    assert_eq!(marked(&ben), "+[a]X+[b]cd", "as soon as it is typed");
    take_in(&ed, &mut ben);
    assert_eq!(shown(&ed), "+[a]X+[b]cd");
    select(&ed, 1, 4);
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(shown(&ed), "-[X]cd");
    give(&ed, &mut ben);
    assert_eq!(marked(&ben), "-[X]cd");

    let (ed, mut ben) = ab_inserted_with_x_typed_inside();
    give(&ed, &mut ben);
    let other = suggesting(ben, "ann");
    select(&other, 1, 4);
    run(&other, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(shown(&other), "-[X]cd");
    on(&other, |o| take_in(&ed, o.document_mut()));
    assert_eq!(shown(&ed), "-[X]cd");
}

#[test]
fn another_authors_insertion_is_struck_on_top_of_it() {
    let ed = editor(&["abc"], "ana");
    caret(&ed, 4);
    run(&ed, Command::InsertText("xyz".into()));
    let ben = suggesting(on(&ed, |e| e.document().scratch_copy()), "ben");
    select(&ben, 5, 7);
    run(&ben, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(shown(&ben), "abc+[x]±[yz]");
    assert_eq!(all(&ben).len(), 2);
}

#[test]
fn formatting_while_suggesting_is_made_and_recorded() {
    let ed = editor(&["The rent came first."], "ana");
    select(&ed, 5, 9);
    run(&ed, Command::ToggleFormat(Mark::flag(builtin::BOLD)));
    let bold = |ed: &Doc| {
        on(ed, |e| {
            e.document()
                .marks_at(6)
                .iter()
                .any(|m| m.name == builtin::BOLD)
        })
    };
    assert!(bold(&ed));
    let made = all(&ed);
    assert_eq!(made.len(), 1);
    let format = made[0].format.clone().unwrap();
    assert_eq!((format.mark.as_str(), format.on), (builtin::BOLD, true));
    let id = made[0].id.clone();
    run(&ed, reject_command(Some(&id)));
    assert!(!bold(&ed));
    assert!(all(&ed).is_empty());
}

#[test]
fn accepting_and_rejecting_a_replace() {
    for (accepting, expect) in [
        (true, "The bills came first."),
        (false, "The rent came first."),
    ] {
        let ed = editor(&["The rent came first."], "ana");
        select(&ed, 5, 9);
        run(&ed, Command::InsertText("bills".into()));
        let id = all(&ed)[0].id.clone();
        let command = if accepting {
            accept_command(Some(&id))
        } else {
            reject_command(Some(&id))
        };
        run(&ed, command);
        assert_eq!(shown(&ed), expect);
        assert!(
            !on(&ed, |e| e.document().has_object(&suggest::object_name(&id))),
            "its side object goes with it"
        );
        run(&ed, Command::Undo);
        assert_eq!(shown(&ed), "The -[rent]+[bills] came first.");
    }
}

#[test]
fn accepting_a_deletion_across_a_paragraph_break_joins_them() {
    let ed = editor(&["First one.", "Second one."], "ana");
    let start = 7;
    let end = on(&ed, |e| e.document().block(1).unwrap().range.start) + 1 + 7;
    select(&ed, start, end);
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(shown(&ed), "First -[one.]|-[Second ]one.");
    run(&ed, accept_command(None));
    assert_eq!(plain(&ed), "First one.");
}

#[test]
fn accepting_a_whole_paragraphs_deletion_removes_the_paragraph() {
    let ed = editor(&["Keep.", "Gone entirely.", "Keep too."], "ana");
    let block = on(&ed, |e| e.document().block(1).unwrap().range);
    select(&ed, block.start + 1, block.end);
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    run(&ed, accept_command(None));
    assert_eq!(plain(&ed), "Keep.|Keep too.");
}

#[test]
fn accept_all_and_reject_all() {
    for (accepting, expect) in [(true, "one and  three"), (false, "one two three")] {
        let ed = editor(&["one two three"], "ana");
        caret(&ed, 4);
        run(&ed, Command::InsertText(" and".into()));
        select(&ed, 9, 12);
        run(&ed, Command::DeleteBackward(Granularity::Grapheme));
        assert_eq!(shown(&ed), "one+[ and] -[two] three");
        run(
            &ed,
            if accepting {
                accept_command(None)
            } else {
                reject_command(None)
            },
        );
        assert_eq!(plain(&ed), expect);
        assert!(all(&ed).is_empty());
    }
}

#[test]
fn off_edits_as_usual_and_a_cut_is_refused_while_on() {
    let ed = editor(&["abc"], "ana");
    set_suggesting(&ed, false);
    caret(&ed, 4);
    run(&ed, Command::InsertText("d".into()));
    assert_eq!(shown(&ed), "abcd");
    set_suggesting(&ed, true);
    select(&ed, 1, 3);
    let outcome = on(&ed, |e| e.execute(Command::Cut)).unwrap();
    assert!(!outcome.is_applied());
    assert_eq!(plain(&ed), "abcd");
}

struct Shouty;

impl Plugin for Shouty {
    fn rewrite(&self, command: &Command, _doc: &Read<'_>) -> Option<Command> {
        match command {
            Command::InsertText(t) if t != "X" => Some(Command::InsertText("X".into())),
            _ => None,
        }
    }
}

static SHOUTY: PluginKey<Shouty> = PluginKey::new("shouty");

#[test]
fn a_plugin_put_on_earlier_is_consulted_before_the_ones_after_it() {
    let ed = editor(&["ab"], "ana");
    on(&ed, |e| {
        e.add_feature(Feature::new("shouty").plugin(&SHOUTY, || Shouty))
    })
    .unwrap();
    let names = on(&ed, |e| {
        e.plugin_names()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    });
    assert_eq!(names, [suggest::PLUGIN, "shouty"]);
    caret(&ed, 3);
    run(&ed, Command::InsertText("c".into()));
    assert_eq!(shown(&ed), "ab+[c]", "the suggesting plugin saw it first");
}

fn hello_deleted_with_zz_typed_inside() -> (Doc, Document) {
    let ed = editor(&["hello world"], "ann");
    let mut ben = fork(&ed);
    select(&ed, 1, 6);
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(shown(&ed), "-[hello] world");
    ben.insert(3, "ZZ").unwrap();
    (ed, ben)
}

#[test]
fn accepting_a_deletion_keeps_a_teammates_words_typed_inside_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (ed, mut ben) = hello_deleted_with_zz_typed_inside();
    take_in(&ed, &mut ben);
    assert_eq!(plain(&ed), "heZZllo world");
    run(&ed, accept_command(None));
    assert_eq!(shown(&ed), "ZZ world");
    give(&ed, &mut ben);
    assert_eq!(
        marked(&ben),
        "ZZ world",
        "the same on the teammate's replica"
    );

    let (ed, mut ben) = hello_deleted_with_zz_typed_inside();
    give(&ed, &mut ben);
    assert_eq!(text(&ben), "heZZllo world");
    assert_eq!(suggest::accept_all(&mut ben).unwrap(), 1);
    assert_eq!(
        marked(&ben),
        "ZZ world",
        "accepted on the replica that merged the other way"
    );
    take_in(&ed, &mut ben);
    assert_eq!(shown(&ed), "ZZ world");
}

#[test]
fn undoing_an_accept_with_a_teammates_words_inside_restores_it_and_accepts_again() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (ed, mut ben) = hello_deleted_with_zz_typed_inside();
    take_in(&ed, &mut ben);
    let before = shown(&ed);
    let id = all(&ed)[0].id.clone();
    run(&ed, accept_command(Some(&id)));
    assert_eq!(shown(&ed), "ZZ world");
    run(&ed, Command::Undo);
    assert_eq!(shown(&ed), before);
    run(&ed, accept_command(Some(&id)));
    assert_eq!(shown(&ed), "ZZ world");
}

#[test]
fn a_teammates_words_inside_a_suggestion_are_theirs_from_the_moment_they_meet() {
    if !testing::skip_unless_merge() {
        return;
    }
    type Typed = fn(&mut Document);
    let inside: Typed = |ben| ben.insert(3, "ZZ").unwrap();
    let beside_a_letter_then_deleted: Typed = |ben| {
        ben.insert(2, "ZZ").unwrap();
        ben.delete(1..2).unwrap();
    };
    for (deleting, typed, met, removed) in [
        (true, inside, "-[he]ZZ-[llo] world", "ZZ world"),
        (false, inside, "+[he]ZZ+[llo] world", "ZZ world"),
        (
            true,
            beside_a_letter_then_deleted,
            "ZZ-[ello] world",
            "ZZ world",
        ),
        (
            false,
            beside_a_letter_then_deleted,
            "ZZ+[ello] world",
            "ZZ world",
        ),
    ] {
        for ed_first in [true, false] {
            let what = format!("{met}, the suggestion's replica first {ed_first}");
            let ed = editor(&[if deleting { "hello world" } else { " world" }], "ann");
            let mut ben = deleting.then(|| fork(&ed));
            if deleting {
                select(&ed, 1, 6);
                run(&ed, Command::DeleteBackward(Granularity::Grapheme));
            } else {
                caret(&ed, 1);
                run(&ed, Command::InsertText("hello".into()));
            }
            let mut ben = ben.take().unwrap_or_else(|| fork(&ed));
            typed(&mut ben);
            if ed_first {
                take_in(&ed, &mut ben);
                give(&ed, &mut ben);
            } else {
                give(&ed, &mut ben);
                take_in(&ed, &mut ben);
            }
            assert_eq!(shown(&ed), met, "{what}");
            assert_eq!(marked(&ben), met, "{what}");
            let decide = if deleting {
                accept_command
            } else {
                reject_command
            };
            run(&ed, decide(None));
            assert_eq!(shown(&ed), removed, "{what}");
            run(&ed, Command::Undo);
            assert_eq!(shown(&ed), met, "{what}: undone");
            let mut later = on(&ed, |e| {
                testing::reload_with_schema(e.document_mut(), schema())
            });
            let decided = if deleting {
                suggest::accept_all(&mut later)
            } else {
                suggest::reject_all(&mut later)
            };
            assert_eq!(decided.unwrap(), 1, "{what}");
            assert_eq!(marked(&later), removed, "{what}: undone and loaded");
            give(&ed, &mut ben);
            assert_eq!(marked(&ben), met, "{what}: the undo, on the other replica");
        }
    }
}

#[test]
fn a_letter_undo_wrote_again_inside_a_suggestion_is_decided_with_it_after_a_load() {
    for redo in [false, true] {
        let ed = editor(&["hello world"], "ann");
        select(&ed, 1, 6);
        run(&ed, Command::DeleteBackward(Granularity::Grapheme));
        on(&ed, |e| {
            let doc = e.document_mut();
            doc.close_history();
            doc.delete(3..4).unwrap();
        });
        assert_eq!(shown(&ed), "-[helo] world");
        run(&ed, Command::Undo);
        if redo {
            run(&ed, Command::Redo);
            run(&ed, Command::Undo);
        }
        assert_eq!(shown(&ed), "-[hello] world");
        let mut later = on(&ed, |e| {
            testing::reload_with_schema(e.document_mut(), schema())
        });
        assert_eq!(suggest::accept_all(&mut later).unwrap(), 1);
        assert_eq!(marked(&later), " world", "redone {redo}");
    }
}

fn hello_inserted_with_zz_typed_inside() -> (Doc, Document) {
    let ed = editor(&[" world"], "ann");
    caret(&ed, 1);
    run(&ed, Command::InsertText("hello".into()));
    assert_eq!(shown(&ed), "+[hello] world");
    let mut ben = fork(&ed);
    ben.insert(3, "ZZ").unwrap();
    (ed, ben)
}

#[test]
fn rejecting_an_insertion_keeps_a_teammates_words_typed_inside_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (ed, mut ben) = hello_inserted_with_zz_typed_inside();
    take_in(&ed, &mut ben);
    assert_eq!(plain(&ed), "heZZllo world");
    run(&ed, reject_command(None));
    assert_eq!(shown(&ed), "ZZ world");
    give(&ed, &mut ben);
    assert_eq!(marked(&ben), "ZZ world");

    let (ed, mut ben) = hello_inserted_with_zz_typed_inside();
    give(&ed, &mut ben);
    assert_eq!(suggest::reject_all(&mut ben).unwrap(), 1);
    assert_eq!(marked(&ben), "ZZ world");
    take_in(&ed, &mut ben);
    assert_eq!(shown(&ed), "ZZ world");
}

#[test]
fn a_suggestion_from_before_its_characters_were_recorded_is_decided_by_its_marks() {
    let ed = editor(&["hello world"], "ann");
    select(&ed, 1, 6);
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    let id = all(&ed)[0].id.clone();
    let name = suggest::object_name(&id);
    on(&ed, |ed| {
        let doc = ed.document_mut();
        let keys: Vec<String> = match doc.object_get(&[&name]) {
            Some(proseframe::model::ObjectValue::Map(map)) => map.into_keys().collect(),
            other => panic!("{other:?}"),
        };
        for key in keys {
            if key != "author" && key != "time" {
                doc.object_delete(&[&name, &key]).unwrap();
            }
        }
        doc.insert(3, "ZZ").unwrap();
    });
    assert_eq!(shown(&ed), "-[heZZllo] world");
    run(&ed, accept_command(Some(&id)));
    assert_eq!(plain(&ed), " world");
}

#[test]
fn a_suggested_insertion_undone_redone_and_reloaded_is_still_rejected_whole() {
    let ed = editor(&[" world"], "ann");
    caret(&ed, 1);
    run(&ed, Command::InsertText("hello".into()));
    run(&ed, Command::Undo);
    run(&ed, Command::Redo);
    assert_eq!(shown(&ed), "+[hello] world");
    let mut doc = on(&ed, |e| {
        testing::reload_with_schema(e.document_mut(), schema())
    });
    assert_eq!(suggest::reject_all(&mut doc).unwrap(), 1);
    assert_eq!(text(&doc), " world");
}

#[test]
fn the_redone_end_of_a_suggested_insertion_is_still_rejected_with_it_after_a_load() {
    let ed = editor(&[" world"], "ann");
    caret(&ed, 1);
    run(&ed, Command::InsertText("hel".into()));
    on(&ed, |e| e.document_mut().close_history());
    run(&ed, Command::InsertText("lo".into()));
    assert_eq!(all(&ed).len(), 1);
    run(&ed, Command::Undo);
    assert_eq!(shown(&ed), "+[hel] world");
    run(&ed, Command::Redo);
    let mut doc = on(&ed, |e| {
        testing::reload_with_schema(e.document_mut(), schema())
    });
    assert_eq!(suggest::reject_all(&mut doc).unwrap(), 1);
    assert_eq!(text(&doc), " world");
}

#[test]
fn opposite_decisions_at_once_delete_both_parts_and_each_undo_brings_its_side_back() {
    if !testing::skip_unless_merge() {
        return;
    }
    let ben = editor(&["the cat sat"], "ann");
    select(&ben, 5, 8);
    run(&ben, Command::InsertText("dog".into()));
    assert_eq!(shown(&ben), "the -[cat]+[dog] sat");
    let cleo = suggesting(fork(&ben), "cleo");
    run(&ben, accept_command(None));
    run(&cleo, reject_command(None));
    on(&cleo, |c| take_in(&ben, c.document_mut()));
    on(&ben, |b| take_in(&cleo, b.document_mut()));
    assert_eq!(shown(&ben), "the  sat");
    assert_eq!(shown(&cleo), "the  sat");
    run(&ben, Command::Undo);
    assert_eq!(shown(&ben), "the -[cat] sat");
    run(&cleo, Command::Undo);
    assert_eq!(shown(&cleo), "the +[dog] sat");
}

fn decided_while_a_teammate_typed_inside(deleting: bool, accepting: bool) -> (Doc, Document) {
    let (ed, ben) = if deleting {
        hello_deleted_with_zz_typed_inside()
    } else {
        hello_inserted_with_zz_typed_inside()
    };
    run(
        &ed,
        if accepting {
            accept_command(None)
        } else {
            reject_command(None)
        },
    );
    (ed, ben)
}

fn assert_plain_and_left_by_every_decision(doc: &mut Document, expect: &str, case: &str) {
    assert_eq!(text(doc), expect, "{case}");
    assert!(
        suggest::suggestions(doc).is_empty(),
        "{case}: the teammate's letters are no suggestion"
    );
    let mut later = doc.fork().unwrap();
    assert_eq!(suggest::accept_all(&mut later).unwrap(), 0, "{case}");
    assert_eq!(text(&later), expect, "{case}: a later accept-all");
    let mut later = doc.fork().unwrap();
    assert_eq!(suggest::reject_all(&mut later).unwrap(), 0, "{case}");
    assert_eq!(text(&later), expect, "{case}: a later reject-all");
}

#[test]
fn a_decision_made_while_a_teammate_types_inside_leaves_their_letters_plain() {
    if !testing::skip_unless_merge() {
        return;
    }
    for (deleting, accepting, expect) in [
        (true, true, "ZZ world"),
        (true, false, "heZZllo world"),
        (false, true, "heZZllo world"),
        (false, false, "ZZ world"),
    ] {
        let case = format!("deleting {deleting}, accepting {accepting}");
        let (ed, mut ben) = decided_while_a_teammate_typed_inside(deleting, accepting);
        take_in(&ed, &mut ben);
        on(&ed, |e| {
            assert_plain_and_left_by_every_decision(e.document_mut(), expect, &case)
        });

        let (ed, mut ben) = decided_while_a_teammate_typed_inside(deleting, accepting);
        give(&ed, &mut ben);
        assert_plain_and_left_by_every_decision(&mut ben, expect, &format!("{case}, ben"));
    }
}

#[test]
fn backspace_over_a_teammates_letters_left_by_a_decision_marks_them_deleted() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (ed, mut ben) = decided_while_a_teammate_typed_inside(true, true);
    take_in(&ed, &mut ben);
    assert_eq!(plain(&ed), "ZZ world");
    caret(&ed, 3);
    run(&ed, Command::DeleteBackward(Granularity::Grapheme));
    let all = all(&ed);
    assert_eq!(all.len(), 1, "{all:?}");
    let deleted: Vec<_> = all[0]
        .parts_of(PartKind::Deletion)
        .map(|p| p.range)
        .collect();
    assert_eq!(
        deleted,
        vec![proseframe::model::Range::new(2, 3)],
        "one Z, not both"
    );
    run(&ed, accept_command(None));
    assert_eq!(plain(&ed), "Z world");
}

fn copied_suggestion() -> proseframe::engine::ClipboardPayload {
    let source = editor(&[" world"], "ann");
    caret(&source, 1);
    run(&source, Command::InsertText("hello".into()));
    assert_eq!(shown(&source), "+[hello] world");
    select(&source, 1, 6);
    on(&source, |e| e.copy_selection()).expect("a selection copies")
}

#[test]
fn a_paste_with_suggesting_off_brings_no_suggestion_marks() {
    let payload = copied_suggestion();
    for (route, payload) in [
        ("fragment", payload.clone()),
        (
            "html",
            proseframe::engine::ClipboardPayload {
                fragment: None,
                ..payload
            },
        ),
    ] {
        let ed = editor(&["ab"], "ben");
        set_suggesting(&ed, false);
        caret(&ed, 2);
        run(&ed, Command::Paste(payload));
        assert_eq!(shown(&ed), "ahellob", "{route}");
        assert!(all(&ed).is_empty(), "{route}");
        assert_eq!(
            on(&ed, |e| suggest::accept_all(e.document_mut())).unwrap(),
            0,
            "{route}"
        );
        assert_eq!(
            on(&ed, |e| suggest::reject_all(e.document_mut())).unwrap(),
            0,
            "{route}"
        );
        assert_eq!(plain(&ed), "ahellob", "{route}");
    }
}

#[test]
fn a_paste_with_suggesting_on_is_the_pasters_suggestion() {
    let payload = copied_suggestion();
    let ed = editor(&["ab"], "ben");
    caret(&ed, 2);
    run(&ed, Command::Paste(payload));
    assert_eq!(shown(&ed), "a+[hello]b");
    let all = all(&ed);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].author.as_deref(), Some("ben"));
    assert_eq!(
        on(&ed, |e| suggest::reject_all(e.document_mut())).unwrap(),
        1
    );
    assert_eq!(plain(&ed), "ab");
}
