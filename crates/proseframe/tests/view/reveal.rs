use crate::view::view_rig::PADDING;
use crate::view::view_rig::SHAPER;
use crate::view::view_rig::docs::{layout_for, numbered};
use proseframe::adapter::front_end::reveal::{Reveal, Scroll, union_rect};
use proseframe::engine::{Editor, Selection, SurfaceConfig};
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{Range, testing};
use proseframe::view::Rect;

const HEIGHT: f32 = 100.0;
const MAX_SCROLL: f32 = 10_000.0;

fn fixture() -> (Editor, DocumentLayout) {
    let doc = numbered(50);
    let mut layout = layout_for(&doc, 400.0);
    layout.layout_all(&doc, &SHAPER);
    let editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    (editor, layout)
}

fn apply(
    reveal: &mut Reveal,
    editor: &Editor,
    layout: &mut DocumentLayout,
    caret: Option<Rect>,
    scroll_y: f32,
) -> (f32, bool) {
    let scroll = Scroll {
        y: scroll_y,
        max: MAX_SCROLL,
        padding: PADDING,
        height: HEIGHT,
    };
    let r = reveal.apply(editor, layout, &SHAPER, caret, scroll);
    (r.scroll_y, r.relayout)
}

#[test]
fn nothing_pending_leaves_the_scroll_alone() {
    let (editor, mut layout) = fixture();
    let mut reveal = Reveal::new();
    assert!(!reveal.wants_caret());
    let caret = Some(Rect::new(0.0, 900.0, 0.0, 20.0));
    assert_eq!(
        apply(&mut reveal, &editor, &mut layout, caret, 40.0),
        (40.0, false)
    );
}

#[test]
fn a_caret_below_the_viewport_scrolls_to_it_with_the_margin() {
    let (editor, mut layout) = fixture();
    let mut reveal = Reveal::new();
    reveal.caret();
    assert!(reveal.wants_caret());
    let (scroll_y, relayout) = apply(
        &mut reveal,
        &editor,
        &mut layout,
        Some(Rect::new(0.0, 300.0, 0.0, 20.0)),
        0.0,
    );
    assert_eq!(scroll_y, 244.0);
    assert!(relayout, "the blocks it scrolled to may not be measured");
    assert!(!reveal.wants_caret());
    assert_eq!(
        apply(
            &mut reveal,
            &editor,
            &mut layout,
            Some(Rect::new(0.0, 900.0, 0.0, 20.0)),
            scroll_y
        ),
        (244.0, false)
    );
}

#[test]
fn a_range_an_extension_asked_for_beats_the_caret() {
    let (editor, mut layout) = fixture();
    let mut reveal = Reveal::new();
    reveal.caret();
    let start = editor.document().block(20).unwrap().range.start + 1;
    reveal.range(Range::new(start, start + 5));
    let caret = Some(Rect::new(0.0, 0.0, 0.0, 20.0));
    let (scroll_y, relayout) = apply(&mut reveal, &editor, &mut layout, caret, 0.0);
    assert!(relayout);
    assert!(
        scroll_y > 500.0,
        "the range's rows, not the caret at the top: {scroll_y}"
    );
    assert!(!reveal.wants_caret());
    assert_eq!(
        apply(&mut reveal, &editor, &mut layout, caret, scroll_y),
        (scroll_y, false)
    );
}

#[test]
fn clearing_drops_everything_pending() {
    let (editor, mut layout) = fixture();
    let mut reveal = Reveal::new();
    reveal.caret();
    reveal.range(Range::new(2, 4));
    reveal.clear();
    assert!(!reveal.wants_caret());
    let caret = Some(Rect::new(0.0, 900.0, 0.0, 20.0));
    assert_eq!(
        apply(&mut reveal, &editor, &mut layout, caret, 7.0),
        (7.0, false)
    );
}

#[test]
fn only_a_move_that_changed_cell_asks_for_the_cell() {
    let (mut editor, _) = fixture();
    let mut reveal = Reveal::new();
    reveal.note_selection(&editor);
    editor.set_selection(Selection::caret(3)).unwrap();
    reveal.note_selection(&editor);
    assert!(
        !reveal.wants_caret(),
        "noting a selection is not a caret ask"
    );
}

#[test]
fn a_union_of_rows_is_the_rectangle_a_range_reveals() {
    assert_eq!(union_rect(std::iter::empty()), None);
    let rows = [
        Rect::new(10.0, 100.0, 50.0, 20.0),
        Rect::new(0.0, 120.0, 30.0, 20.0),
    ];
    assert_eq!(union_rect(rows), Some(Rect::new(0.0, 100.0, 60.0, 40.0)));
}

#[test]
fn a_caret_far_into_estimated_blocks_is_on_screen_after_one_frame() {
    use proseframe::view::test_host::TestHost;
    let long = "Alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi \
                omicron pi rho sigma tau upsilon phi";
    let mut doc = testing::fresh();
    for i in 0..150 {
        if i > 0 {
            let paragraph = proseframe::model::Block::new(proseframe::model::builtin::PARAGRAPH);
            doc.split_block(doc.len(), paragraph).unwrap();
        }
        doc.insert(doc.len(), &format!("Speaker {i}: {long}"))
            .unwrap();
    }
    let mut host = TestHost::new(testing::without_history(&mut doc));
    host.prepare();
    host.key("cmd-down");
    let prepared = host.prepare();
    let end = host.editor.document().len();
    assert_eq!(host.selection(), (end, end));
    let last = prepared.blocks.iter().find(|(i, _, _)| *i == 149);
    let (_, (_, y), layout) = last.expect("the last block is laid out");
    let viewport = prepared.frame.viewport;
    assert!(
        viewport.y <= *y && y + layout.height <= viewport.bottom(),
        "the last block {y} in {viewport:?}"
    );
}
