use crate::engine::common;
use crate::engine::common::editors::{document_of, editor, every_block, type_str};

use common::render::Render;

use proseframe::engine::{
    Command, Direction, Editor, Granularity, Keystroke, MoveUnit, Outcome, Platform, Rejection,
    Selection, SurfaceConfig,
};
use proseframe::model::testing;
use proseframe::model::{Block, BlockType, Expansion, Range};
use proseframe::model::{Mark, builtin};

type TakeIn = fn(&mut Editor, &mut proseframe::model::Document) -> Outcome;

fn taking_in() -> Vec<(&'static str, TakeIn)> {
    let mut paths: Vec<(&str, TakeIn)> = vec![("merge", |ed, peer| ed.merge(peer).unwrap())];
    if testing::skip_unless_saved_changes() {
        paths.push(("saved changes and resync", |ed, peer| {
            let saved = peer.save().unwrap();
            ed.document_mut().merge_saved(&saved).unwrap();
            ed.resync().unwrap()
        }));
    }
    paths
}

#[test]
fn the_selection_stays_on_its_text_when_a_peers_changes_are_taken_in() {
    if !testing::skip_unless_merge() {
        return;
    }
    let rows = [
        (Selection::new(5, 8), Selection::new(9, 12), "big cat fox"),
        (Selection::caret(4), Selection::caret(8), "big catfox dog"),
    ];
    for (path, take_in) in taking_in() {
        for (selected, followed, typed) in rows.clone() {
            let mut ed = editor();
            type_str(&mut ed, "cat dog");
            let mut peer = ed.document_mut().fork().unwrap();
            peer.insert(1, "big ").unwrap();
            ed.set_selection(selected).unwrap();
            let outcome = take_in(&mut ed, &mut peer);
            assert!(outcome.selection_changed(), "{path}");
            assert!(!outcome.changes().is_empty(), "{path}");
            assert_eq!(ed.selection(), followed, "{path}");
            type_str(&mut ed, "fox");
            assert_eq!(ed.document().block_text(0).unwrap(), typed, "{path}");
        }
    }
}

#[test]
fn canceling_a_composition_after_a_peers_change_selects_the_words_it_was_typed_over() {
    if !testing::skip_unless_merge() {
        return;
    }
    for (path, take_in) in taking_in() {
        let mut ed = editor();
        type_str(&mut ed, "cat dog");
        let mut peer = ed.document_mut().fork().unwrap();
        peer.insert(1, "big ").unwrap();
        ed.set_selection(Selection::new(5, 8)).unwrap();
        ed.begin_composition().unwrap();
        ed.update_composition("ka", 2).unwrap();
        take_in(&mut ed, &mut peer);
        assert!(ed.is_composing(), "{path}");
        assert!(ed.cancel_composition().unwrap().is_applied());
        assert_eq!(
            ed.document().block_text(0).unwrap(),
            "big cat dog",
            "{path}"
        );
        assert_eq!(ed.selection(), Selection::new(9, 12), "{path}");
    }
}

