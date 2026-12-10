use proseframe::Document;
use proseframe::adapter::front_end::binding::SyncHint;
use proseframe::document::testing::Chosen;
use proseframe::document::{Access, EditOptions, Error, Field, Initial};
use proseframe::engine::{Command, Placed, Rejection};
use proseframe::model::{Mark, Schema};

use super::{handle, profile, session, texts, type_text, undo};

fn field() -> (Document<Chosen>, Field<Chosen>) {
    let doc = Document::create(
        Chosen,
        profile(Schema::builtin()),
        session().0,
        Initial::new(),
    )
    .unwrap();
    let field = Field::new(&doc).unwrap();
    (doc, field)
}

fn caret_at_end(doc: &Document<Chosen>) {
    let end = doc.read(|r| r.end()).unwrap();
    doc.execute(Placed::MoveTo {
        place: end,
        extend: false,
    })
    .unwrap();
}

fn head_offset(doc: &Document<Chosen>) -> usize {
    doc.read(|r| r.place_of_end(&r.selection().text_ends().1).offset())
        .unwrap()
}

fn forward(field: &Field<Chosen>, outer: &Document<Chosen>) {
    let edits = field.take_edits().unwrap();
    if edits.is_empty() {
        return;
    }
    outer
        .edit(EditOptions::undoable("Edit the title"), |w| {
            for edit in &edits {
                let start = w.read().start().after(edit.splice.at)?;
                let end = start.after(edit.splice.delete)?;
                let range = w.read().range(&start, &end)?;
                w.replace(&range, &edit.splice.insert)?;
            }
            Ok::<_, Error>(())
        })
        .unwrap();
}

#[test]
fn typing_in_a_field_goes_to_the_outer_document_and_undo_in_the_field_runs_there() {
    let (outer, _clock) = handle(&["Chapter"]);
    let (line, field) = field();
    field.take_in("Chapter", SyncHint::Remote).unwrap();
    assert!(
        field.take_edits().unwrap().is_empty(),
        "taken in off the record"
    );
    caret_at_end(&line);
    type_text(&line, " with notes");
    assert!(
        !line.read(|r| r.can_undo()).unwrap(),
        "no history of its own"
    );
    forward(&field, &outer);
    assert_eq!(texts(&outer), ["Chapter with notes"]);

    let asked = line.execute(Command::Undo).unwrap();
    assert_eq!(asked.forwarded(), Some(&Command::Undo));
    assert_eq!(texts(&line), ["Chapter with notes"]);
    assert!(undo(&outer));
    field.take_in("Chapter", SyncHint::Undo(7..7)).unwrap();
    assert_eq!(texts(&line), ["Chapter"]);
    assert_eq!(head_offset(&line), 7, "the caret where the text changed");
    assert!(field.take_edits().unwrap().is_empty());

    let bold = line
        .execute(Command::ToggleFormat(Mark::flag("bold")))
        .unwrap();
    assert!(matches!(
        bold.rejection(),
        Some(Rejection::FormattingDisabled)
    ));
}

#[test]
fn an_outer_value_comes_into_a_field_with_the_caret_on_its_letter_even_read_only() {
    let (line, field) = field();
    field.take_in("with notes", SyncHint::Remote).unwrap();
    let before_n = line.read(|r| r.start().after(5)).unwrap().unwrap();
    line.execute(Placed::MoveTo {
        place: before_n,
        extend: false,
    })
    .unwrap();
    line.set_access(Access::ReadOnly).unwrap();
    field
        .take_in("Chapter with notes", SyncHint::Remote)
        .unwrap();
    assert_eq!(texts(&line), ["Chapter with notes"]);
    assert_eq!(head_offset(&line), 13, "still before the n");
    assert!(field.take_edits().unwrap().is_empty());
    assert!(!line.read(|r| r.can_undo()).unwrap());
}
