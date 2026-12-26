use crate::view::view_rig::docs::paragraphs;
use proseframe::document::Feature;
use proseframe::engine::{Command, Keystroke};
use proseframe::extension::{Extension, Handled, Host};
use proseframe::model::{BlockType, Range};
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::test_host::TestHost;

const PADDING: f32 = 40.0;
const ROW: f32 = 20.0;
const GAP: f32 = 10.0;

fn fitted(texts: &[&str], width: f32, fit: FitContent) -> TestHost {
    let mut host = TestHost::new(paragraphs(texts));
    host.size = (width, 10_000.0);
    host.set_sizing(Sizing::FitContent(fit));
    host
}

fn last_row_bottom(host: &mut TestHost) -> f32 {
    let end = host.editor.document().len();
    let shaper = proseframe::view::MonoShaper { advance: 10.0 };
    host.layout
        .bounds_for_position(host.editor.document(), end, &shaper)
        .bottom()
}

#[test]
fn the_height_is_the_laid_out_lines_exactly_at_two_widths() {
    let wrapped = "one two three four five six seven eight nine ten eleven twelve";
    let cases: [(&[&str], f32, f32); 6] = [
        (&["a short line"], 500.0, 1.0 * ROW),
        (&["a short line"], 250.0, 1.0 * ROW),
        (&[wrapped], 500.0, 2.0 * ROW),
        (&[wrapped], 250.0, 4.0 * ROW),
        (&[""], 500.0, 1.0 * ROW),
        (&[""], 250.0, 1.0 * ROW),
    ];
    for (paragraphs, width, lines) in cases {
        let mut host = fitted(paragraphs, width, FitContent::new());
        let prepared = host.prepare();
        let fitted = prepared.fitted.expect("a fitted view answers its height");
        assert_eq!(
            fitted.height,
            PADDING + lines + PADDING,
            "{paragraphs:?} at {width}"
        );
        assert_eq!(fitted.content_height, fitted.height);
        assert!(!fitted.scrolls());
        assert_eq!(prepared.viewport.height, fitted.height);
        assert_eq!(host.frame_state().max_scroll(), 0.0);
        assert_eq!(
            fitted.height,
            PADDING + last_row_bottom(&mut host) + PADDING
        );
        assert_eq!(host.layout.measured_count(), host.layout.block_count());
    }
}

#[test]
fn several_blocks_count_the_gaps_between_them_and_not_the_one_after_the_last() {
    let mut host = fitted(&["one", "two", "three"], 500.0, FitContent::new());
    let fitted = host.prepare().fitted.unwrap();
    assert_eq!(fitted.height, PADDING + 3.0 * ROW + 2.0 * GAP + PADDING);
    assert_eq!(
        fitted.height,
        PADDING + last_row_bottom(&mut host) + PADDING
    );
}

#[test]
fn typing_that_wraps_adds_one_line_and_tells_the_host_once_and_deleting_takes_it_back() {
    let mut host = fitted(&["0123456789abcdef"], 250.0, FitContent::new());
    host.prepare();
    assert_eq!(
        host.take_height_change(),
        Some(PADDING + ROW + PADDING),
        "the first height"
    );
    assert_eq!(host.take_height_change(), None, "told once");

    let end = host.editor.document().len();
    host.select(end, end);
    assert!(host.type_text("g"));
    host.prepare();
    assert_eq!(
        host.take_height_change(),
        None,
        "a character that wraps nothing"
    );
    assert!(host.type_text(" h"));
    let fitted = host.prepare().fitted.unwrap();
    assert_eq!(fitted.height, PADDING + 2.0 * ROW + PADDING);
    assert_eq!(host.take_height_change(), Some(fitted.height));
    host.prepare();
    assert_eq!(host.take_height_change(), None, "once per change");

    host.key("backspace");
    host.key("backspace");
    let fitted = host.prepare().fitted.unwrap();
    assert_eq!(fitted.height, PADDING + ROW + PADDING);
    assert_eq!(host.take_height_change(), Some(fitted.height));
    assert_eq!(host.take_document_changes(), 4);
}

