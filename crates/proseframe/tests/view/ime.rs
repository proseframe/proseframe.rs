use crate::view::view_rig::SHAPER;
use crate::view::view_rig::docs::editor_and_layout;
use crate::view::view_rig::typography;
use proseframe::adapter::front_end::{FrontEnd, ime};
use proseframe::engine::{Editor, Selection, SurfaceConfig};
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::testing;

#[test]
fn utf16_offsets_count_code_units_and_positions_count_characters() {
    let (mut editor, layout) = editor_and_layout(&["a\u{1F600}b"], 400.0);
    editor.set_selection(Selection::caret(1)).unwrap();

    let (block, start, text) = ime::caret_block(&editor, &layout);
    assert_eq!((block, start), (0, 0));
    assert_eq!(text, "a\u{1F600}b");

    assert_eq!(ime::char_to_utf16(&text, 0), 0);
    assert_eq!(ime::char_to_utf16(&text, 1), 1);
    assert_eq!(ime::char_to_utf16(&text, 2), 3);
    assert_eq!(ime::char_to_utf16(&text, 3), 4);
    assert_eq!(ime::utf16_to_char(&text, 1), 1);
    assert_eq!(ime::utf16_to_char(&text, 2), 2);
    assert_eq!(ime::utf16_to_char(&text, 3), 2);

    assert_eq!(ime::utf16_of(&editor, &layout, 1), 0);
    assert_eq!(ime::utf16_of(&editor, &layout, 2), 1);
    assert_eq!(ime::utf16_of(&editor, &layout, 3), 3);
    let range = ime::doc_range(&editor, &layout, &(1..3));
    assert_eq!((range.start, range.end), (2, 3));
    #[allow(clippy::reversed_empty_ranges)]
    let backwards = 3..1;
    assert_eq!(ime::doc_range(&editor, &layout, &backwards), range);
}

#[test]
fn the_coordinate_space_is_the_carets_block_not_the_document() {
    let (mut editor, layout) = editor_and_layout(&["first", "second"], 400.0);
    editor.set_selection(Selection::caret(9)).unwrap();
    let (block, start, text) = ime::caret_block(&editor, &layout);
    assert_eq!((block, start, text.as_str()), (1, 6, "second"));
    assert_eq!(ime::utf16_of(&editor, &layout, 9), 2);
    let range = ime::doc_range(&editor, &layout, &(0..3));
    assert_eq!((range.start, range.end), (7, 10));
}

#[test]
fn text_for_range_clamps_to_the_block_and_answers_what_it_gave() {
    let (mut editor, layout) = editor_and_layout(&["abc"], 400.0);
    editor.set_selection(Selection::caret(1)).unwrap();
    let (text, actual) = ime::text_for_range(&editor, &layout, 1..99);
    assert_eq!(text, "bc");
    assert_eq!(actual, 1..3);
}

#[test]
fn committing_marked_text_through_insert_text_applies_both_outcomes() {
    let (mut editor, mut layout) = editor_and_layout(&["abc"], 400.0);
    layout.layout_all(editor.document(), &SHAPER);
    editor.set_selection(Selection::caret(4)).unwrap();

    ime::replace_and_mark(&mut editor, &mut layout, None, "\u{b4}", None).expect("marked");
    layout.layout_all(editor.document(), &SHAPER);
    assert_eq!(layout.block_layout(0).unwrap().text, "abc\u{b4}");
    assert_eq!(ime::marked_range_utf16(&editor, &layout), Some(3..4));

    ime::insert_text(&mut editor, &mut layout, None, "é").expect("committed");
    assert!(!editor.is_composing(), "the commit closes the session");
    layout.layout_all(editor.document(), &SHAPER);
    assert_eq!(
        layout.block_layout(0).unwrap().text,
        "abcé",
        "the update's change records reached the layout too"
    );
    assert_eq!(ime::marked_range_utf16(&editor, &layout), None);
}

