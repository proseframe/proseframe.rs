use proseframe::engine::drawn::TextEnd;
use proseframe::engine::{Access, Command};
use proseframe::model::{BlockType, Document, Mark, builtin, testing};

use super::{Case, Driver, DriverExt, SIZE};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "typed_text_goes_in_once_and_the_keys_edit",
        typed_text_goes_in_once_and_the_keys_edit,
    ),
    (
        "undo_and_redo_are_the_keymap_s",
        undo_and_redo_are_the_keymap_s,
    ),
    (
        "undo_groups_typing_by_the_view_s_clock",
        undo_groups_typing_by_the_view_s_clock,
    ),
    (
        "bold_and_italic_shortcuts_mark_the_selection",
        bold_and_italic_shortcuts_mark_the_selection,
    ),
    (
        "input_rules_fire_as_they_are_typed",
        input_rules_fire_as_they_are_typed,
    ),
    (
        "a_click_puts_the_caret_under_the_pointer_and_more_clicks_take_a_word_and_the_block",
        a_click_puts_the_caret_under_the_pointer_and_more_clicks_take_a_word_and_the_block,
    ),
    (
        "a_drag_and_a_shift_click_both_extend_from_the_anchor",
        a_drag_and_a_shift_click_both_extend_from_the_anchor,
    ),
    (
        "tab_moves_between_table_cells",
        tab_moves_between_table_cells,
    ),
    (
        "a_read_only_view_takes_no_typing_keys_or_input_method",
        a_read_only_view_takes_no_typing_keys_or_input_method,
    ),
];

pub(super) fn paragraph(text: &str) -> Document {
    let mut doc = testing::fresh();
    if !text.is_empty() {
        doc.insert(1, text).unwrap();
    }
    testing::without_history(&mut doc)
}

fn type_each(d: &mut dyn Driver, text: &str) {
    for c in text.chars() {
        d.type_text(&c.to_string());
    }
}

pub fn typed_text_goes_in_once_and_the_keys_edit(d: &mut dyn Driver) {
    d.open(paragraph("one"), SIZE);
    d.caret_at(1);
    d.type_text("ab");
    assert_eq!(d.block_text(0), "abone", "each character once");
    type_each(d, " x");
    assert_eq!(d.block_text(0), "ab xone", "each character once");
    d.key("backspace");
    d.key("backspace");
    d.key("enter");
    assert_eq!(
        (d.block_text(0), d.block_text(1)),
        ("ab".to_owned(), "one".to_owned())
    );
    d.key("backspace");
    assert_eq!(d.block_text(0), "abone");
    d.key("right");
    d.key("right");
    d.key("backspace");
    assert_eq!(d.block_text(0), "aboe");
    d.key("delete");
    assert_eq!(d.block_text(0), "abo");
}

pub fn undo_and_redo_are_the_keymap_s(d: &mut dyn Driver) {
    d.open(paragraph(""), SIZE);
    d.caret_at(1);
    type_each(d, "abc");
    d.advance_clock(1_000);
    d.key("backspace");
    assert_eq!(d.block_text(0), "ab");
    d.key("cmd-z");
    assert_eq!(d.block_text(0), "abc", "undo put the character back");
    d.key("cmd-shift-z");
    assert_eq!(d.block_text(0), "ab", "redo took it away again");
}

pub fn undo_groups_typing_by_the_view_s_clock(d: &mut dyn Driver) {
    for (pause, expected) in [(600, "abc"), (100, "")] {
        d.open(paragraph(""), SIZE);
        d.caret_at(1);
        d.type_text("abc");
        d.advance_clock(pause);
        d.type_text("def");
        assert_eq!(d.with_editor(|e| e.time_ms()), pause);
        d.key("cmd-z");
        assert_eq!(
            d.block_text(0),
            expected,
            "one Undo, typing resumed {pause} ms later"
        );
    }
}

pub fn bold_and_italic_shortcuts_mark_the_selection(d: &mut dyn Driver) {
    d.open(paragraph("bold text"), SIZE);
    d.with_editor(|e| {
        e.execute(Command::MoveTo {
            pos: 1,
            extend: false,
        })
        .unwrap();
        e.execute(Command::MoveTo {
            pos: 5,
            extend: true,
        })
        .unwrap();
    });
    d.key("cmd-b");
    d.key("cmd-i");
    let (inside, after) = d.with_editor(|e| {
        let doc = e.document();
        (doc.marks_at(2), doc.marks_at(7))
    });
    assert!(
        inside.contains(&Mark::flag(builtin::BOLD)),
        "cmd-b bolded it: {inside:?}"
    );
    assert!(
        inside.contains(&Mark::flag(builtin::ITALIC)),
        "cmd-i italicized it: {inside:?}"
    );
    assert!(
        !after.contains(&Mark::flag(builtin::BOLD)),
        "and nothing outside it"
    );
}

