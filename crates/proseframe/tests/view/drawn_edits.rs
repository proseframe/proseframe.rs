use std::rc::Rc;

use proseframe::engine::drawn::{
    DrawnEdit, DrawnEditKind, DrawnRun, DrawnText, Materialized, Materializing, TextEnd,
};
use proseframe::engine::{Case, ClipboardPayload, Command, Granularity, Outcome, Rejection};
use proseframe::model::testing;
use proseframe::model::{AttrValue, Contents, Document, Range};
use proseframe::view::test_host::TestHost;

use crate::view::drawn_common::{
    Answer, DRAWN, EDITED, EmptySlots, GROUP, LEN, P, P2, SLOT, document, two_groups,
};

fn host_with(doc: Document, provider: Rc<dyn DrawnText>) -> TestHost {
    let mut host = TestHost::new(doc);
    host.size = (400.0 + 2.0 * TestHost::typography().padding, 600.0);
    host.editor.set_drawn_text("slots", provider);
    host.prepare();
    host
}

fn fixture(answer: Answer) -> (TestHost, EmptySlots) {
    let slots = EmptySlots::answering(answer);
    (host_with(document(), slots.rc()), slots)
}

fn ends(host: &TestHost) -> (TextEnd, TextEnd) {
    host.editor.selection_ends()
}

fn at_end_stop(host: &mut TestHost) {
    host.select(P, P);
    host.key("right");
    assert_eq!(ends(host).1, TextEnd::new(P, LEN));
}

fn slot_text(doc: &Document, p: usize) -> String {
    let slot = doc
        .inline_at(p)
        .into_iter()
        .find(|node| node.family() == SLOT)
        .expect("a slot there");
    doc.text_range(Range::new(slot.open + 1, slot.close))
}

fn laid_out_runs(host: &mut TestHost) -> Vec<String> {
    host.prepare();
    host.layout
        .block_layout(0)
        .unwrap()
        .drawn
        .iter()
        .map(|run| run.text.clone())
        .collect()
}

fn edits(slots: &EmptySlots) -> Vec<(usize, DrawnEdit)> {
    slots
        .asked
        .borrow()
        .iter()
        .map(|(run, edit)| (run.pos, *edit))
        .collect()
}

fn caret(kind: DrawnEditKind, end: TextEnd) -> DrawnEdit {
    DrawnEdit::new(kind, end, end)
}

fn execute(host: &mut TestHost, cmd: Command) -> Outcome {
    let outcome = host.editor.execute(cmd).unwrap();
    host.prepare();
    outcome
}

#[test]
fn what_a_provider_writes_beside_the_run_is_in_the_same_undo_step() {
    let (mut host, _) = fixture(Answer::StoreMarked);
    let slot_id = |host: &TestHost| {
        host.editor
            .document()
            .inline_at(P)
            .into_iter()
            .find(|node| node.family() == SLOT)
            .unwrap()
            .id
    };
    let edited = |host: &TestHost| {
        host.editor
            .document()
            .inline_attrs(&slot_id(host))
            .get(EDITED)
            .cloned()
    };
    assert_eq!(edited(&host), Some(AttrValue::Bool(false)));
    at_end_stop(&mut host);
    assert!(host.type_text("a"));
    assert_eq!(edited(&host), Some(AttrValue::Bool(true)));

    for _ in 0..LEN + 1 {
        assert!(execute(&mut host, Command::DeleteBackward(Granularity::Grapheme)).is_applied());
    }
    assert_eq!(slot_text(host.editor.document(), P), "");
    assert!(laid_out_runs(&mut host).is_empty());

    while host.editor.document().undo_depth() > 0 {
        execute(&mut host, Command::Undo);
    }
    assert_eq!(edited(&host), Some(AttrValue::Bool(false)));
    assert_eq!(laid_out_runs(&mut host), vec![DRAWN.to_owned()]);
}

