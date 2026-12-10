use crate::view::view_rig::docs::editor_and_layout;

use proseframe::adapter::front_end::ImeEvent;
use proseframe::adapter::front_end::control::Response;
use proseframe::adapter::front_end::editing::{EditState, autoscroll_velocity};
use proseframe::engine::{Access, Command, Editor, Selection};
use proseframe::extension::layout::{Affinity, scroll_to_reveal};
use proseframe::extension::{InputOwner, PointerInput};
use proseframe::model::{BlockType, testing};
use proseframe::view::test_host::TestHost;
use proseframe::view::{MonoShaper, Rect};

const ADVANCE: f32 = 10.0;
const SHAPER: MonoShaper = MonoShaper { advance: ADVANCE };
const LINE: f32 = 20.0;

const AUTOSCROLL_STEP: f32 = 24.0;

fn head(editor: &Editor) -> usize {
    editor.selection().head()
}

#[test]
fn clicking_past_a_wrapped_row_end_gives_upstream_affinity() {
    let (mut editor, mut layout) = editor_and_layout(&["abcdefghijklmno"], 100.0);
    let mut state = EditState::new();

    state
        .click(&mut editor, &mut layout, &SHAPER, (300.0, 5.0), 1, false)
        .unwrap();
    assert_eq!(head(&editor), 11, "position after the tenth character");
    assert_eq!(state.affinity, Affinity::Upstream);
    let caret = state.caret_rect(&editor, &mut layout, &SHAPER);
    assert_eq!((caret.x, caret.y), (10.0 * ADVANCE, 0.0), "end of row 0");

    state
        .click(
            &mut editor,
            &mut layout,
            &SHAPER,
            (0.0, LINE + 5.0),
            1,
            false,
        )
        .unwrap();
    assert_eq!(head(&editor), 11);
    assert_eq!(state.affinity, Affinity::Downstream);
    let caret = state.caret_rect(&editor, &mut layout, &SHAPER);
    assert_eq!((caret.x, caret.y), (0.0, LINE));

    state
        .click(&mut editor, &mut layout, &SHAPER, (32.0, 5.0), 1, false)
        .unwrap();
    assert_eq!(head(&editor), 1 + 3);
    assert_eq!(state.affinity, Affinity::Downstream);
}

#[test]
fn dragging_selects_and_reports_row_rectangles() {
    let (mut editor, mut layout) = editor_and_layout(&["abcdefghijklmno", "second block"], 100.0);
    let mut state = EditState::new();
    state
        .click(&mut editor, &mut layout, &SHAPER, (20.0, 5.0), 1, false)
        .unwrap();
    assert_eq!(head(&editor), 3);
    state
        .drag_to(&mut editor, &mut layout, &SHAPER, 40.0, LINE + 5.0)
        .unwrap();
    let selection = editor.selection();
    assert_eq!(selection.anchor(), 3);
    assert_eq!(selection.head(), 1 + 14);
    let rects = layout.rects_for_range(editor.document(), selection.range(), &SHAPER);
    assert_eq!(
        rects,
        vec![
            Rect::new(20.0, 0.0, 80.0, LINE),
            Rect::new(0.0, LINE, 40.0, LINE),
        ]
    );

    let block1_top = layout.block_top(1);
    state
        .drag_to(&mut editor, &mut layout, &SHAPER, 30.0, block1_top + 5.0)
        .unwrap();
    assert!(editor.selection().head() > 16);
    let rects = layout.rects_for_range(editor.document(), editor.selection().range(), &SHAPER);
    assert_eq!(rects.len(), 3, "two rows of block 0 and one of block 1");

    state
        .drag_to(&mut editor, &mut layout, &SHAPER, 0.0, 0.0)
        .unwrap();
    assert_eq!(editor.selection().anchor(), 3);
    assert_eq!(editor.selection().head(), 1);
}

