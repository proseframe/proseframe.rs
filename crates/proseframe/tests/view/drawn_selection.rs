use proseframe::adapter::front_end::a11y::{A11yRequest, RunPosition};
use proseframe::engine::drawn::TextEnd;
use proseframe::engine::{ClipboardPayload, Command, Selection};
use proseframe::model::{Document, Range, testing};
use proseframe::view::test_host::TestHost;

use crate::view::drawn_common::{Answer, DRAWN, EmptySlots, LEN, P, document};

fn host_over(doc: Document, column: f32, slots: &EmptySlots) -> TestHost {
    let mut host = TestHost::new(doc);
    host.size = (column + 2.0 * TestHost::typography().padding, 600.0);
    host.editor.set_drawn_text("slots", slots.rc());
    host.prepare();
    host
}

fn select(host: &mut TestHost, anchor: TextEnd, head: TextEnd) {
    host.editor
        .set_selection(Selection::ends(anchor, head))
        .unwrap();
    host.prepare();
}

fn copy(host: &mut TestHost) -> Option<ClipboardPayload> {
    let outcome = host.editor.execute(Command::Copy).unwrap();
    outcome.clipboard().cloned()
}

fn slot_text(host: &TestHost) -> String {
    let doc = host.editor.document();
    let slot = doc
        .inline_nodes()
        .into_iter()
        .find(|node| node.family() == crate::view::drawn_common::SLOT)
        .unwrap();
    doc.text_range(Range::new(slot.open + 1, slot.close))
}

#[test]
fn a_copy_of_part_of_a_run_holds_that_part() {
    let mut host = host_over(document(), 400.0, &EmptySlots::text());
    select(&mut host, TextEnd::new(P, 3), TextEnd::new(P, 9));
    let payload = copy(&mut host).expect("a copy");
    assert_eq!(payload.text, "mond 2");
    assert!(payload.fragment.is_none());
    select(&mut host, TextEnd::at(4), TextEnd::new(P, 7));
    let payload = copy(&mut host).expect("a copy");
    assert_eq!(payload.text, "shown Desmond");
    let html = payload.html.clone().unwrap();
    assert!(
        html.contains("<span data-proseframe-drawn=\"\">Desmond</span>"),
        "{html}"
    );
    assert!(
        !payload
            .fragment
            .unwrap()
            .plain_text(host.editor.document().schema())
            .contains("Desmond"),
        "a paste here draws its own"
    );
    select(&mut host, TextEnd::new(P, 8), TextEnd::at(17));
    assert_eq!(copy(&mut host).unwrap().text, "2016.");
    select(&mut host, TextEnd::at(17), TextEnd::new(P, 8));
    assert_eq!(copy(&mut host).unwrap().text, "2016.");
    let slots = EmptySlots::text();
    *slots.text.borrow_mut() = "Zoe\u{308} 2016".to_owned();
    let mut host = host_over(document(), 400.0, &slots);
    select(&mut host, TextEnd::new(P, 2), TextEnd::new(P, 4));
    assert_eq!(copy(&mut host).unwrap().text, "e\u{308}");
}

#[test]
fn undo_puts_an_end_back_among_drawn_characters() {
    let slots = EmptySlots::text();
    slots.answer.set(Answer::Store);
    let mut host = host_over(testing::without_history(&mut document()), 400.0, &slots);
    select(&mut host, TextEnd::new(P, 5), TextEnd::new(P, 5));
    host.type_text("x");
    assert_eq!(slot_text(&host), "Desmoxnd 2016");
    assert_eq!(host.editor.selection_ends().1, TextEnd::at(P + 6));
    host.editor.execute(Command::Undo).unwrap();
    assert_eq!(slot_text(&host), "");
    assert_eq!(host.editor.drawn().runs()[0].text, DRAWN);
    assert_eq!(
        host.editor.selection_ends(),
        (TextEnd::new(P, 5), TextEnd::new(P, 5))
    );
    host.editor.execute(Command::Redo).unwrap();
    assert_eq!(slot_text(&host), "Desmoxnd 2016");
    assert_eq!(host.editor.selection_ends().1, TextEnd::at(P + 6));

    host.editor.execute(Command::Undo).unwrap();
    select(&mut host, TextEnd::new(P, 2), TextEnd::new(P, 6));
    host.type_text("_");
    assert_eq!(slot_text(&host), "De_d 2016");
    host.editor.execute(Command::Undo).unwrap();
    assert_eq!(
        host.editor.selection_ends(),
        (TextEnd::new(P, 2), TextEnd::new(P, 6))
    );
    let record = host.editor.document().recorded_selection().unwrap();
    assert_eq!(
        record,
        proseframe::model::RecordedSelection::Text {
            anchor: P,
            head: P,
            anchor_inner: 2,
            head_inner: 6,
        }
    );
}