#[test]
fn backspace_and_delete_at_a_stop_edit_the_stored_run() {
    let (mut host, slots) = fixture(Answer::Store);
    at_end_stop(&mut host);
    let outcome = execute(&mut host, Command::DeleteBackward(Granularity::Grapheme));
    assert!(outcome.is_applied(), "{outcome:?}");
    assert_eq!(slot_text(host.editor.document(), P), "Desmond 201");
    assert_eq!(ends(&host).1, TextEnd::at(P + LEN - 1));
    assert_eq!(
        edits(&slots),
        vec![(
            P,
            caret(DrawnEditKind::DeleteBackward, TextEnd::new(P, LEN))
        )]
    );

    let (mut host, slots) = fixture(Answer::Store);
    host.select(P, P);
    assert!(execute(&mut host, Command::DeleteForward(Granularity::Grapheme)).is_applied());
    assert_eq!(slot_text(host.editor.document(), P), "esmond 2016");
    assert_eq!(ends(&host).1, TextEnd::at(P));
    assert_eq!(
        edits(&slots),
        vec![(P, caret(DrawnEditKind::DeleteForward, TextEnd::at(P)))]
    );

    let (mut host, _) = fixture(Answer::Store);
    at_end_stop(&mut host);
    assert!(execute(&mut host, Command::DeleteBackward(Granularity::Word)).is_applied());
    assert_eq!(slot_text(host.editor.document(), P), "Desmond ");

    let (mut host, slots) = fixture(Answer::Store);
    host.select(P, P);
    let text = host.editor.document().text();
    execute(&mut host, Command::DeleteBackward(Granularity::Grapheme));
    at_end_stop(&mut host);
    execute(&mut host, Command::DeleteForward(Granularity::Grapheme));
    assert!(slots.asked.borrow().is_empty());
    assert_eq!(slot_text(host.editor.document(), P), "");
    assert_eq!(host.editor.document().text(), text);
}

#[test]
fn a_selection_of_the_run_alone_is_replaced_as_stored_text() {
    let (mut host, slots) = fixture(Answer::Store);
    host.select(P, P);
    host.key("shift-right");
    assert_eq!(ends(&host), (TextEnd::at(P), TextEnd::new(P, LEN)));
    assert!(host.type_text("x"));
    assert_eq!(slot_text(host.editor.document(), P), "x");
    assert_eq!(
        edits(&slots),
        vec![(
            P,
            DrawnEdit::new(DrawnEditKind::Insert, TextEnd::at(P), TextEnd::new(P, LEN))
        )]
    );

    let (mut host, _) = fixture(Answer::Store);
    host.select(P, P);
    host.key("shift-right");
    let outcome = execute(&mut host, Command::DeleteBackward(Granularity::Grapheme));
    assert!(outcome.is_applied(), "{outcome:?}");
    assert_eq!(slot_text(host.editor.document(), P), "");
    assert_eq!(laid_out_runs(&mut host), vec![DRAWN.to_owned()]);
    let (mut host, _) = fixture(Answer::StoreMarked);
    host.select(P, P);
    host.key("shift-right");
    assert!(execute(&mut host, Command::DeleteBackward(Granularity::Grapheme)).is_applied());
    assert!(laid_out_runs(&mut host).is_empty());
}

#[test]
fn a_selection_that_ends_on_the_run_s_far_side_reaches_its_characters() {
    let (mut host, slots) = fixture(Answer::Store);
    host.select(5, 5);
    execute(
        &mut host,
        Command::MoveToEnd {
            end: TextEnd::new(P, LEN),
            extend: true,
        },
    );
    assert_eq!(ends(&host), (TextEnd::at(5), TextEnd::new(P, LEN)));
    let outcome = execute(&mut host, Command::DeleteBackward(Granularity::Grapheme));
    assert!(outcome.is_applied(), "{outcome:?}");
    assert_eq!(
        edits(&slots),
        vec![(
            P,
            DrawnEdit::new(
                DrawnEditKind::DeleteBackward,
                TextEnd::at(5),
                TextEnd::new(P, LEN)
            )
        )]
    );
    let doc = host.editor.document();
    assert_eq!(doc.text_range(Range::new(1, 5)), "As s");
    assert!(!doc.text().contains("Desmond"));
    assert_eq!(slot_text(doc, 5 + 3), "");
    assert_eq!(laid_out_runs(&mut host), vec![DRAWN.to_owned()]);

    let (mut host, _) = fixture(Answer::Drawn);
    host.select(5, 5);
    execute(
        &mut host,
        Command::MoveToEnd {
            end: TextEnd::new(P, LEN),
            extend: true,
        },
    );
    execute(&mut host, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(host.editor.document().text_range(Range::new(1, 5)), "As s");
}

#[derive(Debug)]
struct RefuseAt(usize, Rc<std::cell::RefCell<Vec<(usize, DrawnEdit)>>>);

impl DrawnText for RefuseAt {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        EmptySlots::new().runs(doc)
    }

    fn materialize_in(
        &self,
        doc: &mut Materializing<'_>,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> proseframe::model::Result<Materialized> {
        self.1.borrow_mut().push((run.pos, *edit));
        if run.pos == self.0 {
            Ok(Materialized::Refused)
        } else {
            doc.store(run)
        }
    }
}