#[test]
fn a_width_change_rewraps_and_changes_the_height_in_the_same_frame() {
    let text = "one two three four five six seven eight nine ten eleven twelve";
    let mut host = fitted(&[text], 500.0, FitContent::new());
    assert_eq!(
        host.prepare().fitted.unwrap().height,
        PADDING + 2.0 * ROW + PADDING
    );
    host.take_height_change();
    host.size.0 = 250.0;
    let prepared = host.prepare();
    let narrow = PADDING + 4.0 * ROW + PADDING;
    assert_eq!(prepared.fitted.unwrap().height, narrow);
    assert_eq!(prepared.viewport.height, narrow);
    assert_eq!(prepared.blocks[0].2.rows(), 4);
    assert_eq!(host.take_height_change(), Some(narrow));
}

#[test]
fn at_the_maximum_the_height_stops_and_the_content_scrolls_with_the_caret_in_view() {
    let max = PADDING + 3.0 * ROW + PADDING;
    let mut host = fitted(&["line"], 500.0, FitContent::new().max_height(max));
    host.prepare();
    let end = host.editor.document().len();
    host.select(end, end);
    for _ in 0..6 {
        host.key("enter");
        assert!(host.type_text("line"));
        let prepared = host.prepare();
        let fitted = prepared.fitted.unwrap();
        assert!(fitted.height <= max);
        let caret = prepared.decorations.caret.expect("a caret");
        let top = prepared.frame.viewport.y;
        assert!(caret.y >= top, "{caret:?} above {top}");
        assert!(
            caret.bottom() <= top + prepared.viewport.height,
            "{caret:?} below {}",
            top + prepared.viewport.height
        );
    }
    let prepared = host.prepare();
    let fitted = prepared.fitted.unwrap();
    assert_eq!(fitted.height, max);
    assert!(fitted.scrolls());
    assert_eq!(
        fitted.content_height,
        PADDING + 7.0 * ROW + 6.0 * GAP + PADDING
    );
    assert_eq!(host.frame_state().max_scroll(), fitted.content_height - max);
    assert!(host.frame_state().scroll_y() > 0.0);
    assert_eq!(host.take_height_change(), Some(max));
    host.key("enter");
    assert!(host.type_text("more"));
    host.prepare();
    assert_eq!(host.take_height_change(), None);
}

#[test]
fn an_offset_set_before_the_first_frame_scrolls_only_a_view_at_its_maximum() {
    let texts = ["one two three four five six seven eight nine ten eleven twelve"; 20];
    for (max, scroll) in [(None, 0.0), (Some(300.0), 150.0)] {
        let fit = match max {
            Some(max) => FitContent::new().max_height(max),
            None => FitContent::new(),
        };
        let mut host = fitted(&texts, 250.0, fit);
        host.frame_state_mut().set_scroll_y(150.0);
        host.prepare();
        assert_eq!(host.frame_state().scroll_y(), scroll, "{max:?}");
    }
}

#[test]
fn the_minimum_holds_an_empty_note_open_and_wins_over_the_maximum() {
    let mut host = fitted(&[""], 500.0, FitContent::new().min_height(150.0));
    assert_eq!(host.prepare().fitted.unwrap().height, 150.0);
    assert_eq!(host.frame_state().max_scroll(), 0.0);
    let both = FitContent::new().min_height(150.0).max_height(120.0);
    assert_eq!(both.clamp(100.0), 150.0);
    assert_eq!(both.clamp(400.0), 150.0);
}

#[test]
fn the_host_can_ask_for_the_height_without_drawing() {
    let text = "one two three four five six seven eight nine ten eleven twelve";
    let mut host = fitted(&[text, "two"], 500.0, FitContent::new());
    host.editor
        .set_access(proseframe::engine::Access::ReadOnly)
        .unwrap();
    let at_500 = host.measure(500.0);
    assert_eq!(at_500.height, PADDING + 2.0 * ROW + GAP + ROW + PADDING);
    let at_250 = host.measure(250.0);
    assert_eq!(at_250.height, PADDING + 4.0 * ROW + GAP + ROW + PADDING);
    assert_eq!(host.frame_state().stats().frame, 0, "nothing was drawn");
    assert_eq!(
        host.take_height_change(),
        None,
        "a measurement is not a frame"
    );
    assert_eq!(host.prepare().fitted.unwrap(), at_500);
    let mut filling = TestHost::new(paragraphs(&[text]));
    assert_eq!(filling.measure(250.0).height, PADDING + 4.0 * ROW + PADDING);
}

