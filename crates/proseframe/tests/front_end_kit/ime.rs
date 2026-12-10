use proseframe::engine::Command;
use proseframe::engine::drawn::TextEnd;
use proseframe::model::Range;

use super::typing::{paragraph, table};
use super::{Case, Driver, DriverExt, SIZE};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "a_preedit_grows_shrinks_and_commits_as_one_undo_step",
        a_preedit_grows_shrinks_and_commits_as_one_undo_step,
    ),
    (
        "a_candidate_replaced_by_another_leaves_only_the_second",
        a_candidate_replaced_by_another_leaves_only_the_second,
    ),
    (
        "an_empty_preedit_gives_the_composition_up",
        an_empty_preedit_gives_the_composition_up,
    ),
    (
        "a_selection_is_replaced_by_a_composition",
        a_selection_is_replaced_by_a_composition,
    ),
    (
        "a_composition_inside_a_table_cell_composes_in_the_cell",
        a_composition_inside_a_table_cell_composes_in_the_cell,
    ),
    (
        "the_candidate_window_is_at_the_caret_and_stays_at_the_start_of_the_marked_text",
        the_candidate_window_is_at_the_caret_and_stays_at_the_start_of_the_marked_text,
    ),
    (
        "a_correction_around_the_caret_is_one_undo_step",
        a_correction_around_the_caret_is_one_undo_step,
    ),
    (
        "a_click_ends_a_composition_and_keeps_what_was_composed",
        a_click_ends_a_composition_and_keeps_what_was_composed,
    ),
];

fn marked(d: &mut dyn Driver) -> Option<String> {
    d.with_editor(|e| {
        let range = e.composition_range()?;
        Some(e.document().text_range(range))
    })
}

pub fn a_preedit_grows_shrinks_and_commits_as_one_undo_step(d: &mut dyn Driver) {
    d.open(paragraph("ab"), SIZE);
    d.caret_at(2);
    d.preedit("か");
    assert_eq!(d.block_text(0), "aかb");
    d.preedit("かな");
    assert_eq!(d.block_text(0), "aかなb");
    assert_eq!(
        d.with_editor(|e| e.composition_range()),
        Some(Range::new(2, 4))
    );
    assert_eq!(
        d.ends().1,
        TextEnd::at(4),
        "the caret at the marked text's end"
    );
    d.preedit("か");
    assert_eq!(marked(d).as_deref(), Some("か"), "and it shrinks");
    d.commit("仮名");
    assert_eq!(
        d.block_text(0),
        "a仮名b",
        "the commit replaces the marked text, once"
    );
    assert_eq!(marked(d), None, "and closes the session");
    d.key("cmd-z");
    assert_eq!(d.block_text(0), "ab", "the composition is one undo step");

    d.open(paragraph("caf"), SIZE);
    d.caret_at(4);
    d.preedit("\u{b4}");
    assert_eq!(d.block_text(0), "caf\u{b4}");
    d.commit("é");
    assert_eq!(d.block_text(0), "café");
    assert_eq!(marked(d), None);
}

pub fn a_candidate_replaced_by_another_leaves_only_the_second(d: &mut dyn Driver) {
    d.open(paragraph(""), SIZE);
    d.caret_at(1);
    d.preedit("にほん");
    d.preedit("ニホン");
    assert_eq!(marked(d).as_deref(), Some("ニホン"));
    assert_eq!(d.block_text(0), "ニホン", "and not both candidates");
}

pub fn an_empty_preedit_gives_the_composition_up(d: &mut dyn Driver) {
    d.open(paragraph("ab"), SIZE);
    d.caret_at(3);
    d.preedit("にほん");
    assert_eq!(d.block_text(0), "abにほん");
    d.preedit("");
    assert_eq!(marked(d), None, "the session closed");
    assert_eq!(d.block_text(0), "ab", "and took its text with it");
}

pub fn a_selection_is_replaced_by_a_composition(d: &mut dyn Driver) {
    d.open(paragraph("hello world"), SIZE);
    d.with_editor(|e| {
        e.execute(Command::MoveTo {
            pos: 1,
            extend: false,
        })
        .unwrap();
        e.execute(Command::MoveTo {
            pos: 6,
            extend: true,
        })
        .unwrap();
    });
    assert_eq!(d.selected(), "hello");
    d.preedit("にほん");
    assert_eq!(d.block_text(0), "にほん world");
    d.commit("日本");
    assert_eq!(d.block_text(0), "日本 world");
    d.key("cmd-z");
    assert_eq!(d.block_text(0), "hello world");
}

pub fn a_composition_inside_a_table_cell_composes_in_the_cell(d: &mut dyn Driver) {
    d.open(table(), SIZE);
    let (cell, end) = d.with_editor(|e| {
        let doc = e.document();
        let id = doc.tables().first().expect("a table").clone();
        let index = doc
            .table(&id)
            .and_then(|map| map.cell_at(1, 0)?.first_block())
            .expect("a stored cell");
        (
            index,
            doc.block(index).unwrap().range.start + 1 + "r1c0".len(),
        )
    });
    let text = d.text();
    d.caret_at(end);
    d.preedit("にほん");
    assert_eq!(d.block_text(cell), "r1c0にほん");
    d.commit("日本");
    assert_eq!(d.block_text(cell), "r1c0日本");
    assert_eq!(marked(d), None);
    assert_eq!(
        d.text().replace("日本", ""),
        text,
        "and nothing else in the document changed"
    );
}

pub fn the_candidate_window_is_at_the_caret_and_stays_at_the_start_of_the_marked_text(
    d: &mut dyn Driver,
) {
    d.open(paragraph("hello "), SIZE);
    d.caret_at(7);
    let (x, y) = d.caret_point(TextEnd::at(7));
    let before = d
        .candidate_rect()
        .expect("a focused view reports a rectangle");
    assert!(
        (before.x - x).abs() <= 1.0,
        "at the caret: {before:?} against {x}"
    );
    assert!(
        before.y <= y && y <= before.y + before.height,
        "on its row: {before:?}"
    );
    d.preedit("にほんご");
    let during = d.candidate_rect().expect("a rectangle while composing");
    assert!(
        (during.x - before.x).abs() <= 1.0,
        "at the start of the composition: {during:?} against {before:?}"
    );
}

pub fn a_correction_around_the_caret_is_one_undo_step(d: &mut dyn Driver) {
    d.open(paragraph("teh cat"), SIZE);
    d.caret_at(4);
    let entries = d.with_editor(|e| e.document().undo_depth());
    d.delete_surrounding(3, 0);
    assert_eq!(d.block_text(0), " cat");
    d.commit("the");
    assert_eq!(d.block_text(0), "the cat");
    assert_eq!(
        d.with_editor(|e| e.document().undo_depth()),
        entries + 1,
        "the correction is one thing the user did"
    );
}

pub fn a_click_ends_a_composition_and_keeps_what_was_composed(d: &mut dyn Driver) {
    d.open(paragraph("ab"), SIZE);
    d.caret_at(3);
    d.preedit("にほん");
    assert!(d.with_editor(|e| e.is_composing()));
    let start = d.caret_point(TextEnd::at(1));
    d.click(start, 1, false);
    assert!(
        !d.with_editor(|e| e.is_composing()),
        "the session is closed"
    );
    assert_eq!(d.block_text(0), "abにほん", "and what was composed stays");
}
