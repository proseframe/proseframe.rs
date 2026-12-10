use proseframe::engine::drawn::{DrawnEdit, DrawnEditKind, TextEnd};
use proseframe::model::{Document, Range};

use super::{Case, Driver, DriverExt, SIZE};
use crate::drawn_common::{Answer, DRAWN, EmptySlots, LEN, P, SLOT, document};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "typing_at_the_end_stop_stores_the_run_and_is_one_undo_step_with_it",
        typing_at_the_end_stop_stores_the_run_and_is_one_undo_step_with_it,
    ),
    (
        "typing_at_the_start_stop_lands_before_the_stored_run",
        typing_at_the_start_stop_lands_before_the_stored_run,
    ),
    (
        "a_composition_at_the_end_stop_starts_by_storing_the_run",
        a_composition_at_the_end_stop_starts_by_storing_the_run,
    ),
    (
        "an_input_method_s_text_for_the_selection_it_was_told_lands_after_the_run",
        an_input_method_s_text_for_the_selection_it_was_told_lands_after_the_run,
    ),
    (
        "a_deletion_around_the_caret_counts_the_stored_run",
        a_deletion_around_the_caret_counts_the_stored_run,
    ),
];

fn open(d: &mut dyn Driver, answer: Answer) -> EmptySlots {
    let slots = EmptySlots::answering(answer);
    d.open(document(), SIZE);
    d.with_editor(|e| e.set_drawn_text("slots", slots.rc()));
    d.frame();
    slots
}

fn at_end_stop(d: &mut dyn Driver) {
    d.caret_at(P);
    d.key("right");
    assert_eq!(d.ends().1, TextEnd::new(P, LEN));
}

fn slot_text(d: &mut dyn Driver) -> String {
    d.with_editor(|e| {
        let doc: &Document = e.document();
        let slot = doc
            .inline_at(P)
            .into_iter()
            .find(|node| node.family() == SLOT)
            .expect("a slot there");
        doc.text_range(Range::new(slot.open + 1, slot.close))
    })
}

fn laid_out_runs(d: &mut dyn Driver) -> Vec<String> {
    d.frame();
    d.with_layout(|layout, _, _| {
        layout
            .block_layout(0)
            .unwrap()
            .drawn
            .iter()
            .map(|run| run.text.clone())
            .collect()
    })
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

pub fn typing_at_the_end_stop_stores_the_run_and_is_one_undo_step_with_it(d: &mut dyn Driver) {
    let slots = open(d, Answer::Store);
    let before = d.text();
    let depth = d.with_editor(|e| e.document().undo_depth());
    at_end_stop(d);
    d.type_text("a");
    assert_eq!(slot_text(d), "Desmond 2016a");
    assert_eq!(d.ends(), (TextEnd::at(26), TextEnd::at(26)));
    assert!(
        laid_out_runs(d).is_empty(),
        "the stored text is laid out, not drawn"
    );
    assert_eq!(
        edits(&slots),
        vec![(P, caret(DrawnEditKind::Insert, TextEnd::new(P, LEN)))]
    );
    d.type_text("b");
    assert_eq!(slot_text(d), "Desmond 2016ab");
    assert_eq!(slots.asked.borrow().len(), 1);
    assert_eq!(d.with_editor(|e| e.document().undo_depth()), depth + 1);

    d.key("cmd-z");
    assert_eq!(d.text(), before);
    assert_eq!(slot_text(d), "");
    assert_eq!(laid_out_runs(d), vec![DRAWN.to_owned()]);
    assert_eq!(d.ends().1, TextEnd::new(P, LEN));
    d.key("cmd-shift-z");
    assert_eq!(slot_text(d), "Desmond 2016ab");
    assert_eq!(d.ends().1, TextEnd::at(27));
    assert!(laid_out_runs(d).is_empty());
}

pub fn typing_at_the_start_stop_lands_before_the_stored_run(d: &mut dyn Driver) {
    let slots = open(d, Answer::Store);
    d.caret_at(P);
    assert_eq!(d.ends().1, TextEnd::at(P));
    d.type_text("a");
    assert_eq!(slot_text(d), "aDesmond 2016");
    assert_eq!(d.ends().1, TextEnd::at(P + 1));
    assert_eq!(
        edits(&slots),
        vec![(P, caret(DrawnEditKind::Insert, TextEnd::at(P)))]
    );
}

pub fn a_composition_at_the_end_stop_starts_by_storing_the_run(d: &mut dyn Driver) {
    let slots = open(d, Answer::Store);
    let before = d.text();
    at_end_stop(d);
    d.preedit("a");
    assert_eq!(
        d.with_editor(|e| e.composition_range()),
        Some(Range::new(P + LEN, P + LEN + 1)),
        "the marked text is after the stored run"
    );
    assert_eq!(
        edits(&slots),
        vec![(P, caret(DrawnEditKind::Insert, TextEnd::new(P, LEN)))]
    );
    d.commit("ä");
    assert!(!d.with_editor(|e| e.is_composing()));
    assert_eq!(slot_text(d), "Desmond 2016ä");
    assert_eq!(slots.asked.borrow().len(), 1, "asked once, when it opened");
    d.key("cmd-z");
    assert_eq!(d.text(), before);
    assert_eq!(d.ends().1, TextEnd::new(P, LEN));

    open(d, Answer::Store);
    at_end_stop(d);
    d.preedit("a");
    d.with_editor(|e| {
        e.cancel_composition().unwrap();
    });
    assert_eq!(d.text(), before);
    assert_eq!(laid_out_runs(d), vec![DRAWN.to_owned()]);
    assert_eq!(d.ends().1, TextEnd::new(P, LEN));

    open(d, Answer::Refuse);
    at_end_stop(d);
    d.preedit("a");
    assert!(!d.with_editor(|e| e.is_composing()));
    assert_eq!(d.text(), before);

    open(d, Answer::Store);
    d.caret_at(P);
    d.commit("x");
    assert_eq!(slot_text(d), "xDesmond 2016");
}

pub fn an_input_method_s_text_for_the_selection_it_was_told_lands_after_the_run(
    d: &mut dyn Driver,
) {
    open(d, Answer::Store);
    at_end_stop(d);
    d.commit_over_selection("a");
    assert_eq!(slot_text(d), "Desmond 2016a");
}

pub fn a_deletion_around_the_caret_counts_the_stored_run(d: &mut dyn Driver) {
    let slots = open(d, Answer::Store);
    let before = d.text();
    at_end_stop(d);
    d.delete_surrounding(1, 0);
    assert_eq!(slot_text(d), "Desmond 201");
    assert_eq!(
        edits(&slots),
        vec![(
            P,
            caret(DrawnEditKind::DeleteBackward, TextEnd::new(P, LEN))
        )]
    );
    d.commit("7");
    assert_eq!(slot_text(d), "Desmond 2017");
    d.key("cmd-z");
    assert_eq!(d.text(), before);

    open(d, Answer::Store);
    d.caret_at(P);
    d.delete_surrounding(0, 2);
    assert_eq!(slot_text(d), "smond 2016");
}
