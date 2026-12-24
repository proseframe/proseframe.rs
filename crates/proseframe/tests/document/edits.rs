use std::cell::Cell;
use std::rc::Rc;

use proseframe::Document;
use proseframe::document::testing::Chosen;
use proseframe::document::{Access, Edit, EditOptions, Error, Initial};
use proseframe::engine::drawn::{DrawnPreview, TextEnd};
use proseframe::engine::{Command, Outcome, Rejection};
use proseframe::model::{
    self, BlockType, DocumentId, Mark, MarkSpec, ModelError, Schema, builtin, testing,
};
use proseframe::store::{Map, StoreError, Value};
use proseframe::view::clock::Clock;

use super::{handle, paragraphs_of, profile, session, texts, type_text, undo};

#[test]
fn an_undoable_edit_is_one_undo_entry_of_its_own_never_joined_with_typing() {
    let (doc, _clock) = handle(&["ab"]);
    type_text(&doc, "c");
    doc.edit(EditOptions::undoable("Add the date"), |w| {
        let d = w.insert(&w.read().end(), "d")?;
        w.insert(d.end(), "e")
    })
    .unwrap();
    type_text(&doc, "f");
    assert_eq!(doc.read(|r| r.undo_depth()).unwrap(), 3);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["abcde"]);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["abc"], "the edit is one entry");
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ab"]);
}

#[test]
fn an_undoable_edit_whose_closure_fails_is_rolled_back_whole() {
    let (doc, _clock) = handle(&["ab"]);
    let refused = doc.edit(EditOptions::undoable("Rename"), |w| {
        w.insert(&w.read().start(), "x")?;
        w.insert(&w.read().start().after(99)?, "y")
    });
    assert!(matches!(refused, Err(Error::Model(_))));
    assert_eq!(texts(&doc), ["ab"]);
    assert!(!doc.read(|r| r.can_undo()).unwrap());
}

#[test]
fn an_edit_with_no_undo_entry_whose_closure_fails_is_rolled_back_whole() {
    for options in [
        EditOptions::outside_undo("Mark"),
        EditOptions::maintenance("Repair"),
    ] {
        let (doc, _clock) = handle(&["ab"]);
        type_text(&doc, "c");
        let refused = doc.edit(options.clone(), |w| {
            w.insert(&w.read().start(), "x")?;
            w.insert(&w.read().start().after(99)?, "y")
        });
        assert!(matches!(refused, Err(Error::Model(_))), "{options:?}");
        assert_eq!(texts(&doc), ["abc"], "{options:?}");
        assert_eq!(doc.read(|r| r.undo_depth()).unwrap(), 1, "{options:?}");
    }
}

#[test]
fn an_edit_whose_closure_fails_leaves_no_object_field_block_or_saved_range_behind() {
    for options in [
        EditOptions::undoable("Rename"),
        EditOptions::outside_undo("Mark"),
        EditOptions::maintenance("Repair"),
    ] {
        let (doc, _clock) = handle(&["ab", "cd"]);
        doc.edit(EditOptions::maintenance("Set up"), |w| {
            w.object("kept").create()?;
            let words = w.read().find("cd").unwrap();
            w.save_range("kept", &words)
        })
        .unwrap();
        doc.edit(EditOptions::undoable("Name"), |w| {
            w.object("kept").put(&["name"], "Ines")
        })
        .unwrap();
        let state = || {
            doc.read(|r| {
                let name = r.object_get(&["kept", "name"]);
                (r.object_names(), name, r.spans(), r.saved_ranges())
            })
            .unwrap()
        };
        let before = state();
        let refused = doc.edit(options.clone(), |w| {
            for (name, level) in [("Ada", 2), ("Bea", 3)] {
                w.object(name).create()?;
                w.object(name).put(&["name"], name)?;
                w.object("kept").put(&["name"], name)?;
                let first = w.read().first_block().id().clone();
                w.set_block(&first, BlockType::heading(level)?)?;
                let words = w.read().find("ab").unwrap();
                w.save_range("kept", &words)?;
                w.save_range(name, &words)?;
            }
            w.insert(&w.read().start().after(99)?, "y")
        });
        assert!(matches!(refused, Err(Error::Model(_))), "{options:?}");
        assert_eq!(state(), before, "{options:?}");
        assert!(undo(&doc));
        assert_eq!(state().1, None, "{options:?}");
    }
}