pub fn input_rules_fire_as_they_are_typed(d: &mut dyn Driver) {
    d.open(paragraph(""), SIZE);
    d.caret_at(1);
    type_each(d, "# heading");
    assert_eq!(d.block_text(0), "heading", "`# ` ate the prefix");
    let kind = d.with_editor(|e| e.document().block(0).unwrap().block.type_name.clone());
    assert_eq!(kind, builtin::HEADING, "and made a heading");

    d.open(paragraph(""), SIZE);
    d.caret_at(1);
    type_each(d, "- item");
    assert_eq!(d.block_text(0), "item");
    let kind = d.with_editor(|e| e.document().block(0).unwrap().block.type_name.clone());
    assert_eq!(kind, builtin::BULLET_ITEM, "`- ` made a bullet");

    d.open(paragraph(""), SIZE);
    d.caret_at(1);
    let before = d.with_editor(|e| e.document().block_count());
    type_each(d, "--- ");
    assert!(
        d.with_editor(|e| e.document().block_count()) > before,
        "`--- ` made a block atom and a block after it"
    );
    assert!(!d.text().contains("---"), "and the hyphens are gone");
}

const SENTENCE: &str = "alpha beta gamma delta epsilon";

pub fn a_click_puts_the_caret_under_the_pointer_and_more_clicks_take_a_word_and_the_block(
    d: &mut dyn Driver,
) {
    d.open(paragraph(SENTENCE), SIZE);
    let at = d.caret_point(TextEnd::at(7));
    d.click((at.0 + 1.0, at.1), 1, false);
    assert_eq!(
        d.ends(),
        (TextEnd::at(7), TextEnd::at(7)),
        "a caret where the pointer was"
    );

    let in_beta = d.caret_point(TextEnd::at(9));
    d.click(in_beta, 2, false);
    assert_eq!(d.selected(), "beta", "two clicks take the word");
    d.click(in_beta, 3, false);
    assert_eq!(d.selected(), SENTENCE, "three take the block");
}

pub fn a_drag_and_a_shift_click_both_extend_from_the_anchor(d: &mut dyn Driver) {
    d.open(paragraph(SENTENCE), SIZE);
    let from = d.caret_point(TextEnd::at(1));
    let to = d.caret_point(TextEnd::at(10));
    d.drag((from.0 + 1.0, from.1), (to.0 + 1.0, to.1));
    assert_eq!(d.ends(), (TextEnd::at(1), TextEnd::at(10)));
    let further = d.caret_point(TextEnd::at(15));
    d.click((further.0 + 1.0, further.1), 1, true);
    assert_eq!(
        d.ends(),
        (TextEnd::at(1), TextEnd::at(15)),
        "the anchor did not move"
    );
}

pub(super) fn table() -> Document {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let end = doc.len();
    doc.split_block(end, BlockType::Paragraph).unwrap();
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    for (row, col) in [(1, 1), (1, 0), (0, 1), (0, 0)] {
        let at = cell_start(&doc, &id, row, col);
        doc.insert(at, &format!("r{row}c{col}")).unwrap();
    }
    testing::without_history(&mut doc)
}

fn cell_start(doc: &Document, id: &proseframe::model::TableId, row: usize, col: usize) -> usize {
    let index = doc
        .table(id)
        .and_then(|map| map.cell_at(row, col)?.first_block())
        .expect("a stored cell");
    doc.block(index).expect("a block").range.start + 1
}

pub fn tab_moves_between_table_cells(d: &mut dyn Driver) {
    d.open(table(), SIZE);
    let (first, second) = d.with_editor(|e| {
        let doc = e.document();
        let id = doc.tables().first().expect("a table").clone();
        (cell_start(doc, &id, 0, 0), cell_start(doc, &id, 0, 1))
    });
    d.caret_at(first);
    d.key("tab");
    let (_, head) = d.ends();
    assert!(
        (second..=second + "r0c1".len()).contains(&head.pos),
        "the caret moved into the next cell: {head:?}, whose text begins at {second}"
    );
}

pub fn a_read_only_view_takes_no_typing_keys_or_input_method(d: &mut dyn Driver) {
    for text_input in [true, false] {
        d.open(paragraph("fixed"), SIZE);
        if text_input {
            d.set_access(Access::ReadOnly);
        } else {
            d.with_core(|core| core.set_text_input(false));
        }
        d.frame();
        d.caret_at(3);
        d.type_text("x");
        for key in ["backspace", "delete", "enter", "cmd-b"] {
            d.key(key);
        }
        d.preedit("か");
        d.commit("y");
        assert_eq!(d.text(), paragraph("fixed").text());
        assert!(!d.with_editor(|e| e.is_composing()));
        assert_eq!(d.changes(), 0);
        assert_eq!(
            d.with_editor(|e| e.access().is_writable()),
            !text_input,
            "a view that is no text input leaves its document writable"
        );
    }
}