fn composing_ni_after_cd() -> Editor {
    let schema = proseframe::model::Schema::builtin();
    let paragraph = Block::new(builtin::PARAGRAPH);
    let doc = document_of(
        schema.clone(),
        &[(paragraph.clone(), "ab"), (paragraph, "cd")],
    );
    let mut ed = Editor::with_document(doc, every_block(&schema));
    ed.set_selection(Selection::caret(6)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("ni", 2).unwrap();
    assert_eq!(ed.composition_range(), Some(Range::new(6, 8)));
    ed
}

type PeerEdit = fn(&mut proseframe::model::Document);

#[test]
fn a_composition_stays_open_through_a_peers_change_beside_it_and_commits_where_it_was_typed() {
    if !testing::skip_unless_merge() {
        return;
    }
    let rows: [(PeerEdit, &str, &str); 5] = [
        (|peer| peer.insert(1, "X").unwrap(), "Xab", "cd"),
        (|peer| peer.insert(4, "Y").unwrap(), "ab", "Ycd"),
        (|peer| peer.delete(Range::new(4, 5)).unwrap(), "ab", "d"),
        (|peer| peer.insert(8, "Z").unwrap(), "ab", "cd|Z"),
        (
            |peer| {
                peer.set_mark(Range::new(4, 6), &Mark::flag(builtin::BOLD), true)
                    .unwrap()
            },
            "ab",
            "cd",
        ),
    ];
    for (edit, first, second) in rows {
        let mut ed = composing_ni_after_cd();
        let mut other = ed.document_mut().fork().unwrap();
        edit(&mut other);
        ed.merge(&mut other).unwrap();
        assert!(ed.is_composing(), "{second:?}");
        let range = ed.composition_range().unwrap();
        assert_eq!(ed.document().text_range(range), "ni", "{second:?}");
        assert!(ed.update_composition("に", 1).unwrap().is_applied());
        assert!(ed.end_composition().unwrap().is_applied());
        let (before, after) = second.split_once('|').unwrap_or((second, ""));
        assert_eq!(ed.document().block_text(0).unwrap(), first);
        assert_eq!(
            ed.document().block_text(1).unwrap(),
            format!("{before}に{after}")
        );
        assert!(ed.execute(Command::Undo).unwrap().is_applied());
        assert_eq!(
            ed.document().block_text(1).unwrap(),
            format!("{before}{after}"),
            "one undo takes back only the composed text"
        );
    }
}

#[test]
fn a_peers_change_to_a_composed_letter_ends_the_composition_with_what_is_there() {
    if !testing::skip_unless_merge() {
        return;
    }
    let rows: [(PeerEdit, &str); 4] = [
        (|peer| peer.delete(Range::new(6, 7)).unwrap(), "cdi"),
        (|peer| peer.insert(7, "Z").unwrap(), "cdnZi"),
        (
            |peer| {
                peer.delete(Range::new(6, 8)).unwrap();
                peer.insert(6, "no").unwrap();
            },
            "cdno",
        ),
        (
            |peer| {
                peer.set_mark(Range::new(7, 8), &Mark::flag(builtin::BOLD), true)
                    .unwrap()
            },
            "cdni",
        ),
    ];
    for (edit, left) in rows {
        let mut ed = composing_ni_after_cd();
        let mut other = ed.document_mut().fork().unwrap();
        edit(&mut other);
        ed.merge(&mut other).unwrap();
        assert!(!ed.is_composing(), "{left:?}");
        assert_eq!(ed.composition_range(), None);
        assert_eq!(ed.document().block_text(1).unwrap(), left);
        assert!(!ed.update_composition("x", 1).unwrap().is_applied());
    }
}

#[test]
fn canceling_a_resumed_composition_keeps_the_typing_it_joined() {
    let mut ed = editor();
    ed.set_time_ms(1_000);
    ed.execute(Command::InsertText("abc".into())).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("x", 1).unwrap();
    ed.update_composition("", 0).unwrap();
    ed.end_composition().unwrap();
    assert!(ed.commit_may_join());
    ed.resume_composition().unwrap();
    ed.update_composition("y", 1).unwrap();
    ed.cancel_composition().unwrap();
    assert_eq!(ed.render(), "abc|");
    assert!(!ed.document().in_undo_group());
    assert_eq!(ed.document().undo_depth(), 1);
    assert!(ed.execute(Command::Undo).unwrap().is_applied());
    assert_eq!(ed.render(), "|");
}

#[test]
fn into_document_mid_composition_commits_the_composition() {
    let mut ed = editor();
    type_str(&mut ed, "abc");
    ed.begin_composition().unwrap();
    ed.update_composition("x", 1).unwrap();
    let mut doc = ed.into_document();
    assert!(!doc.in_undo_group());
    assert_eq!(doc.block_text(0).unwrap(), "abcx");
    assert!(doc.undo().unwrap());
    assert_eq!(doc.block_text(0).unwrap(), "");
}

#[test]
fn outcomes_report_changes_and_scroll() {
    let mut ed = editor();
    let o = ed.execute(Command::InsertText("x".into())).unwrap();
    let Outcome::Applied(a) = o else {
        panic!("applied")
    };
    assert_eq!(a.changes.len(), 1);
    assert!(a.selection_changed);
    assert_eq!(a.scroll_to, Some(2));

    let o = ed
        .execute(Command::ToggleFormat(Mark::flag(builtin::BOLD)))
        .unwrap();
    let Outcome::Applied(a) = o else {
        panic!("applied")
    };
    assert!(
        a.changes.is_empty(),
        "a stored mark toggle changes nothing yet"
    );
    assert!(!a.selection_changed);
    assert_eq!(ed.stored_marks().map(|m| m.len()), Some(1));
    assert!(ed.active_marks().contains(&Mark::flag(builtin::BOLD)));

    let o = ed.execute(Command::Undo).unwrap();
    assert!(o.document_changed());
    let o = ed.execute(Command::Undo).unwrap();
    assert!(
        !o.document_changed(),
        "nothing left to undo is not an error"
    );
}

#[test]
fn rejections_do_not_change_anything() {
    let mut ed = Editor::with_document(
        testing::fresh(),
        SurfaceConfig::rich_text_for(Platform::Mac)
            .blocks([builtin::PARAGRAPH, builtin::HEADING])
            .formatting(false),
    );
    type_str(&mut ed, "abc");
    let before = ed.document().spans();
    assert_eq!(
        ed.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD)))
            .unwrap(),
        Outcome::Rejected(Rejection::FormattingDisabled)
    );
    assert_eq!(
        ed.execute(Command::SetBlockType(Block::from(&BlockType::CodeBlock)))
            .unwrap(),
        Outcome::Rejected(Rejection::BlockTypeNotAllowed(Block::from(
            &BlockType::CodeBlock
        )))
    );
    assert_eq!(
        ed.execute(Command::SetBlockType(Block::from(&BlockType::Heading {
            level: 9
        })))
        .unwrap(),
        Outcome::Rejected(Rejection::BlockTypeNotAllowed(Block::from(
            &BlockType::Heading { level: 9 }
        )))
    );
    assert_eq!(ed.document().spans(), before);
    assert_eq!(ed.document().undo_depth(), 1, "only the typing burst");
}

