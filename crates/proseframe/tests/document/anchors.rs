use proseframe::Document;
use proseframe::document::testing::Chosen;
use proseframe::document::{EditOptions, Here};
use proseframe::engine::{Boundary, Command, NodeRef};
use proseframe::model::{Anchor, AnchorRange, PlaceError, Schema, testing};

use super::{block_on, handle, profile, session, undo};
use crate::document::places::insert_at_start;

fn text_at(doc: &Document<Chosen>, word: &AnchorRange) -> String {
    doc.read(|r| r.text_of(&r.range_of(word).unwrap()).unwrap())
        .unwrap()
}

fn redo(doc: &Document<Chosen>) {
    assert!(doc.execute(Command::Redo).unwrap().is_applied());
}

#[test]
fn an_anchor_finds_its_text_after_typing_undo_redo_a_respelling_a_merge_and_a_reload() {
    let (doc, _clock) = handle(&["the fuel line", "late planting"]);
    let (word, line) = doc
        .read(|r| {
            let hit = r.find("fuel").unwrap();
            (r.anchor_range(&hit).unwrap(), r.find("line").unwrap())
        })
        .unwrap();

    insert_at_start(&doc, &line, "check ");
    assert_eq!(text_at(&doc, &word), "fuel");

    doc.edit(EditOptions::undoable("Cut"), |w| {
        let hit = w.read().find("fuel").unwrap();
        w.delete(&hit)
    })
    .unwrap();
    assert_eq!(text_at(&doc, &word), "");
    assert!(undo(&doc));
    assert_eq!(text_at(&doc, &word), "fuel");
    redo(&doc);
    assert_eq!(text_at(&doc, &word), "");
    assert!(undo(&doc));
    assert_eq!(text_at(&doc, &word), "fuel");

    doc.edit(EditOptions::undoable("Respell"), |w| {
        let hit = w.read().range_of(&word)?;
        w.respell(&hit, "Fuel")
    })
    .unwrap();
    assert_eq!(text_at(&doc, &word), "Fuel");

    if testing::skip_unless_merge() {
        let teammate = doc.fork(session().0).unwrap();
        let theirs = teammate.read(|r| r.find("Fuel").unwrap()).unwrap();
        insert_at_start(&teammate, &theirs, "now ");
        let packet = teammate.replica_packet().unwrap();
        block_on(doc.receive(&packet, Here)).unwrap();
        assert_eq!(text_at(&doc, &word), "Fuel");
    }

    if testing::skip_unless_persist() {
        let (start, end) = (word.start.to_string(), word.end.to_string());
        let reopened = Document::open(
            Chosen,
            profile(Schema::builtin()),
            session().0,
            &doc.checkpoint().unwrap(),
        )
        .unwrap();
        let again = reopened
            .read(|r| AnchorRange {
                start: r.anchor_from_str(&start).unwrap(),
                end: r.anchor_from_str(&end).unwrap(),
            })
            .unwrap();
        assert_eq!(text_at(&reopened, &again), "Fuel");
    }
}

#[test]
fn a_saved_cursor_string_reads_as_an_anchor_and_names_nothing_in_another_document() {
    let (doc, _clock) = handle(&["the fuel line"]);
    let saved = doc
        .read(|r| {
            let at = r.position_of(r.find("fuel").unwrap().start()).unwrap();
            r.cursor_at(at).unwrap().to_string()
        })
        .unwrap();
    doc.edit(EditOptions::undoable("Cut"), |w| {
        let hit = w.read().find("fuel line").unwrap();
        w.delete(&hit)
    })
    .unwrap();
    assert!(undo(&doc));
    let read = doc
        .read(|r| {
            let anchor = r.anchor_from_str(&saved).unwrap();
            let at = r.place_of(&anchor).unwrap();
            r.text_of(&r.range(&at, &at.after(4).unwrap()).unwrap())
                .unwrap()
        })
        .unwrap();
    assert_eq!(read, "fuel");

    let (other, _clock) = handle(&["the fuel line"]);
    let theirs = other
        .read(|r| r.anchor(r.find("fuel").unwrap().start()).unwrap())
        .unwrap();
    doc.read(|r| {
        assert_eq!(r.place_of(&theirs).unwrap_err(), PlaceError::NotHere);
        assert_eq!(
            r.anchor_from_str("not a cursor").unwrap_err(),
            PlaceError::NotHere
        );
    })
    .unwrap();
}