#[test]
fn every_run_an_edit_reaches_is_asked_the_last_first() {
    let asked = Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut host = host_with(two_groups(), Rc::new(RefuseAt(0, asked.clone())));
    host.select(P, P);
    execute(
        &mut host,
        Command::MoveToEnd {
            end: TextEnd::new(P2, LEN),
            extend: true,
        },
    );
    let outcome = execute(&mut host, Command::Cut);
    assert!(outcome.is_applied(), "{outcome:?}");
    assert_eq!(
        *asked.borrow(),
        vec![
            (
                P2,
                DrawnEdit::new(DrawnEditKind::Cut, TextEnd::at(P), TextEnd::new(P2, LEN))
            ),
            (
                P,
                DrawnEdit::new(DrawnEditKind::Cut, TextEnd::at(P), TextEnd::at(P2 + LEN))
            ),
        ]
    );
    let cut = outcome.clipboard().cloned().unwrap();
    assert_eq!(cut.text, "Desmond 2016 and Desmond 2016");
    let fragment = cut.fragment.unwrap();
    let schema = host.editor.document().schema();
    assert_eq!(
        fragment.plain_text(schema).matches("Desmond 2016").count(),
        2,
        "stored, so a paste carries it"
    );
}

#[test]
fn a_refusal_takes_back_what_every_provider_wrote() {
    let asked = Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut host = host_with(two_groups(), Rc::new(RefuseAt(P, asked.clone())));
    let text = host.editor.document().text();
    let depth = host.editor.document().undo_depth();
    host.select(P, P);
    execute(
        &mut host,
        Command::MoveToEnd {
            end: TextEnd::new(P2, LEN),
            extend: true,
        },
    );
    let selection = ends(&host);
    let outcome = execute(&mut host, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(outcome.rejection(), Some(&Rejection::DrawnText));
    assert_eq!(asked.borrow().len(), 2);
    assert_eq!(host.editor.document().text(), text);
    assert_eq!(host.editor.document().undo_depth(), depth);
    assert_eq!(ends(&host), selection);
    assert_eq!(laid_out_runs(&mut host).len(), 2);

    let (mut host, _) = fixture(Answer::Refuse);
    at_end_stop(&mut host);
    let outcome = execute(&mut host, Command::InsertText("a".into()));
    assert_eq!(outcome.rejection(), Some(&Rejection::DrawnText));
    assert_eq!(slot_text(host.editor.document(), P), "");
    assert_eq!(ends(&host).1, TextEnd::new(P, LEN));
}

#[derive(Debug)]
struct NoHook;

impl DrawnText for NoHook {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        EmptySlots::new().runs(doc)
    }
}

#[test]
fn a_provider_without_the_hook_leaves_its_runs_drawn() {
    let mut host = host_with(document(), Rc::new(NoHook));
    at_end_stop(&mut host);
    let outcome = execute(&mut host, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(outcome.rejection(), Some(&Rejection::DrawnText));
    assert!(host.type_text("a"));
    assert_eq!(slot_text(host.editor.document(), P), "a");
}

#[derive(Debug)]
struct KeepWhole;

impl DrawnText for KeepWhole {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        EmptySlots::new().runs(doc)
    }

    fn materialize_in(
        &self,
        doc: &mut Materializing<'_>,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> proseframe::model::Result<Materialized> {
        let group = doc
            .inline_at(run.pos)
            .into_iter()
            .find(|node| node.family() == GROUP)
            .unwrap();
        if edit.covers(Range::new(group.open, group.close + 1)) {
            return Ok(Materialized::Drawn);
        }
        doc.store(run)
    }
}

#[test]
fn a_provider_can_leave_a_run_drawn_when_its_container_goes_whole() {
    let mut host = host_with(document(), Rc::new(KeepWhole));
    let schema = host.editor.document().schema().clone();
    host.select(10, 16);
    let cut = execute(&mut host, Command::Cut)
        .clipboard()
        .cloned()
        .unwrap();
    assert_eq!(cut.text, DRAWN, "the copy reads the drawn text");
    assert!(
        !cut.fragment
            .unwrap()
            .plain_text(&schema)
            .contains("Desmond"),
        "the fragment holds the empty slot"
    );

    let mut host = host_with(document(), Rc::new(KeepWhole));
    host.select(P, P);
    host.key("shift-right");
    let cut = execute(&mut host, Command::Cut)
        .clipboard()
        .cloned()
        .unwrap();
    assert!(cut.fragment.unwrap().plain_text(&schema).contains(DRAWN));
    assert_eq!(slot_text(host.editor.document(), P), "");
}

