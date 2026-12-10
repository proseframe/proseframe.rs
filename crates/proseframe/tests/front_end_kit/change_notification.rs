use proseframe::document::Feature;
use proseframe::engine::drawn::TextEnd;
use proseframe::engine::{Access, Command, Keystroke};
use proseframe::extension::{Extension, Handled, Host};
use proseframe::model::{Document, Schema, testing};
use proseframe::view::theme::Theme;

use super::{Case, Driver, DriverExt, SIZE};

pub(super) const CASES: &[(&str, Case)] = &[
    ("every_edit_is_one_change", every_edit_is_one_change),
    (
        "a_selection_that_moves_and_what_is_not_the_document_are_no_change",
        a_selection_that_moves_and_what_is_not_the_document_are_no_change,
    ),
    (
        "a_change_an_extension_or_the_host_makes_is_one_change",
        a_change_an_extension_or_the_host_makes_is_one_change,
    ),
    (
        "an_edit_through_the_engine_handle_is_laid_out_and_is_one_change",
        an_edit_through_the_engine_handle_is_laid_out_and_is_one_change,
    ),
    (
        "a_merge_through_the_front_end_is_laid_out_and_is_one_change",
        a_merge_through_the_front_end_is_laid_out_and_is_one_change,
    ),
    (
        "a_merge_through_the_engine_handle_is_laid_out_by_the_next_frame",
        a_merge_through_the_engine_handle_is_laid_out_by_the_next_frame,
    ),
    (
        "a_click_right_after_a_merge_through_the_engine_handle_lands_in_the_new_text",
        a_click_right_after_a_merge_through_the_engine_handle_lands_in_the_new_text,
    ),
    (
        "an_edit_the_store_fails_is_no_change_and_is_reported",
        an_edit_the_store_fails_is_no_change_and_is_reported,
    ),
];

fn open(d: &mut dyn Driver) {
    let mut doc = testing::fresh();
    doc.insert(1, "one two").unwrap();
    doc.take_changes();
    d.open(doc, SIZE);
    assert_eq!(d.changes(), 0, "opening is not a change");
}

pub fn every_edit_is_one_change(d: &mut dyn Driver) {
    open(d);
    d.caret_at(8);
    d.type_text("!");
    assert_eq!(d.changes(), 1, "typed text");
    d.key("enter");
    assert_eq!(d.changes(), 1, "a split");
    d.key("backspace");
    assert_eq!(d.changes(), 1, "a join");
    d.with_editor(|e| {
        e.execute(Command::MoveTo {
            pos: 1,
            extend: false,
        })
        .unwrap();
        e.execute(Command::MoveTo {
            pos: 4,
            extend: true,
        })
        .unwrap();
    });
    d.key("cmd-b");
    assert_eq!(d.changes(), 1, "a mark");
    d.key("cmd-z");
    assert_eq!(d.changes(), 1, "an undo");
    d.frame();
    assert_eq!(d.changes(), 0);
    d.caret_at(9);
    d.type_text("a");
    d.type_text("b");
    assert_eq!(d.changes(), 2);
    assert_eq!(d.block_text(0), "one two!ab");
}

pub fn a_selection_that_moves_and_what_is_not_the_document_are_no_change(d: &mut dyn Driver) {
    open(d);
    d.caret_at(2);
    d.key("right");
    d.key("shift-right");
    d.key("cmd-a");
    d.execute(Command::MoveTo {
        pos: 5,
        extend: true,
    });
    d.frame();
    d.set_theme(Theme::dark());
    d.frame();
    d.with_layout(|layout, _, _| layout.invalidate_all());
    d.frame();
    assert_eq!(d.changes(), 0);
    d.caret_at(1);
    d.key("backspace");
    assert_eq!(d.changes(), 0);
    d.set_access(Access::ReadOnly);
    d.type_text("x");
    assert_eq!(d.changes(), 0);
    assert_eq!(d.block_text(0), "one two");
}

struct Star;

impl Extension for Star {
    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        if key == &Keystroke::parse("cmd-8").unwrap() {
            host.execute(Command::InsertText("*".to_owned())).unwrap();
            Handled::Consumed
        } else {
            Handled::Pass
        }
    }
}