fn blocks_of(doc: &Document<Chosen>) -> Vec<proseframe::model::BlockId> {
    doc.read(|r| r.blocks().map(|b| b.id().clone()).collect())
        .unwrap()
}

fn anchors_read_where_their_refreshed_cursors_do(
    paragraphs: &[&str],
    held: impl FnOnce(proseframe::Read<'_>) -> Vec<Anchor>,
    deleted: std::ops::Range<usize>,
) {
    if !testing::skip_unless_merge() {
        return;
    }
    let (doc, _clock) = handle(paragraphs);
    let anchors = doc.read(held).unwrap();
    let before = doc
        .read(|r| {
            anchors
                .iter()
                .map(|a| r.position_of(&r.place_of(a).unwrap()).unwrap())
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert!(before.iter().all(|p| *p > 0));

    let teammate = doc.fork(session().0).unwrap();
    let ids = blocks_of(&teammate);
    for id in ids[deleted].iter().rev() {
        teammate
            .edit(EditOptions::undoable("Cut"), |w| w.remove_block(id))
            .unwrap();
    }
    let packet = teammate.replica_packet().unwrap();
    block_on(doc.receive(&packet, Here)).unwrap();

    doc.read(|r| {
        for anchor in &anchors {
            let live = r.position_of(&r.place_of(anchor).unwrap()).unwrap();
            let fresh = r.anchor_from_str(&anchor.to_string()).unwrap();
            let refreshed = r.position_of(&r.place_of(&fresh).unwrap()).unwrap();
            assert_eq!(live, refreshed);
        }
    })
    .unwrap();
}

#[test]
fn an_anchor_at_a_blocks_start_reads_where_its_cursor_does_after_a_merge_deletes_the_block_above() {
    anchors_read_where_their_refreshed_cursors_do(
        &["first line", "second line", "third line"],
        |r| {
            let second = r.blocks().nth(1).unwrap().start();
            vec![r.anchor(&second).unwrap()]
        },
        0..1,
    );
}

#[test]
fn an_anchor_at_a_blocks_start_reads_where_its_cursor_does_after_a_merge_deletes_every_block_above()
{
    anchors_read_where_their_refreshed_cursors_do(
        &["first line", "second line", "third line", "fourth line"],
        |r| {
            let fourth = r.blocks().nth(3).unwrap().start();
            vec![r.anchor(&fourth).unwrap()]
        },
        0..3,
    );
}

#[test]
fn an_anchor_at_a_paragraphs_end_reads_where_its_cursor_does_after_a_merge_deletes_every_block_above_the_next()
 {
    anchors_read_where_their_refreshed_cursors_do(
        &["first line", "second line", "third line"],
        |r| {
            let ends = r.blocks().map(|b| b.end()).collect::<Vec<_>>();
            vec![r.anchor(&ends[0]).unwrap(), r.anchor(&ends[1]).unwrap()]
        },
        0..2,
    );
}

#[test]
fn an_anchor_a_move_carried_to_the_documents_start_follows_a_block_moved_above_it() {
    let (doc, _clock) = handle(&["first line", "second line", "third line"]);
    let anchor = doc
        .read(|r| r.anchor(&r.blocks().next().unwrap().end()).unwrap())
        .unwrap();
    let reads_at = || {
        doc.read(|r| {
            let live = r.position_of(&r.place_of(&anchor).unwrap()).unwrap();
            let fresh = r.anchor_from_str(&anchor.to_string()).unwrap();
            assert_eq!(live, r.position_of(&r.place_of(&fresh).unwrap()).unwrap());
            live
        })
        .unwrap()
    };
    let move_to_the_top = |index: usize| {
        let marker = doc
            .read(|r| {
                r.position_of(&r.blocks().nth(index).unwrap().start())
                    .unwrap()
                    - 1
            })
            .unwrap();
        let moved = doc.execute(Command::MoveNode {
            node: NodeRef::block(marker),
            to: Boundary::new(0, 0),
        });
        assert!(moved.unwrap().is_applied());
    };
    assert_eq!(reads_at(), 11, "the end of the first paragraph");

    move_to_the_top(1);
    assert_eq!(reads_at(), 1, "the start of the document");
    move_to_the_top(2);
    assert_eq!(reads_at(), 11, "the end of the block now above it");
}