#[test]
fn double_click_selects_a_word_and_dragging_extends_by_words() {
    let (mut editor, mut layout) = editor_and_layout(&["alpha beta gamma delta"], 400.0);
    let mut state = EditState::new();
    state
        .click(&mut editor, &mut layout, &SHAPER, (20.0, 5.0), 2, false)
        .unwrap();
    assert_eq!(
        editor.selection().range(),
        proseframe::model::Range::new(1, 6)
    );
    state
        .drag_to(&mut editor, &mut layout, &SHAPER, 125.0, 5.0)
        .unwrap();
    assert_eq!(editor.selection().from(), 1);
    assert_eq!(editor.selection().to(), 1 + 16);

    state
        .click(&mut editor, &mut layout, &SHAPER, (20.0, 5.0), 3, false)
        .unwrap();
    assert_eq!(editor.selection().from(), 1);
    assert_eq!(editor.selection().to(), 1 + 22);
}

#[test]
fn vertical_movement_keeps_the_goal_column_across_rows_and_blocks() {
    let (mut editor, mut layout) =
        editor_and_layout(&["abcdefghijklmno", "xy", "0123456789abc"], 100.0);
    let mut state = EditState::new();
    state
        .click(&mut editor, &mut layout, &SHAPER, (80.0, 5.0), 1, false)
        .unwrap();
    assert_eq!(head(&editor), 9);
    assert_eq!(state.goal_x(), None);

    state
        .move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
        .unwrap();
    assert_eq!(head(&editor), 16, "end of the wrapped block");
    assert_eq!(state.goal_x(), Some(80.0));

    state
        .move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
        .unwrap();
    let block1_start = layout.block_start(1);
    assert_eq!(head(&editor), block1_start + 1 + 2);

    state
        .move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
        .unwrap();
    let block2_start = layout.block_start(2);
    assert_eq!(head(&editor), block2_start + 1 + 8, "goal column restored");

    for _ in 0..3 {
        state
            .move_vertical(&mut editor, &mut layout, &SHAPER, -1, false)
            .unwrap();
    }
    assert_eq!(head(&editor), 9);

    editor.execute(Command::InsertText("Z".into())).unwrap();
    layout.sync(editor.document());
    state.reset();
    assert_eq!(state.goal_x(), None);

    state
        .click(&mut editor, &mut layout, &SHAPER, (30.0, 5.0), 1, false)
        .unwrap();
    state
        .move_vertical(&mut editor, &mut layout, &SHAPER, -1, false)
        .unwrap();
    assert_eq!(head(&editor), 1);
    let len = editor.document().len();
    for _ in 0..20 {
        state
            .move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
            .unwrap();
    }
    assert_eq!(head(&editor), len);
}

#[test]
fn adjacent_rows_step_as_the_caret_does_and_row_ranges_are_row_extents() {
    use proseframe::extension::layout::RowRef;
    let (editor, mut layout) =
        editor_and_layout(&["abcdefghijklmno", "xy", "0123456789abc"], 100.0);
    let doc = editor.document();
    let order = [(0, 0), (0, 1), (1, 0), (2, 0), (2, 1)].map(|(block, row)| RowRef { block, row });

    for pair in order.windows(2) {
        assert_eq!(
            layout.adjacent_row(doc, pair[0], false, 80.0, &SHAPER),
            Some(pair[1])
        );
        assert_eq!(
            layout.adjacent_row(doc, pair[1], true, 80.0, &SHAPER),
            Some(pair[0])
        );
    }
    assert_eq!(
        layout.adjacent_row(doc, order[0], true, 80.0, &SHAPER),
        None
    );
    assert_eq!(
        layout.adjacent_row(doc, order[4], false, 80.0, &SHAPER),
        None
    );
    assert_eq!(
        layout.adjacent_row(doc, RowRef { block: 1, row: 1 }, false, 80.0, &SHAPER),
        None,
        "a row that does not exist"
    );

    for row in order {
        let range = layout.row_range(doc, row, &SHAPER);
        let (start, _) = layout.row_extent(doc, range.start, Affinity::Downstream, &SHAPER);
        let extent = layout.row_extent(doc, start, Affinity::Downstream, &SHAPER);
        assert_eq!((range.start, range.end), extent, "{row:?}");
    }
    let first = layout.row_range(doc, order[0], &SHAPER);
    assert_eq!((first.start, first.end), (1, 11), "ten characters a row");
}