#[test]
fn an_outside_undo_edit_makes_no_undo_entry_and_undo_takes_back_only_the_typing() {
    let (doc, _clock) = handle(&["ab"]);
    type_text(&doc, "c");
    doc.edit(EditOptions::outside_undo("Mark"), |w| {
        w.insert(&w.read().start(), "1 ")
    })
    .unwrap();
    assert!(!EditOptions::outside_undo("Mark").is_undoable());
    assert_eq!(doc.read(|r| r.undo_depth()).unwrap(), 1);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["1 ab"]);
    assert!(!undo(&doc));
}

#[test]
fn a_maintenance_edit_makes_no_undo_entry_and_undo_keeps_it() {
    let (doc, _clock) = handle(&["ab"]);
    type_text(&doc, "c");
    doc.edit(EditOptions::maintenance("Number the lines"), |w| {
        w.insert(&w.read().start(), "1 ")
    })
    .unwrap();
    assert_eq!(doc.read(|r| r.undo_depth()).unwrap(), 1);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["1 ab"]);
    assert!(!undo(&doc));
}

#[test]
fn a_document_in_a_session_without_undo_keeps_no_undo_history() {
    let (session, _clock) = session();
    let initial = Initial::new().content(paragraphs_of(&["ab"]));
    let doc = Document::create(
        Chosen,
        profile(Schema::builtin()),
        session.without_undo(),
        initial,
    )
    .unwrap();
    type_text(&doc, "c");
    doc.edit(EditOptions::undoable("Add the date"), |w| {
        w.insert(&w.read().end(), "d")
    })
    .unwrap();
    assert!(!doc.read(|r| r.can_undo()).unwrap());
    assert!(!undo(&doc));
    assert_eq!(texts(&doc), ["abcd"]);
}

#[test]
fn a_preview_drawn_from_code_is_not_text_and_leaves_the_document_and_its_undo() {
    let (doc, _clock) = handle(&["Hello world."]);
    type_text(&doc, "!");
    let selection = doc.read(|r| r.selection()).unwrap();
    let preview = DrawnPreview::new(TextEnd::at(7), "(Desmond 2016) ");
    doc.edit(EditOptions::maintenance("Preview the citation"), |w| {
        w.preview(Some(preview.clone()));
        Ok::<_, Error>(())
    })
    .unwrap();
    let drawn = doc.read(|r| r.drawn().preview().cloned()).unwrap();
    assert_eq!(drawn.map(|p| p.text), Some(preview.text));
    assert_eq!(texts(&doc), ["Hello world.!"]);
    assert_eq!(doc.read(|r| r.selection()).unwrap(), selection);
    assert_eq!(doc.read(|r| r.undo_depth()).unwrap(), 1);
    doc.edit(EditOptions::maintenance("Close the search"), |w| {
        w.preview(None);
        Ok::<_, Error>(())
    })
    .unwrap();
    assert!(doc.read(|r| r.drawn().is_empty()).unwrap());
}

#[test]
fn undo_groups_typing_by_the_sessions_clock() {
    let (doc, clock) = handle(&[""]);
    type_text(&doc, "a");
    clock.advance(200);
    type_text(&doc, "b");
    clock.advance(600);
    type_text(&doc, "c");
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ab"]);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), [""]);
}

#[test]
fn clones_of_a_document_share_its_selection_and_undo() {
    let (doc, _clock) = handle(&["ab"]);
    let other = doc.clone();
    type_text(&doc, "c");
    assert_eq!(
        other.read(|r| r.selection()).unwrap(),
        doc.read(|r| r.selection()).unwrap()
    );
    assert!(undo(&other));
    assert_eq!(texts(&doc), ["ab"]);
}

#[test]
fn a_new_document_holds_its_id_and_typed_first_metadata_and_an_edit_sets_typed_metadata() {
    let (session, _clock) = session();
    let id = DocumentId::from_string("doc-1");
    let version = Value::Map(Map::from([
        ("major".to_owned(), Value::from(1_i64)),
        ("minor".to_owned(), Value::from(2_i64)),
    ]));
    let record = Value::Map(Map::from([
        ("kind".to_owned(), Value::from("memo")),
        ("format".to_owned(), version.clone()),
    ]));
    let doc = Document::create(
        Chosen,
        profile(Schema::builtin()),
        session,
        Initial::new()
            .with_id(id.clone())
            .with_meta("title", "Field notes")
            .with_meta("record", record.clone()),
    )
    .unwrap();
    assert_eq!(doc.read(|r| r.id()).unwrap(), id);
    assert_eq!(
        doc.read(|r| r.meta("title")).unwrap().as_deref(),
        Some("Field notes")
    );
    assert_eq!(doc.read(|r| r.meta_value("record")).unwrap(), Some(record));
    assert!(!doc.read(|r| r.can_undo()).unwrap());

    doc.edit(EditOptions::maintenance("Upgrade"), |w| {
        w.set_meta("record", version.clone())?;
        w.set_meta("pages", 12_i64)
    })
    .unwrap();
    assert_eq!(doc.read(|r| r.meta_value("record")).unwrap(), Some(version));
    assert_eq!(
        doc.read(|r| r.meta_value("pages")).unwrap(),
        Some(Value::from(12_i64))
    );
}