#[test]
fn paste_and_case_transforms_run_on_the_stored_run() {
    let (mut host, slots) = fixture(Answer::Store);
    at_end_stop(&mut host);
    let outcome = execute(&mut host, Command::Paste(ClipboardPayload::plain(", 41")));
    assert!(outcome.is_applied(), "{outcome:?}");
    assert_eq!(slot_text(host.editor.document(), P), "Desmond 2016, 41");
    assert_eq!(edits(&slots)[0].1.kind, DrawnEditKind::Insert);

    let (mut host, slots) = fixture(Answer::Store);
    host.select(P, P);
    host.key("shift-right");
    assert!(execute(&mut host, Command::TransformCase(Case::Upper)).is_applied());
    assert_eq!(slot_text(host.editor.document(), P), "DESMOND 2016");
    assert_eq!(edits(&slots)[0].1.kind, DrawnEditKind::Transform);
}

#[test]
fn deleting_to_the_row_s_start_from_the_end_stop_reaches_the_run() {
    let (mut host, slots) = fixture(Answer::Store);
    at_end_stop(&mut host);
    host.key("cmd-backspace");
    assert_eq!(
        edits(&slots),
        vec![(
            P,
            DrawnEdit::new(
                DrawnEditKind::DeleteBackward,
                TextEnd::at(1),
                TextEnd::new(P, LEN)
            )
        )]
    );
    let doc = host.editor.document();
    assert!(!doc.text().contains("Desmond"), "{:?}", doc.text());
    assert!(!doc.text().contains("shown"));
}

#[test]
fn a_dry_run_asks_the_provider_on_a_copy() {
    let (mut host, slots) = fixture(Answer::Store);
    at_end_stop(&mut host);
    let text = host.editor.document().text();
    assert!(
        host.editor
            .can(&Command::DeleteBackward(Granularity::Grapheme))
    );
    assert_eq!(slots.asked.borrow().len(), 1, "asked on the copy");
    assert_eq!(
        host.editor.document().text(),
        text,
        "and nothing stored here"
    );
    assert_eq!(ends(&host).1, TextEnd::new(P, LEN));

    let (mut host, _) = fixture(Answer::Drawn);
    at_end_stop(&mut host);
    assert!(
        !host
            .editor
            .can(&Command::DeleteBackward(Granularity::Grapheme))
    );
}

#[test]
fn two_peers_storing_one_run_at_once_keep_both_copies() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut one, _) = fixture(Answer::Store);
    let peer = one.editor.document_mut().fork().unwrap();
    let mut two = host_with(peer, EmptySlots::answering(Answer::Store).rc());
    at_end_stop(&mut one);
    at_end_stop(&mut two);
    assert!(one.type_text("a"));
    assert!(two.type_text("b"));
    one.merge(two.editor.document_mut()).unwrap();
    two.merge(one.editor.document_mut()).unwrap();
    let (a, b) = (one.editor.document().text(), two.editor.document().text());
    assert_eq!(a, b, "the replicas agree");
    let slot = slot_text(one.editor.document(), P);
    assert!(
        slot == "Desmond 2016aDesmond 2016b" || slot == "Desmond 2016bDesmond 2016a",
        "{slot:?}"
    );
    assert!(laid_out_runs(&mut one).is_empty());
    assert!(laid_out_runs(&mut two).is_empty());
    execute(&mut one, Command::Undo);
    assert_eq!(slot_text(one.editor.document(), P), "Desmond 2016b");
}

#[test]
fn a_peer_s_new_answer_wins_for_runs_nobody_stored() {
    if !testing::skip_unless_merge() {
        return;
    }
    let one_slots = EmptySlots::answering(Answer::Store);
    let mut one = host_with(two_groups(), one_slots.rc());
    let peer = one.editor.document_mut().fork().unwrap();
    let two_slots = EmptySlots::answering(Answer::Store);
    let mut two = host_with(peer, two_slots.rc());
    at_end_stop(&mut one);
    assert!(one.type_text("x"));
    let unwritten = two.editor.document().change_mark();
    *two_slots.text.borrow_mut() = "Desmond 2016a".to_owned();
    two.editor.redraw();
    assert_eq!(two.editor.document().change_mark(), unwritten);
    assert_eq!(laid_out_runs(&mut two), vec!["Desmond 2016a"; 2]);

    two.merge(one.editor.document_mut()).unwrap();
    one.merge(two.editor.document_mut()).unwrap();
    assert_eq!(one.editor.document().text(), two.editor.document().text());
    assert_eq!(slot_text(two.editor.document(), P), "Desmond 2016x");
    let second = P2 + LEN + 1;
    assert_eq!(slot_text(two.editor.document(), second), "");
    assert_eq!(laid_out_runs(&mut two), vec!["Desmond 2016a"]);
    assert_eq!(laid_out_runs(&mut one), vec![DRAWN]);
    *one_slots.text.borrow_mut() = "Desmond 2016a".to_owned();
    one.editor.redraw();
    assert_eq!(laid_out_runs(&mut one), vec!["Desmond 2016a"]);
}