#[test]
fn shift_arrows_extend_and_row_edges_stay_on_the_row() {
    let (mut editor, mut layout) = editor_and_layout(&["abcdefghijklmno"], 100.0);
    let mut state = EditState::new();
    state
        .click(&mut editor, &mut layout, &SHAPER, (30.0, 5.0), 1, false)
        .unwrap();
    state
        .move_vertical(&mut editor, &mut layout, &SHAPER, 1, true)
        .unwrap();
    assert_eq!(editor.selection().anchor(), 4);
    assert!(editor.selection().head() > 4);

    state
        .click(&mut editor, &mut layout, &SHAPER, (30.0, 5.0), 1, false)
        .unwrap();
    state
        .move_to_row_edge(&mut editor, &mut layout, &SHAPER, true, false)
        .unwrap();
    assert_eq!(head(&editor), 11);
    assert_eq!(state.affinity, Affinity::Upstream);
    let caret = state.caret_rect(&editor, &mut layout, &SHAPER);
    assert_eq!(caret.y, 0.0, "still drawn on the upper row");

    state
        .move_to_row_edge(&mut editor, &mut layout, &SHAPER, false, false)
        .unwrap();
    assert_eq!(head(&editor), 1);
}

#[test]
fn page_movement_moves_about_a_viewport() {
    let blocks: Vec<String> = (0..40).map(|i| format!("block number {i}")).collect();
    let refs: Vec<&str> = blocks.iter().map(String::as_str).collect();
    let (mut editor, mut layout) = editor_and_layout(&refs, 400.0);
    let mut state = EditState::new();
    state
        .click(&mut editor, &mut layout, &SHAPER, (0.0, 0.0), 1, false)
        .unwrap();
    let before = layout
        .caret_row(editor.document(), head(&editor), state.affinity, &SHAPER)
        .y;
    let viewport = 200.0;
    state
        .move_page(&mut editor, &mut layout, &SHAPER, viewport, true, false)
        .unwrap();
    let after = layout
        .caret_row(editor.document(), head(&editor), state.affinity, &SHAPER)
        .y;
    assert!(
        (after - before - viewport).abs() <= LINE,
        "page down moved {} px for a {viewport} px viewport",
        after - before
    );
    state
        .move_page(&mut editor, &mut layout, &SHAPER, viewport, false, false)
        .unwrap();
    let back = layout
        .caret_row(editor.document(), head(&editor), state.affinity, &SHAPER)
        .y;
    assert!((back - before).abs() <= LINE);
    for _ in 0..10 {
        state
            .move_page(&mut editor, &mut layout, &SHAPER, viewport, false, false)
            .unwrap();
    }
    assert_eq!(head(&editor), 1);
}

#[test]
fn scroll_to_caret_keeps_a_margin_at_both_edges() {
    let below = Rect::new(0.0, 300.0, 0.0, LINE);
    assert_eq!(scroll_to_reveal(0.0, 20.0, 100.0, below, 8.0), 248.0);
    assert_eq!(scroll_to_reveal(248.0, 20.0, 100.0, below, 8.0), 248.0);
    let above = Rect::new(0.0, 40.0, 0.0, LINE);
    assert_eq!(scroll_to_reveal(248.0, 20.0, 100.0, above, 8.0), 52.0);
    assert_eq!(
        scroll_to_reveal(100.0, 20.0, 100.0, Rect::new(0.0, 0.0, 0.0, LINE), 8.0),
        12.0
    );
    assert_eq!(
        scroll_to_reveal(5.0, 0.0, 100.0, Rect::new(0.0, 0.0, 0.0, LINE), 8.0),
        0.0
    );
}

#[test]
fn deleting_to_the_row_edge_works_on_wrapped_rows() {
    let (mut editor, mut layout) = editor_and_layout(&["abcdefghij klmnopqrst", "next"], 110.0);
    let mut edit = EditState::new();
    editor.set_selection(Selection::caret(1 + 15)).unwrap();
    edit.delete_to_row_edge(&mut editor, &mut layout, &SHAPER, false)
        .unwrap();
    assert_eq!(
        editor.document().block_text(0).unwrap(),
        "abcdefghij opqrst"
    );
    assert_eq!(head(&editor), 1 + 11);

    editor.set_time_ms(1_000);
    edit.delete_to_row_edge(&mut editor, &mut layout, &SHAPER, true)
        .unwrap();
    assert_eq!(editor.document().block_text(0).unwrap(), "abcdefghij ");

    editor.execute(Command::Undo).unwrap();
    assert_eq!(
        editor.document().block_text(0).unwrap(),
        "abcdefghij opqrst"
    );
}