#[test]
fn the_arrows_step_over_a_crlf_whole() {
    let mut ed = editor();
    ed.document_mut().insert(1, "a\r\nb").unwrap();
    ed.resync().unwrap();
    let key = |ed: &mut Editor, k: &str| {
        ed.handle_key(&Keystroke::parse_for(k, Platform::Mac).unwrap())
            .unwrap();
    };
    ed.set_selection(Selection::caret(4)).unwrap();
    key(&mut ed, "left");
    assert_eq!(
        ed.selection(),
        Selection::caret(2),
        "Left from after the pair"
    );
    key(&mut ed, "right");
    assert_eq!(ed.selection(), Selection::caret(4), "Right from before it");
    key(&mut ed, "shift-left");
    assert_eq!(ed.selection(), Selection::new(4, 2), "Shift-Left");
    ed.set_selection(Selection::caret(4)).unwrap();
    key(&mut ed, "backspace");
    assert_eq!(ed.document().block_text(0).unwrap(), "ab");
}

#[test]
fn the_document_edge_keys_go_to_the_documents_ends() {
    for (platform, start, end, by_block) in [
        (Platform::Mac, "cmd-up", "cmd-shift-down", "alt-up"),
        (Platform::Linux, "ctrl-home", "ctrl-shift-end", "ctrl-up"),
        (Platform::Windows, "ctrl-home", "ctrl-shift-end", "ctrl-up"),
    ] {
        let mut ed =
            Editor::with_document(testing::fresh(), SurfaceConfig::rich_text_for(platform));
        type_str(&mut ed, "first paragraph");
        ed.execute(Command::SplitBlock).unwrap();
        type_str(&mut ed, "second");
        ed.execute(Command::SplitBlock).unwrap();
        type_str(&mut ed, "third paragraph");
        let len = ed.document().len();
        let key = |ed: &mut Editor, k: &str| {
            ed.handle_key(&Keystroke::parse_for(k, platform).unwrap())
                .unwrap();
        };
        ed.set_selection(Selection::caret(len - 4)).unwrap();
        key(&mut ed, by_block);
        assert_eq!(
            ed.selection(),
            Selection::caret(len - 15),
            "{platform:?} {by_block}: the start of the paragraph"
        );
        key(&mut ed, start);
        assert_eq!(ed.selection(), Selection::caret(1), "{platform:?} {start}");
        key(&mut ed, end);
        assert_eq!(ed.selection(), Selection::new(1, len), "{platform:?} {end}");
    }
}

#[test]
fn a_refused_command_leaves_a_cell_selection_as_it_was() {
    let mut ed = editor();
    ed.execute(Command::InsertTable {
        rows: 2,
        cols: 2,
        header_row: false,
    })
    .unwrap();
    let cells: Vec<usize> = ed
        .document()
        .blocks()
        .filter(|b| b.block.cell_table().is_some())
        .map(|b| b.text_range().start)
        .collect();
    assert_eq!(cells.len(), 4);
    for (&at, text) in cells.iter().zip(["a", "b", "c", "d"]).rev() {
        ed.execute(Command::MoveTo {
            pos: at,
            extend: false,
        })
        .unwrap();
        type_str(&mut ed, text);
    }
    let cells: Vec<usize> = ed
        .document()
        .blocks()
        .filter(|b| b.block.cell_table().is_some())
        .map(|b| b.text_range().start)
        .collect();
    ed.execute(Command::SelectCells {
        anchor: cells[0],
        head: cells[3],
    })
    .unwrap();
    let before = ed.selection();
    assert!(matches!(before, Selection::Cells(_)), "{before:?}");
    for cmd in [
        Command::TransformCase(proseframe::engine::Case::Upper),
        Command::Lift,
        Command::JoinUp,
        Command::ExitCode,
        Command::SetLink {
            href: String::new(),
        },
        Command::ToggleLink {
            href: String::new(),
        },
    ] {
        let out = ed.execute(cmd.clone()).unwrap();
        assert!(matches!(out, Outcome::Rejected(_)), "{cmd:?}: {out:?}");
        assert_eq!(ed.selection(), before, "{cmd:?}");
    }
}