#[test]
fn an_empty_marked_string_is_the_input_method_giving_up() {
    let (mut editor, mut layout) = editor_and_layout(&["abc"], 400.0);
    editor.set_selection(Selection::caret(4)).unwrap();
    ime::replace_and_mark(&mut editor, &mut layout, None, "\u{b4}", None).expect("marked");
    assert!(editor.is_composing());
    ime::replace_and_mark(&mut editor, &mut layout, None, "", None).expect("updated");
    ime::end_composition(&mut editor, &mut layout).expect("ended");
    assert!(!editor.is_composing());
    assert_eq!(editor.document().block_text(0).unwrap(), "abc");
}

#[test]
fn a_selection_spanning_blocks_is_reported_inside_the_carets_block() {
    let (mut editor, layout) = editor_and_layout(&["first", "second"], 400.0);
    editor.set_selection(Selection::new(3, 9)).unwrap();
    let (range, reversed) = ime::selected_range_utf16(&editor, &layout);
    assert_eq!(range, 0..2);
    assert!(!reversed);
    editor.set_selection(Selection::new(9, 8)).unwrap();
    let (range, reversed) = ime::selected_range_utf16(&editor, &layout);
    assert_eq!(range, 1..2);
    assert!(reversed);
}

#[test]
fn a_commit_that_arrives_after_the_preedit_was_cleared_is_one_undo_entry() {
    let (mut editor, mut layout) = editor_and_layout(&["abc"], 400.0);
    editor.set_selection(Selection::caret(4)).unwrap();
    let entries = editor.document().undo_depth();

    ime::replace_and_mark(&mut editor, &mut layout, None, "にほ", None).expect("marked");
    ime::replace_and_mark(&mut editor, &mut layout, None, "", None).expect("cleared");
    ime::end_composition(&mut editor, &mut layout).expect("ended");
    assert!(!editor.is_composing());
    assert_eq!(editor.document().block_text(0).unwrap(), "abc");

    ime::insert_text(&mut editor, &mut layout, None, "日本").expect("committed");
    assert_eq!(editor.document().block_text(0).unwrap(), "abc日本");
    assert_eq!(
        editor.document().undo_depth(),
        entries + 1,
        "one entry for the whole composition, not two"
    );

    editor.document_mut().undo().unwrap();
    assert_eq!(
        editor.document().block_text(0).unwrap(),
        "abc",
        "and one press of Undo takes the whole of it back"
    );
}

#[test]
fn a_command_between_the_two_halves_stops_them_joining() {
    let (mut editor, mut layout) = editor_and_layout(&["abc"], 400.0);
    editor.set_selection(Selection::caret(4)).unwrap();

    ime::replace_and_mark(&mut editor, &mut layout, None, "にほ", None).expect("marked");
    ime::replace_and_mark(&mut editor, &mut layout, None, "", None).expect("cleared");
    ime::end_composition(&mut editor, &mut layout).expect("ended");
    let entries = editor.document().undo_depth();

    editor.set_selection(Selection::caret(2)).unwrap();
    ime::insert_text(&mut editor, &mut layout, None, "X").expect("typed");
    assert_eq!(
        editor.document().undo_depth(),
        entries + 1,
        "the typed character is its own entry"
    );
}

#[test]
fn the_marked_text_commit_still_closes_the_session_itself() {
    let (mut editor, mut layout) = editor_and_layout(&["abc"], 400.0);
    editor.set_selection(Selection::caret(4)).unwrap();
    let entries = editor.document().undo_depth();

    ime::replace_and_mark(&mut editor, &mut layout, None, "にほ", None).expect("marked");
    assert!(editor.is_composing());
    ime::insert_text(&mut editor, &mut layout, None, "日本").expect("committed");
    assert!(!editor.is_composing());
    assert_eq!(editor.document().block_text(0).unwrap(), "abc日本");
    assert_eq!(editor.document().undo_depth(), entries + 1);
}

#[test]
fn delete_surrounding_takes_characters_from_both_sides_of_the_caret() {
    let (mut editor, mut layout) = editor_and_layout(&["abcdef"], 400.0);
    editor.set_selection(Selection::caret(4)).unwrap();
    ime::delete_surrounding(&mut editor, &mut layout, 2, 1).expect("deleted");
    assert_eq!(editor.document().block_text(0).unwrap(), "aef");
    assert_eq!(editor.selection().head(), 2, "the caret is where they met");
}