#[test]
fn deleting_at_the_row_edge_falls_back_to_a_character() {
    let (mut editor, mut layout) = editor_and_layout(&["one", "two"], 400.0);
    let mut edit = EditState::new();
    editor
        .set_selection(Selection::caret(layout.block_start(1) + 1))
        .unwrap();
    edit.delete_to_row_edge(&mut editor, &mut layout, &SHAPER, false)
        .unwrap();
    assert_eq!(editor.document().block_count(), 1);
    assert_eq!(editor.document().block_text(0).unwrap(), "onetwo");

    editor.set_selection(Selection::caret(7)).unwrap();
    edit.delete_to_row_edge(&mut editor, &mut layout, &SHAPER, true)
        .unwrap();
    assert_eq!(editor.document().block_text(0).unwrap(), "onetwo");
}

#[test]
fn deleting_to_the_row_edge_deletes_a_selection_first() {
    let (mut editor, mut layout) = editor_and_layout(&["hello world"], 400.0);
    let mut edit = EditState::new();
    editor.set_selection(Selection::new(1, 6)).unwrap();
    edit.delete_to_row_edge(&mut editor, &mut layout, &SHAPER, false)
        .unwrap();
    assert_eq!(editor.document().block_text(0).unwrap(), " world");
}

#[test]
fn committing_marked_text_invalidates_the_block_it_changed() {
    let (mut editor, mut layout) = editor_and_layout(&["abc"], 400.0);
    layout.layout_all(editor.document(), &SHAPER);
    editor.set_selection(Selection::caret(4)).unwrap();

    editor.begin_composition().unwrap();
    editor.update_composition("\u{b4}", 1).unwrap();
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    assert_eq!(layout.block_layout(0).unwrap().text, "abc\u{b4}");

    editor.update_composition("é", 1).unwrap();
    let end = editor.end_composition().unwrap();
    assert!(
        end.changes().is_empty(),
        "the commit's own outcome carries no records"
    );
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    assert_eq!(layout.block_layout(0).unwrap().text, "abcé");
    assert_eq!(editor.document().block_text(0).unwrap(), "abcé");
}

fn routing(key: &str) -> proseframe::view::input::Routing {
    let key =
        proseframe::engine::Keystroke::parse_for(key, proseframe::engine::Platform::Mac).unwrap();
    let bound = proseframe::engine::Keymap::defaults(proseframe::engine::Platform::Mac)
        .lookup(&key)
        .is_some();
    proseframe::view::input::route(&key, true, bound)
}

#[test]
fn line_edge_deletion_keys_reach_the_view() {
    assert_eq!(
        routing("cmd-backspace"),
        proseframe::view::input::Routing::DeleteToRowEdge { end: false }
    );
    assert_eq!(
        routing("cmd-delete"),
        proseframe::view::input::Routing::DeleteToRowEdge { end: true }
    );
    assert_eq!(
        routing("ctrl-k"),
        proseframe::view::input::Routing::DeleteToRowEdge { end: true }
    );
    assert_eq!(
        routing("alt-backspace"),
        proseframe::view::input::Routing::Engine
    );
    assert_eq!(
        routing("alt-delete"),
        proseframe::view::input::Routing::Engine
    );
    assert_eq!(
        routing("backspace"),
        proseframe::view::input::Routing::Engine
    );
    assert_eq!(routing("a"), proseframe::view::input::Routing::Unhandled);
    assert_eq!(
        routing("space"),
        proseframe::view::input::Routing::Unhandled
    );
}