#[test]
fn an_opened_document_reads_as_it_was_saved() {
    if !testing::skip_unless_persist() {
        return;
    }
    let (doc, _clock) = handle(&["ab", "cd"]);
    let bytes = doc.checkpoint().unwrap().snapshot().to_vec();
    let (session, _clock) = session();
    let opened = Document::open(Chosen, profile(Schema::builtin()), session, &bytes).unwrap();
    assert_eq!(texts(&opened), ["ab", "cd"]);
    assert_eq!(
        opened.read(|r| r.id()).unwrap(),
        doc.read(|r| r.id()).unwrap()
    );
}

#[test]
fn a_read_only_document_moves_and_copies_and_refuses_every_write() {
    let (doc, _clock) = handle(&["one"]);
    let heard = Rc::new(Cell::new(0));
    let _view = doc.observe({
        let heard = heard.clone();
        move |_| heard.set(heard.get() + 1)
    });
    doc.set_access(Access::ReadOnly).unwrap();
    assert_eq!(heard.get(), 1, "a view hears of the switch");
    assert_eq!(doc.access().unwrap(), Access::ReadOnly);
    let write = |w: &mut Edit<'_>| -> Result<(), Error> {
        w.insert(&w.read().start(), "x")?;
        Ok(())
    };
    assert!(matches!(
        doc.edit(EditOptions::undoable("Write"), write),
        Err(Error::ReadOnly)
    ));
    assert!(matches!(
        doc.edit(EditOptions::maintenance("Fix"), write),
        Err(Error::ReadOnly)
    ));
    let typing = Command::InsertText("x".into());
    assert!(!doc.can(&typing).unwrap());
    assert_eq!(
        doc.execute(typing).unwrap(),
        Outcome::Rejected(Rejection::ReadOnly)
    );
    assert!(doc.execute(Command::SelectAll).unwrap().is_applied());
    let copied = doc.execute(Command::Copy).unwrap();
    assert_eq!(copied.clipboard().map(|c| c.text.as_str()), Some("one"));
    assert_eq!(texts(&doc), ["one"]);
}

#[test]
fn an_adopted_document_keeps_its_text_marks_and_undo_and_the_next_change_is_an_entry_of_its_own() {
    let (session, clock) = session();
    let mut model = testing::fresh();
    model.set_time_ms(clock.now_ms());
    model.insert(1, "a").unwrap();
    model
        .set_mark(1..2, &Mark::flag(builtin::BOLD), true)
        .unwrap();
    model.insert(2, "b").unwrap();
    let depth = model.undo_depth();
    let doc = Document::adopt(Chosen, model, profile(Schema::builtin()), session).unwrap();
    assert_eq!(texts(&doc), ["ab"]);
    let bold = doc.read(|r| r.marks_at(&r.start()).unwrap()).unwrap();
    assert!(bold.contains(&Mark::flag(builtin::BOLD)));
    doc.edit(EditOptions::undoable("Add"), |w| {
        w.insert(&w.read().end(), "c")
    })
    .unwrap();
    assert_eq!(texts(&doc), ["abc"]);
    assert_eq!(doc.read(|r| r.undo_depth()).unwrap(), depth + 1);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ab"]);
    while undo(&doc) {}
    assert_eq!(texts(&doc), [""]);
}

#[test]
fn a_document_is_adopted_only_under_its_schema_and_by_the_backend_of_its_store() {
    let mut other = Schema::builtin();
    other.add_mark(MarkSpec::flag("whisper")).unwrap();
    let refused = Document::adopt(Chosen, testing::fresh(), profile(other), session().0);
    assert!(matches!(
        refused,
        Err(Error::Model(ModelError::Store(StoreError::Mismatch(_))))
    ));
    if !testing::skip_unless_persist() {
        return;
    }
    let in_memory = model::Document::in_memory();
    let refused = Document::adopt(Chosen, in_memory, profile(Schema::builtin()), session().0);
    assert!(matches!(
        refused,
        Err(Error::Model(ModelError::Store(StoreError::Mismatch(_))))
    ));
}