#[test]
fn a_long_document_is_measured_whole_and_exactly() {
    let paragraphs: Vec<String> = (0..300).map(|i| format!("paragraph {i}")).collect();
    let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
    let mut host = fitted(&refs, 500.0, FitContent::new().max_height(400.0));
    let prepared = host.prepare();
    assert_eq!(host.layout.measured_count(), 300);
    assert_eq!(
        prepared.fitted.unwrap().content_height,
        PADDING + 300.0 * ROW + 299.0 * GAP + PADDING
    );
    assert_eq!(prepared.fitted.unwrap().height, 400.0);
}

#[test]
fn the_host_scroller_is_told_what_to_bring_into_view() {
    let mut host = fitted(&["one", "two", "three"], 500.0, FitContent::new());
    host.prepare();
    let second = host.block_start(1).unwrap();
    host.select(second + 2, second + 2);
    host.key("right");
    let prepared = host.prepare();
    let margin = host.layout.typography().caret.reveal_margin;
    let rect = prepared.host_reveal.expect("the caret moved");
    let row_top = PADDING + ROW + GAP;
    assert_eq!(rect.y, row_top - margin);
    assert_eq!(rect.height, ROW + 2.0 * margin);
    assert_eq!(rect.x, PADDING + 3.0 * 10.0);
    assert_eq!(host.prepare().host_reveal, None);
    let mut filling = TestHost::new(paragraphs(&["one"]));
    filling.prepare();
    filling.select(2, 2);
    filling.key("right");
    let prepared = filling.prepare();
    assert_eq!(prepared.host_reveal, None);
    assert_eq!(prepared.fitted, None);
    assert_eq!(filling.take_height_change(), None);
}

struct RevealStart;

impl Extension for RevealStart {
    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        if key == &Keystroke::parse("cmd-8").unwrap() {
            host.reveal_range(Range::new(1, 4));
            Handled::Consumed
        } else {
            Handled::Pass
        }
    }
}

#[test]
fn a_range_an_extension_reveals_reaches_the_host_scroller_too() {
    let mut host = fitted(&["one", "two"], 500.0, FitContent::new());
    host.add_feature(Feature::new("probe").extension(move || RevealStart))
        .unwrap();
    host.prepare();
    host.key("cmd-8");
    let rect = host.prepare().host_reveal.expect("the range");
    let margin = host.layout.typography().caret.reveal_margin;
    let shaper = proseframe::view::MonoShaper { advance: 10.0 };
    let glyphs =
        host.layout
            .glyph_rects_for_range(host.editor.document(), Range::new(1, 4), &shaper);
    let glyph = glyphs[0].rect;
    assert_eq!(rect.y, PADDING + glyph.y - margin);
    assert_eq!(rect.height, glyph.height + 2.0 * margin);
    assert_eq!(rect.x, PADDING);
    assert_eq!(rect.width, 30.0);
}

#[test]
fn a_command_the_host_runs_is_revealed_like_typing() {
    let mut host = fitted(&["one"], 500.0, FitContent::new());
    host.prepare();
    let end = host.editor.document().len();
    host.editor
        .set_selection(proseframe::engine::Selection::caret(end))
        .unwrap();
    host.key("enter");
    host.editor
        .execute(Command::InsertText("two".into()))
        .unwrap();
    let rect = host.prepare().host_reveal.expect("the caret after enter");
    assert!(rect.y > PADDING);
}

#[test]
fn the_last_block_leaves_no_gap_after_itself_whatever_its_kind() {
    use proseframe::model::ListKind;
    let mut doc = paragraphs(&["one"]);
    doc.split_block(
        doc.len(),
        BlockType::ListItem {
            kind: ListKind::Bullet,
            depth: 0,
        },
    )
    .unwrap();
    doc.insert(doc.len(), "item").unwrap();
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.set_sizing(Sizing::fit_content());
    let fitted = host.prepare().fitted.unwrap();
    assert_eq!(fitted.height, PADDING + ROW + GAP + ROW + PADDING);
    assert_eq!(
        fitted.height,
        PADDING + last_row_bottom(&mut host) + PADDING
    );

    let mut doc = paragraphs(&["one"]);
    doc.split_block(doc.len(), BlockType::CodeBlock).unwrap();
    doc.insert(doc.len(), "code").unwrap();
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.set_sizing(Sizing::fit_content());
    let fitted = host.prepare().fitted.unwrap();
    let panel = host.layout.typography().code_block_padding;
    assert_eq!(
        fitted.height,
        PADDING + ROW + GAP + panel + ROW + panel + PADDING
    );
}