#[test]
fn the_document_edge_keys_reach_the_engine() {
    use proseframe::engine::{Keymap, Keystroke, Platform};
    use proseframe::view::input::{Routing, route};
    let routed = |key: &str, platform: Platform| {
        let key = Keystroke::parse_for(key, platform).unwrap();
        let bound = Keymap::defaults(platform).lookup(&key).is_some();
        route(&key, platform == Platform::Mac, bound)
    };
    for key in ["cmd-up", "cmd-down", "cmd-shift-up", "cmd-shift-down"] {
        assert_eq!(routed(key, Platform::Mac), Routing::Engine, "{key}");
    }
    for key in ["ctrl-home", "ctrl-end", "ctrl-shift-home", "ctrl-shift-end"] {
        assert_eq!(routed(key, Platform::Linux), Routing::Engine, "{key}");
        assert_eq!(routed(key, Platform::Windows), Routing::Engine, "{key}");
    }
    assert_eq!(
        routed("home", Platform::Linux),
        Routing::RowEdge {
            end: false,
            extend: false
        }
    );
    assert_eq!(
        routed("shift-end", Platform::Mac),
        Routing::RowEdge {
            end: true,
            extend: true
        }
    );
}

#[test]
fn a_drag_past_the_viewport_edge_scrolls_a_ramped_step_per_frame() {
    assert_eq!(autoscroll_velocity(50.0, 0.0, 100.0, AUTOSCROLL_STEP), 0.0);
    assert_eq!(autoscroll_velocity(0.0, 0.0, 100.0, AUTOSCROLL_STEP), 0.0);
    assert_eq!(autoscroll_velocity(100.0, 0.0, 100.0, AUTOSCROLL_STEP), 0.0);
    assert_eq!(
        autoscroll_velocity(-1.0, 0.0, 100.0, AUTOSCROLL_STEP),
        -AUTOSCROLL_STEP * 0.25
    );
    assert_eq!(
        autoscroll_velocity(101.0, 0.0, 100.0, AUTOSCROLL_STEP),
        AUTOSCROLL_STEP * 0.25
    );
    assert_eq!(
        autoscroll_velocity(140.0, 0.0, 100.0, AUTOSCROLL_STEP),
        AUTOSCROLL_STEP
    );
    assert_eq!(
        autoscroll_velocity(-40.0, 0.0, 100.0, AUTOSCROLL_STEP),
        -AUTOSCROLL_STEP
    );
    assert_eq!(
        autoscroll_velocity(5000.0, 0.0, 100.0, AUTOSCROLL_STEP),
        AUTOSCROLL_STEP * 4.0
    );
    assert_eq!(
        autoscroll_velocity(-5000.0, 0.0, 100.0, AUTOSCROLL_STEP),
        -AUTOSCROLL_STEP * 4.0
    );
}

fn host_over(texts: &[&str]) -> TestHost {
    let mut doc = testing::fresh();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        if !text.is_empty() {
            doc.insert(doc.len(), text).unwrap();
        }
    }
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.draw();
    host
}

#[test]
fn a_drag_anchor_follows_its_text_through_a_peers_edit_merged_mid_drag() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut host = host_over(&["hello world"]);
    let start = host.block_start(0).unwrap();
    host.pointer(PointerInput::down((60.0, 10.0)));
    assert_eq!(host.selection(), (start + 6, start + 6));
    let mut peer = host.editor.document_mut().fork().unwrap();
    peer.insert(1, "ABCDE").unwrap();
    host.merge(&mut peer).unwrap();
    host.draw();
    host.pointer(PointerInput::moved((160.0, 10.0), true));
    host.pointer(PointerInput::up((160.0, 10.0)));
    assert_eq!(host.selection(), (start + 11, start + 16));
}

#[test]
fn a_drag_anchor_follows_its_text_through_an_edit_made_mid_drag() {
    let mut host = host_over(&["hello world"]);
    let start = host.block_start(0).unwrap();
    host.pointer(PointerInput::down((80.0, 10.0)));
    host.pointer(PointerInput::moved((100.0, 10.0), true));
    assert_eq!(host.selection(), (start + 8, start + 10));
    host.editor.document_mut().delete(start..start + 3).unwrap();
    host.editor.resync().unwrap();
    host.draw();
    host.pointer(PointerInput::moved((80.0, 10.0), true));
    assert_eq!(host.selection().0, start + 5);
}

