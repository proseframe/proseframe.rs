use std::cell::RefCell;
use std::rc::Rc;

use proseframe::adapter::front_end::shaper::{LineMetrics, ShapeRequest, ShapedMarker, ShapedText};
use proseframe::extension::layout::BlockLayout;
use proseframe::extension::shaper::{GlyphDetail, Shaper};
use proseframe::model::{BlockType, Document, testing};
use proseframe::view::fit::Sizing;
use proseframe::view::test_host::TestHost;
use proseframe::view::theme::{Color, Theme};
use proseframe::view::{MonoLine, MonoShaper};

const PADDING: f32 = 40.0;
const ROW: f32 = 20.0;
const HINT: &str = "Add a note";

#[derive(Clone, Default)]
struct Recording {
    shaped: Rc<RefCell<Vec<(String, Color)>>>,
}

impl Shaper for Recording {
    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        self.shaped
            .borrow_mut()
            .push((request.text.to_owned(), request.ink));
        MonoShaper { advance: 10.0 }.shape(request)
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> ShapedMarker {
        MonoShaper { advance: 10.0 }.shape_label(text, family, font_size, color)
    }

    fn line_metrics(&self, font_size: f32, bold: bool, mono: bool) -> LineMetrics {
        MonoShaper { advance: 10.0 }.line_metrics(font_size, bold, mono)
    }

    fn glyph_detail(&self) -> GlyphDetail {
        MonoShaper { advance: 10.0 }.glyph_detail()
    }
}

fn empty() -> Document {
    let mut doc = testing::fresh();
    doc.take_changes();
    doc
}

fn host() -> (TestHost, Recording) {
    let shaper = Recording::default();
    let mut host = TestHost::with(empty(), TestHost::typography(), shaper.clone());
    host.layout.set_empty_hint(Some(HINT.to_owned()));
    (host, shaper)
}

fn painted_chars(layout: &BlockLayout) -> usize {
    layout
        .paint
        .iter()
        .filter_map(|line| line.line.downcast::<MonoLine>())
        .map(|line| line.glyphs.len())
        .sum()
}

fn first_block(host: &TestHost) -> Rc<BlockLayout> {
    host.layout.block_layout(0).expect("laid out").clone()
}

#[test]
fn an_empty_document_paints_the_hint_in_the_empty_hint_ink_and_nothing_else_sees_it() {
    let (mut host, shaper) = host();
    host.draw();
    assert!(host.layout.shows_empty_hint());
    let block = first_block(&host);
    assert_eq!(painted_chars(&block), HINT.len());
    assert!(
        shaper
            .shaped
            .borrow()
            .contains(&(HINT.to_owned(), Theme::light().empty_hint)),
        "{:?}",
        shaper.shaped.borrow()
    );
    assert_eq!(block.text, "");
    assert_eq!(block.char_count, 0);
    assert_eq!(host.editor.document().len(), 1);
    let runs = proseframe::adapter::front_end::a11y::text_runs(&host.prepare().blocks);
    assert!(runs.iter().all(|run| run.value.is_empty()), "{runs:?}");
    host.key("cmd-a");
    assert_eq!(host.key("cmd-c").clipboard.unwrap_or_default(), "");
}

#[test]
fn the_caret_sits_at_the_start_of_the_hint() {
    let (mut host, _) = host();
    let prepared = host.prepare();
    let caret = prepared.decorations.caret.expect("a caret");
    let width = host.layout.typography().caret.width;
    assert_eq!(caret.x, -width / 2.0);
    assert_eq!(caret.y, 0.0);
    assert_eq!(caret.height, ROW);
    let shaper = MonoShaper { advance: 10.0 };
    let pos = host
        .layout
        .position_for_point(host.editor.document(), 55.0, 5.0, &shaper);
    assert_eq!(pos, 1);
}

#[test]
fn the_hint_is_measured_one_line_and_more_when_it_wraps_in_both_modes() {
    let (mut host, _) = host();
    host.set_sizing(Sizing::fit_content());
    assert_eq!(host.measure(500.0).height, PADDING + ROW + PADDING);
    host.layout.set_empty_hint(Some(
        "a hint long enough to wrap onto a second row".to_owned(),
    ));
    assert_eq!(host.measure(300.0).height, PADDING + 2.0 * ROW + PADDING);
    assert_eq!(painted_chars(&first_block(&host)), 44);
    let (mut filling, _) = host_with_long_hint();
    filling.size = (300.0, 600.0);
    filling.prepare();
    assert_eq!(
        filling.layout.block_height(0),
        2.0 * ROW + filling.layout.typography().block_gap
    );
}

fn host_with_long_hint() -> (TestHost, Recording) {
    let (mut host, shaper) = host();
    host.layout.set_empty_hint(Some(
        "a hint long enough to wrap onto a second row".to_owned(),
    ));
    (host, shaper)
}

#[test]
fn typing_hides_the_hint_and_emptying_the_document_brings_it_back() {
    let (mut host, _) = host();
    host.draw();
    assert!(host.type_text("x"));
    host.draw();
    assert!(!host.layout.shows_empty_hint());
    assert_eq!(painted_chars(&first_block(&host)), 1);
    host.key("backspace");
    host.draw();
    assert!(host.layout.shows_empty_hint());
    assert_eq!(painted_chars(&first_block(&host)), HINT.len());
}

#[test]
fn a_second_block_hides_the_hint_even_when_the_first_is_not_named_by_the_change() {
    let (mut host, _) = host();
    host.draw();
    host.key("enter");
    host.draw();
    assert_eq!(host.editor.document().block_count(), 2);
    assert!(!host.layout.shows_empty_hint());
    assert_eq!(painted_chars(&first_block(&host)), 0);
    host.key("backspace");
    host.draw();
    assert_eq!(host.editor.document().block_count(), 1);
    assert!(host.layout.shows_empty_hint());
    host.editor
        .document_mut()
        .split_block(1, BlockType::Paragraph)
        .unwrap();
    host.draw();
    assert!(!host.layout.shows_empty_hint());
}

#[test]
fn only_an_empty_paragraph_outside_any_container_shows_the_hint() {
    for kind in [BlockType::heading(1).unwrap(), BlockType::Blockquote] {
        let mut doc = testing::fresh();
        doc.set_block_type(0, kind.clone()).unwrap();
        doc.take_changes();
        let mut host = TestHost::new(doc);
        host.layout.set_empty_hint(Some(HINT.to_owned()));
        host.draw();
        assert!(!host.layout.shows_empty_hint(), "{kind:?}");
    }
    let mut host = TestHost::new(empty());
    host.draw();
    assert!(!host.layout.shows_empty_hint());
    host.layout.set_empty_hint(Some(String::new()));
    host.draw();
    assert!(!host.layout.shows_empty_hint());
}

#[test]
fn a_new_hint_or_a_new_theme_lays_it_out_again_and_none_takes_it_away() {
    let (mut host, shaper) = host();
    host.draw();
    host.layout.set_empty_hint(Some("Reply".to_owned()));
    host.draw();
    assert_eq!(painted_chars(&first_block(&host)), "Reply".len());
    host.set_theme(Theme::dark());
    host.draw();
    assert_eq!(
        shaper.shaped.borrow().last(),
        Some(&("Reply".to_owned(), Theme::dark().empty_hint))
    );
    host.layout.set_empty_hint(None);
    host.draw();
    assert!(!host.layout.shows_empty_hint());
    assert_eq!(painted_chars(&first_block(&host)), 0);
    assert_eq!(host.layout.empty_hint(), None);
}