#[test]
fn delete_surrounding_clamps_to_the_block_and_does_nothing_for_nothing() {
    let (mut editor, mut layout) = editor_and_layout(&["ab", "cd"], 400.0);
    let start = editor.document().block(1).unwrap().range.start;
    editor.set_selection(Selection::caret(start + 2)).unwrap();

    ime::delete_surrounding(&mut editor, &mut layout, 99, 99).expect("deleted");
    assert_eq!(editor.document().block_text(1).unwrap(), "");
    assert_eq!(
        editor.document().block_text(0).unwrap(),
        "ab",
        "the block before is untouched"
    );

    assert!(
        ime::delete_surrounding(&mut editor, &mut layout, 0, 0).is_ok_and(|o| o.is_none()),
        "nothing on either side is not an edit"
    );
}

#[test]
fn a_commit_right_after_a_deletion_of_the_surroundings_is_one_undo_entry() {
    let (mut editor, mut layout) = editor_and_layout(&["teh cat"], 400.0);
    editor.set_selection(Selection::caret(4)).unwrap();
    let entries = editor.document().undo_depth();

    ime::delete_surrounding(&mut editor, &mut layout, 3, 0).expect("deleted");
    ime::insert_text(&mut editor, &mut layout, None, "the").expect("committed");
    assert_eq!(editor.document().block_text(0).unwrap(), "the cat");
    assert_eq!(
        editor.document().undo_depth(),
        entries + 1,
        "the correction is one thing the user did"
    );

    editor.document_mut().undo().unwrap();
    assert_eq!(editor.document().block_text(0).unwrap(), "teh cat");
}

fn front_end(text: &str) -> (Editor, DocumentLayout, FrontEnd) {
    let mut doc = testing::fresh();
    doc.insert(1, text).unwrap();
    doc.take_changes();
    let (mut editor, layout, core) = FrontEnd::open(doc, SurfaceConfig::rich_text(), typography());
    let end = editor.document().len();
    editor.set_selection(Selection::caret(end)).unwrap();
    (editor, layout, core)
}

#[test]
fn a_peers_change_beside_the_marked_text_keeps_the_session_and_the_reported_marked_range_follows() {
    if !testing::skip_unless_merge() {
        return;
    }
    for continued in [false, true] {
        let (mut editor, mut layout, mut core) = front_end("abc");
        let mut bound = core.bind(&mut editor, &mut layout);
        let entries = bound.editor.document().undo_depth();
        assert!(bound.replace_and_mark(None, "かな", Some(2..2)));
        let mut peer = bound.editor.document_mut().fork().unwrap();
        peer.insert(1, "XY").unwrap();
        bound.merge(&mut peer).unwrap();
        assert!(bound.editor.is_composing());
        assert_eq!(
            ime::marked_range_utf16(bound.editor, bound.layout),
            Some(5..7)
        );
        if continued {
            assert!(bound.replace_and_mark(None, "かなこ", Some(3..3)));
            assert_eq!(
                ime::marked_range_utf16(bound.editor, bound.layout),
                Some(5..8)
            );
        }
        assert!(bound.insert_from_input(None, "仮名"));
        assert_eq!(
            bound.editor.document().block_text(0).as_deref(),
            Some("XYabc仮名"),
            "after another marked string: {continued}"
        );
        assert_eq!(bound.editor.document().undo_depth(), entries + 1);
    }
}