#[test]
fn a_release_selects_the_leaf_that_was_pressed_after_a_peers_edit() {
    use proseframe::model::{Block, builtin};
    if !testing::skip_unless_merge() {
        return;
    }
    let mut doc = testing::fresh();
    doc.insert(1, "ab").unwrap();
    for (kind, text) in [
        (builtin::HORIZONTAL_RULE, None),
        (builtin::PARAGRAPH, Some("cd")),
        (builtin::HORIZONTAL_RULE, None),
        (builtin::PARAGRAPH, Some("ef")),
    ] {
        doc.split_block(doc.len(), Block::new(kind)).unwrap();
        if let Some(text) = text {
            doc.insert(doc.len(), text).unwrap();
        }
    }
    doc.take_changes();
    let mut host = proseframe::view::test_host::TestHost::new(doc);
    host.draw();
    let rule_a = host.editor.document().block(1).unwrap().range.start;
    let rule_b = host.editor.document().block(3).unwrap().range.start;
    let bounds = host.layout.block_bounds(3);
    let press = (bounds.x + 20.0, bounds.y + bounds.height / 2.0);
    host.pointer(PointerInput::down(press));
    assert_eq!(host.editor.selection(), Selection::node(rule_b));
    let mut peer = host.editor.document_mut().fork().unwrap();
    peer.insert(2, &"x".repeat(rule_b - rule_a)).unwrap();
    host.merge(&mut peer).unwrap();
    let b_now = host.editor.document().block(3).unwrap().range.start;
    assert_eq!(host.editor.document().block(1).unwrap().range.start, rule_b);
    host.pointer(PointerInput::up(press));
    assert_eq!(host.editor.selection(), Selection::node(b_now));
}

#[test]
fn a_modified_page_or_row_edge_key_reaches_the_keymap() {
    use proseframe::engine::{Keystroke, Platform};
    use proseframe::view::input::{Routing, route};
    for key in ["alt-pagedown", "cmd-end", "ctrl-pageup", "alt-shift-home"] {
        let key = Keystroke::parse_for(key, Platform::Mac).unwrap();
        assert_eq!(route(&key, true, true), Routing::Engine, "{key:?} bound");
        assert_eq!(
            route(&key, true, false),
            Routing::Unhandled,
            "{key:?} unbound"
        );
    }
    let key = Keystroke::parse_for("shift-pagedown", Platform::Mac).unwrap();
    assert_eq!(
        route(&key, true, false),
        Routing::Page {
            down: true,
            extend: true
        }
    );
}

type KeyCase = (&'static str, usize, bool, &'static str, usize);

#[test]
fn a_key_the_view_handles_itself_works_by_the_visual_row_and_any_other_is_left_alone() {
    let cases: &[KeyCase] = &[
        ("down", 1, true, "hello there", 13),
        ("end", 1, true, "hello there", 12),
        ("home", 6, true, "hello there", 1),
        ("cmd-backspace", 6, true, " there", 1),
        ("escape", 1, false, "hello there", 1),
        ("a", 1, false, "hello there", 1),
    ];
    for (key, from, consumed, text, head) in cases {
        let mut host = host_over(&["hello there", "world"]);
        host.select(*from, *from);
        let delivered = host.key(key);
        assert_eq!(delivered.response.consumed, *consumed, "{key}");
        if !consumed {
            assert_eq!(delivered.response, Response::ignored(), "{key}");
        }
        assert_eq!(
            host.editor.document().block_text(0).as_deref(),
            Some(*text),
            "{key}"
        );
        assert_eq!(host.selection(), (*head, *head), "{key}");
    }
}