#[test]
fn unbound_keys_and_printable_keys() {
    let mut ed = editor();
    let o = ed.handle_key(&Keystroke::parse("cmd-v").unwrap()).unwrap();
    assert!(matches!(o, Outcome::Rejected(Rejection::Unbound(_))));
    ed.handle_key(&Keystroke::parse("shift-A").unwrap())
        .unwrap();
    ed.handle_key(&Keystroke::parse("space").unwrap()).unwrap();
    ed.handle_key(&Keystroke::parse("ß").unwrap()).unwrap();
    assert_eq!(ed.render(), "A ß|");
    let o = ed
        .handle_key(&Keystroke::parse("f5").unwrap_or(Keystroke::key("f5")))
        .unwrap();
    assert!(matches!(o, Outcome::Rejected(Rejection::Unbound(_))));
}

#[test]
fn keymap_is_replaceable() {
    let mut ed = editor();
    let mut keymap = proseframe::engine::Keymap::empty(Platform::Mac);
    keymap.bind_str("mod-k", Command::DeleteBackward(Granularity::Word));
    ed.config_mut().keymap = keymap;
    type_str(&mut ed, "one two");
    ed.handle_key(&Keystroke::parse("cmd-k").unwrap()).unwrap();
    assert_eq!(ed.render(), "one |");
    let o = ed.handle_key(&Keystroke::parse("cmd-b").unwrap()).unwrap();
    assert!(matches!(o, Outcome::Rejected(Rejection::Unbound(_))));
}

#[test]
fn resync_after_direct_document_edits() {
    let mut ed = editor();
    type_str(&mut ed, "hello");
    ed.execute(Command::MoveTo {
        pos: 6,
        extend: false,
    })
    .unwrap();
    ed.document_mut().delete(2..6).unwrap();
    let o = ed.resync().unwrap();
    assert!(o.selection_changed());
    assert_eq!(ed.selection(), Selection::caret(2));
    assert_eq!(ed.render(), "h|");
}

#[test]
#[ignore = "run in a child process by typing_over_a_select_all_of_a_lone_empty_cell_replaces_the_table"]
fn typing_over_a_select_all_of_a_lone_empty_cell_body() {
    for (cmd, text) in [
        (Command::InsertText("a".into()), "a"),
        (Command::InsertLineBreak, "\n"),
    ] {
        let mut ed = editor();
        ed.execute(Command::InsertTable {
            rows: 1,
            cols: 1,
            header_row: false,
        })
        .unwrap();
        assert_eq!(ed.document().len(), 1, "one empty cell");
        ed.execute(Command::SelectAll).unwrap();
        assert!(ed.execute(cmd).unwrap().is_applied());
        assert!(ed.document().tables().is_empty());
        assert_eq!(ed.document().block_count(), 1);
        assert_eq!(ed.document().block_text(0).unwrap(), text);
        assert!(ed.document().validate().is_empty());
    }
}

#[test]
fn typing_over_a_select_all_of_a_lone_empty_cell_replaces_the_table() {
    common::isolated::run_ignored_test(
        module_path!(),
        "typing_over_a_select_all_of_a_lone_empty_cell_body",
    )
    .unwrap();
}