#[test]
fn a_platform_commit_after_a_peer_ended_the_composition_replaces_the_marked_text() {
    if !testing::skip_unless_merge() {
        return;
    }
    let bold = proseframe::model::Mark::flag(proseframe::model::builtin::BOLD);
    for continued in [false, true] {
        let (mut editor, mut layout, mut core) = front_end("abc");
        let mut bound = core.bind(&mut editor, &mut layout);
        assert!(bound.replace_and_mark(None, "かな", Some(2..2)));
        let mut peer = bound.editor.document_mut().fork().unwrap();
        peer.set_mark(proseframe::model::Range::new(4, 6), &bold, true)
            .unwrap();
        bound.merge(&mut peer).unwrap();
        assert!(!bound.editor.is_composing(), "the engine ended the session");
        if continued {
            assert!(bound.replace_and_mark(None, "かなこ", Some(3..3)));
        }
        assert!(bound.insert_from_input(None, "仮名"));
        assert_eq!(
            bound.editor.document().block_text(0).as_deref(),
            Some("abc仮名"),
            "after another marked string: {continued}"
        );
    }
}

#[test]
fn a_platform_commit_after_a_command_or_a_removal_takes_nothing_else() {
    let (mut editor, mut layout, mut core) = front_end("abc");
    let mut bound = core.bind(&mut editor, &mut layout);
    assert!(bound.replace_and_mark(None, "かな", Some(2..2)));
    bound
        .parts()
        .execute(proseframe::engine::Command::SelectAll)
        .unwrap();
    let end = bound.editor.document().len();
    bound.editor.set_selection(Selection::caret(end)).unwrap();
    assert!(bound.insert_from_input(None, "仮名"));
    assert_eq!(
        bound.editor.document().block_text(0).as_deref(),
        Some("abc仮名")
    );

    let (mut editor, mut layout, mut core) = front_end("abc");
    let mut bound = core.bind(&mut editor, &mut layout);
    assert!(bound.replace_and_mark(None, "かな", Some(2..2)));
    bound
        .parts()
        .execute(proseframe::engine::Command::DeleteBackward(
            proseframe::engine::Granularity::Grapheme,
        ))
        .unwrap();
    assert!(bound.insert_from_input(None, "!"));
    assert_eq!(
        bound.editor.document().block_text(0).as_deref(),
        Some("abcか!"),
        "the marked text was not all there, so the commit replaces nothing"
    );
}

#[test]
fn an_empty_marked_string_with_no_session_deletes_nothing() {
    let (mut editor, mut layout) = editor_and_layout(&["hello"], 400.0);
    editor.set_selection(Selection::new(2, 5)).unwrap();
    ime::replace_and_mark(&mut editor, &mut layout, None, "", None).expect("nothing to do");
    assert!(!editor.is_composing());
    assert_eq!(editor.document().block_text(0).as_deref(), Some("hello"));
    assert_eq!(editor.selection(), Selection::new(2, 5));
}

#[test]
fn deleting_a_huge_count_around_the_caret_deletes_as_much_as_there_is() {
    let (mut editor, mut layout) = editor_and_layout(&["hello world"], 400.0);
    editor.set_selection(Selection::caret(4)).unwrap();
    ime::delete_surrounding(&mut editor, &mut layout, 0, usize::MAX).expect("deleted");
    assert_eq!(editor.document().block_text(0).as_deref(), Some("hel"));
}

#[test]
fn accepting_marked_text_keeps_it_and_answers_whether_a_session_was_open() {
    let (mut editor, mut layout, mut core) = front_end("ab");
    let mut bound = core.bind(&mut editor, &mut layout);
    assert!(!bound.accept_marked_text(), "nothing is open");
    assert!(bound.replace_and_mark(None, "´", None));
    assert!(bound.accept_marked_text());
    assert!(!editor.is_composing());
    assert_eq!(editor.document().block_text(0).as_deref(), Some("ab´"));
}

#[test]
fn making_the_view_read_only_mid_composition_cancels_the_composition() {
    let (mut editor, mut layout, mut core) = front_end("abc");
    assert!(
        core.bind(&mut editor, &mut layout)
            .replace_and_mark(None, "かな", Some(2..2))
    );
    editor
        .set_access(proseframe::engine::Access::ReadOnly)
        .unwrap();
    assert!(
        !core
            .bind(&mut editor, &mut layout)
            .insert_from_input(None, "仮名")
    );
    assert!(!editor.is_composing());
    assert_eq!(editor.document().block_text(0).as_deref(), Some("abc"));
    assert_eq!(editor.document().undo_group_depth(), 0);
}