fn numbered_host(blocks: usize) -> TestHost {
    let texts: Vec<String> = (0..blocks).map(|i| format!("block {i}")).collect();
    host_over(&texts.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn a_page_key_scrolls_a_viewport_and_takes_the_caret_with_it() {
    let mut host = numbered_host(80);
    host.select(1, 1);
    host.key("pagedown");
    assert_eq!(host.frame_state().scroll_y(), host.size.1);
    assert!(host.selection().1 > host.block_start(1).unwrap());
    host.key("pageup");
    assert_eq!(host.frame_state().scroll_y(), 0.0);
}

#[test]
fn a_move_with_no_press_before_it_selects_nothing() {
    for dragging in [false, true] {
        let mut host = host_over(&["hello there"]);
        host.select(1, 1);
        let moved = host.pointer(PointerInput::moved((75.0, 10.0), dragging));
        assert_eq!(moved.response, Response::ignored(), "dragging: {dragging}");
        assert_eq!(host.selection(), (1, 1), "dragging: {dragging}");
    }
}

#[test]
fn a_selection_drag_past_the_viewport_scrolls_a_step_a_frame_until_the_button_comes_up() {
    let mut host = numbered_host(80);
    let below = (50.0, host.size.1 + 200.0);
    assert!(host.autoscroll().is_none(), "no drag, no step");
    host.pointer(PointerInput::down((50.0, 10.0)));
    assert!(host.autoscroll().is_none(), "a drag inside the viewport");
    host.pointer(PointerInput::moved(below, true));
    let step = host.autoscroll().expect("a step");
    assert!(step.redraw);
    assert!(host.frame_state().scroll_y() > 0.0, "it scrolled");
    host.pointer(PointerInput::up(below));
    assert!(host.autoscroll().is_none(), "the release ends it");
}

#[test]
fn handing_input_to_the_extensions_ends_the_drag_and_cancels_the_composition() {
    let mut host = numbered_host(80);
    host.pointer(PointerInput::down((50.0, 10.0)));
    host.pointer(PointerInput::moved((50.0, host.size.1 + 200.0), true));
    host.select(4, 4);
    assert!(host.ime(ImeEvent::Mark {
        replacing: None,
        text: "´".into(),
        caret: None,
    }));
    assert!(host.editor.is_composing());

    host.set_input_owner(InputOwner::Extensions);
    assert!(!host.editor.is_composing());
    assert!(host.autoscroll().is_none(), "the drag ended");
    assert_eq!(
        host.editor.document().block_text(0).as_deref(),
        Some("block 0"),
        "canceling leaves the marked text out"
    );
}

#[test]
fn taking_input_back_brings_the_caret_on_screen() {
    let mut host = numbered_host(80);
    host.set_input_owner(InputOwner::Extensions);
    let end = host.editor.document().len();
    host.editor.set_selection(Selection::caret(end)).unwrap();
    host.prepare();
    assert_eq!(host.frame_state().scroll_y(), 0.0);
    host.set_input_owner(InputOwner::View);
    host.prepare();
    assert!(host.frame_state().scroll_y() > 0.0);
}

fn read_only_host(texts: &[&str]) -> TestHost {
    let mut host = host_over(texts);
    host.editor.set_access(Access::ReadOnly).unwrap();
    host.draw();
    host
}

#[test]
fn a_read_only_view_selects_navigates_and_copies() {
    let mut host = read_only_host(&["hello world", "second"]);
    let start = host.block_start(0).unwrap();
    host.pointer(PointerInput::down((10.0, 10.0)));
    host.pointer(PointerInput::moved((50.0, 10.0), true));
    host.pointer(PointerInput::up((50.0, 10.0)));
    assert_eq!(host.selection(), (start + 1, start + 5));
    assert_eq!(host.key("cmd-c").clipboard.as_deref(), Some("ello"));

    host.key("down");
    assert!(
        host.selection().1 >= host.block_start(1).unwrap(),
        "down moved"
    );
    host.key("cmd-a");
    let len = host.editor.document().len();
    assert_eq!(host.selection().1, len);
    let prepared = host.prepare();
    assert!(!prepared.decorations.selection.is_empty());
    assert!(prepared.decorations.caret.is_none());

    host.select(start + 1, start + 5);
    for key in ["backspace", "enter", "cmd-x", "cmd-v", "cmd-b"] {
        let delivered = host.key(key);
        assert!(
            !delivered.response.consumed,
            "{key} is left to the platform"
        );
    }
    assert!(!host.type_text("x"));
    assert_eq!(
        host.editor.document().block_text(0).as_deref(),
        Some("hello world")
    );
}