type TakeIn = fn(&mut TestHost, &mut Document);

#[test]
fn an_end_among_a_run_a_peer_stored_keeps_its_character() {
    if !testing::skip_unless_merge() {
        return;
    }
    let paths: [(&str, TakeIn); 2] = [
        ("merge", |host, peer| {
            host.merge(peer).unwrap();
        }),
        ("resync", |host, peer| {
            host.editor.document_mut().merge(peer).unwrap();
            host.editor.resync().unwrap();
        }),
    ];
    for (path, take_in) in paths {
        let slots = EmptySlots::text();
        let mut host = host_over(document(), 400.0, &slots);
        select(&mut host, TextEnd::new(P, 2), TextEnd::new(P, 5));
        let mut peer = host.editor.document_mut().fork().unwrap();
        peer.insert(P, DRAWN).unwrap();
        take_in(&mut host, &mut peer);
        assert_eq!(slot_text(&host), DRAWN);
        assert!(host.editor.drawn().runs().is_empty(), "stored now");
        assert_eq!(
            host.editor.selection_ends(),
            (TextEnd::at(P + 2), TextEnd::at(P + 5)),
            "{path}: the same characters"
        );

        let mut host = host_over(document(), 400.0, &slots);
        select(&mut host, TextEnd::new(P, 5), TextEnd::new(P, 5));
        let mut peer = host.editor.document_mut().fork().unwrap();
        peer.insert(P, "Perry 2021").unwrap();
        take_in(&mut host, &mut peer);
        assert_eq!(
            host.editor.selection_ends().1,
            TextEnd::at(P + 10),
            "{path}"
        );

        let mut host = host_over(document(), 400.0, &slots);
        select(&mut host, TextEnd::new(P, 5), TextEnd::new(P, 5));
        let mut peer = host.editor.document_mut().fork().unwrap();
        peer.insert(1, "Yes. ").unwrap();
        take_in(&mut host, &mut peer);
        assert_eq!(
            host.editor.selection_ends().1,
            TextEnd::new(P + 5, 5),
            "{path}"
        );
    }
}

#[test]
fn assistive_technology_selects_among_drawn_characters() {
    let mut host = host_over(document(), 400.0, &EmptySlots::text());
    select(&mut host, TextEnd::new(P, 5), TextEnd::new(P, 5));
    let snapshot = host.a11y_snapshot();
    let (_, focus) = snapshot.selection.unwrap();
    assert_eq!(
        focus.character_index,
        12 + 5,
        "five characters into the run"
    );
    let request = A11yRequest::SetSelection {
        anchor: RunPosition {
            run: 0,
            character_index: 12 + 2,
        },
        focus: RunPosition {
            run: 0,
            character_index: 12 + 7,
        },
    };
    host.a11y_request(&snapshot.runs, request);
    assert_eq!(
        host.editor.selection_ends(),
        (TextEnd::new(P, 2), TextEnd::new(P, 7))
    );

    let mut host = host_over(document(), 175.0, &EmptySlots::text());
    let snapshot = host.a11y_snapshot();
    assert!(snapshot.runs.len() >= 2, "{:?}", snapshot.runs);
    let second = &snapshot.runs[1];
    assert_eq!(second.value.chars().take(4).collect::<String>(), "2016");
    assert_eq!(second.block_offset(0), (12, 8));
    assert_eq!(second.block_offset(2), (12, 10));
    let request = A11yRequest::SetSelection {
        anchor: RunPosition {
            run: 1,
            character_index: 2,
        },
        focus: RunPosition {
            run: 1,
            character_index: 2,
        },
    };
    host.a11y_request(&snapshot.runs, request);
    assert_eq!(host.editor.selection_ends().1, TextEnd::new(P, 10));
    let (_, focus) = host.a11y_snapshot().selection.unwrap();
    assert_eq!((focus.run, focus.character_index), (1, 2));
    let first = &host.a11y_snapshot().runs[0];
    assert_eq!(first.block_offset(first.char_len), (12, 8));
    let _ = LEN;
}