#[test]
fn undo_restores_the_selection_recorded_before_and_after() {
    let mut ed = editor();
    type_str(&mut ed, "hello world");
    ed.execute(Command::SelectUnit {
        pos: 3,
        unit: proseframe::engine::TextUnit::Word,
    })
    .unwrap();
    assert_eq!(ed.render(), "⟨hello⟩ world");
    ed.execute(Command::InsertText("bye".into())).unwrap();
    assert_eq!(ed.render(), "bye| world");
    ed.execute(Command::MoveBy {
        unit: MoveUnit::Word,
        direction: Direction::Forward,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::Undo).unwrap();
    assert_eq!(
        ed.render(),
        "⟨hello⟩ world",
        "undo reselects the replaced word"
    );
    ed.execute(Command::Redo).unwrap();
    assert_eq!(
        ed.render(),
        "bye world|",
        "redo puts the caret back where it stood when Undo was pressed"
    );
}

#[test]
fn editor_from_document_uses_its_recorded_selection() {
    let mut ed = editor();
    type_str(&mut ed, "abc");
    ed.execute(Command::MoveTo {
        pos: 2,
        extend: false,
    })
    .unwrap();
    let doc = ed.into_document();
    let ed2 = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    assert_eq!(ed2.selection(), Selection::caret(2));
}

#[test]
fn copy_produces_text_html_and_a_fragment() {
    let mut ed = editor();
    type_str(&mut ed, "plain bold tail");
    ed.execute(Command::MoveTo {
        pos: 7,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: 11,
        extend: true,
    })
    .unwrap();
    ed.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD)))
        .unwrap();
    ed.execute(Command::SelectAll).unwrap();
    let outcome = ed.execute(Command::Copy).unwrap();
    let payload = outcome.clipboard().expect("copy produces a payload");
    assert_eq!(payload.text, "plain bold tail");
    let html = payload.html.as_deref().expect("copy produces HTML");
    assert_eq!(
        html,
        "<p data-proseframe=\"\">plain <strong>bold</strong> tail</p>"
    );
    assert!(payload.fragment.is_some());
}

#[test]
fn pasting_html_from_another_application_keeps_its_structure() {
    let mut ed = editor();
    let payload = proseframe::engine::ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some(
            "<h2>Heading</h2><p>Some <b>bold</b> and <a href=\"https://a.test/\">a link</a>.</p>\
             <ul><li>one</li><li>two<ul><li>nested</li></ul></li></ul>"
                .to_owned(),
        ),
    };
    ed.execute(Command::Paste(payload)).unwrap();
    assert_eq!(
        ed.render(),
        "## Heading\n\
         Some **bold** and [a link](https://a.test/).\n\
         - one\n\
         - two\n  - nested|"
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().block_count(), 1);
}

#[test]
fn copy_and_paste_round_trip_through_html_only() {
    let mut ed = editor();
    type_str(&mut ed, "first");
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::SetBlockType(Block::from(&BlockType::bullet(0))))
        .unwrap();
    type_str(&mut ed, "item");
    ed.execute(Command::SelectAll).unwrap();
    let payload = ed
        .execute(Command::Copy)
        .unwrap()
        .clipboard()
        .cloned()
        .expect("payload");

    let mut other = editor();
    other
        .execute(Command::Paste(proseframe::engine::ClipboardPayload {
            text: payload.text.clone(),
            fragment: None,
            html: payload.html.clone(),
        }))
        .unwrap();
    assert_eq!(other.render(), "first\n- item|");
    let mut plain = editor();
    plain
        .execute(Command::Paste(proseframe::engine::ClipboardPayload::plain(
            payload.text.clone(),
        )))
        .unwrap();
    assert_eq!(plain.render(), "first\n• item|");
}

#[test]
fn typing_at_the_start_of_a_new_block_does_not_inherit_the_block_before() {
    let mut ed = editor();
    type_str(&mut ed, "abc");
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD)))
        .unwrap();
    ed.execute(Command::MoveTo {
        pos: 4,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::MoveTo {
        pos: 4,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: 5,
        extend: false,
    })
    .unwrap();
    assert_eq!(ed.stored_marks(), None);
    assert!(ed.active_marks().is_empty());
    type_str(&mut ed, "x");
    assert_eq!(ed.render(), "**abc**\nx|");
    assert!(ed.document().marks_at(5).is_empty());
}

#[test]
fn a_mark_that_does_not_expand_still_reaches_the_second_character_typed() {
    let mut doc = testing::fresh();
    for name in [
        builtin::BOLD,
        builtin::ITALIC,
        builtin::UNDERLINE,
        builtin::STRIKETHROUGH,
        builtin::CODE,
        builtin::LINK,
    ] {
        doc.configure_expansion(name, Expansion::None);
    }
    doc.insert(1, "bold then plain").unwrap();
    doc.set_mark(Range::new(1, 5), &Mark::flag(builtin::BOLD), true)
        .unwrap();
    doc.take_changes();
    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));

    ed.execute(Command::MoveTo {
        pos: 1,
        extend: false,
    })
    .unwrap();
    assert_eq!(ed.stored_marks(), None);
    assert_eq!(ed.active_marks(), [Mark::flag(builtin::BOLD)].into());

    type_str(&mut ed, "xy");
    assert_eq!(ed.render(), "**xy|bold** then plain");
    for pos in [1, 2] {
        assert!(
            ed.document()
                .marks_at(pos)
                .contains(&Mark::flag(builtin::BOLD)),
            "character {pos} is bold"
        );
    }
}