pub fn a_change_an_extension_or_the_host_makes_is_one_change(d: &mut dyn Driver) {
    open(d);
    d.add_feature(Feature::new("star").extension(|| Star));
    d.caret_at(1);
    d.key("cmd-8");
    assert_eq!(d.changes(), 1, "the extension's");
    assert_eq!(d.block_text(0), "*one two");

    let outcome = d.execute(Command::InsertText("+".to_owned()));
    assert!(outcome.document_changed());
    assert_eq!(d.changes(), 1, "the host's command");
    assert_eq!(d.changes(), 0, "and only once");

    d.with_editor(|e| {
        let end = e.document().len();
        e.document_mut().insert(end, "?").unwrap();
    });
    assert_eq!(d.changes(), 1, "the host's own edit");
    assert_eq!(d.block_text(0), "*+one two?");
}

pub fn an_edit_through_the_engine_handle_is_laid_out_and_is_one_change(d: &mut dyn Driver) {
    open(d);
    d.with_editor(|e| e.execute(Command::InsertText("XYZ".into())).unwrap());
    assert_eq!(d.laid_out(0), "XYZone two");
    assert_eq!(d.changes(), 1);
    assert_eq!(d.changes(), 0, "and only once");
}

fn past_the_end(d: &mut dyn Driver) -> (f32, f32) {
    let (x, y) = d.caret_point(TextEnd::at(8));
    (x + 100.0, y)
}

fn click_and_type_lands_at_the_end(d: &mut dyn Driver, at: (f32, f32)) {
    d.click(at, 1, false);
    d.type_text("!");
    assert_eq!(d.block_text(0), "XYZone two!");
}

fn peer(d: &mut dyn Driver) -> Document {
    let mut peer = d.with_editor(|e| e.document_mut().fork().unwrap());
    peer.insert(1, "XYZ").unwrap();
    peer
}

pub fn a_merge_through_the_front_end_is_laid_out_and_is_one_change(d: &mut dyn Driver) {
    if !testing::skip_unless_merge() {
        return;
    }
    open(d);
    let at = past_the_end(d);
    let mut peer = peer(d);
    d.merge(&mut peer);
    assert_eq!(d.changes(), 1, "the merge");
    assert_eq!(d.laid_out(0), "XYZone two");
    click_and_type_lands_at_the_end(d, at);
}

pub fn a_merge_through_the_engine_handle_is_laid_out_by_the_next_frame(d: &mut dyn Driver) {
    if !testing::skip_unless_merge() {
        return;
    }
    open(d);
    let at = past_the_end(d);
    let mut peer = peer(d);
    d.with_editor(|e| {
        e.merge(&mut peer).unwrap();
    });
    assert_eq!(d.laid_out(0), "XYZone two");
    assert_eq!(d.changes(), 1, "the merge");
    click_and_type_lands_at_the_end(d, at);
}

pub fn a_click_right_after_a_merge_through_the_engine_handle_lands_in_the_new_text(
    d: &mut dyn Driver,
) {
    if !testing::skip_unless_merge() {
        return;
    }
    open(d);
    let at = past_the_end(d);
    let mut peer = peer(d);
    d.with_editor(|e| {
        e.merge(&mut peer).unwrap();
    });
    click_and_type_lands_at_the_end(d, at);
}

pub fn an_edit_the_store_fails_is_no_change_and_is_reported(d: &mut dyn Driver) {
    let (store, switch) = crate::failing::FailingStore::new(testing::fresh_store());
    let mut doc = Document::with_store(Box::new(store), Schema::builtin()).unwrap();
    doc.insert(1, "one two").unwrap();
    doc.take_changes();
    d.open(doc, SIZE);
    assert_eq!(d.changes(), 0);
    switch.fail_insert_after(0);
    d.caret_at(8);
    d.type_text("!");
    assert_eq!(d.changes(), 0);
    assert_eq!(d.failures(), 1);
    assert_eq!(d.block_text(0), "one two");
}
