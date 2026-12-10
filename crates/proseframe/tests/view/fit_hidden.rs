use crate::view::view_rig::docs::{document, paragraphs};
use std::cell::Cell;
use std::rc::Rc;

use proseframe::engine::hidden::{HiddenRange, HiddenText, Placeholder};
use proseframe::model::{BlockType, Contents, Document, ListKind, Range};
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::test_host::TestHost;

const PADDING: f32 = 40.0;
const ROW: f32 = 20.0;
const GAP: f32 = 10.0;
const HINT: &str = "Add a note";

fn fitted(doc: Document, fit: FitContent) -> TestHost {
    let mut host = TestHost::new(doc);
    host.size = (500.0, 10_000.0);
    host.set_sizing(Sizing::FitContent(fit));
    host
}

struct Words {
    word: &'static str,
    on: Rc<Cell<bool>>,
}

impl HiddenText for Words {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        if !self.on.get() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for block in doc.blocks() {
            let text = doc.block_text(block.index).unwrap_or_default();
            let start = block.text_range().start;
            for (byte, _) in text.match_indices(self.word) {
                let at = start + text[..byte].chars().count();
                out.push(HiddenRange::omitted(Range::new(
                    at,
                    at + self.word.chars().count(),
                )));
            }
        }
        out
    }
}

struct Blocks {
    texts: Vec<&'static str>,
    on: Rc<Cell<bool>>,
    band: Option<Placeholder>,
}

impl HiddenText for Blocks {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        if !self.on.get() {
            return Vec::new();
        }
        let ranges: Vec<Range> = doc
            .blocks()
            .filter(|block| {
                let text = doc.block_text(block.index).unwrap_or_default();
                self.texts.contains(&text.as_str())
            })
            .map(|block| block.range)
            .collect();
        let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
            return Vec::new();
        };
        let mut range = HiddenRange::folded(Range::new(first.start, last.end));
        if let Some(band) = &self.band {
            range = range.with_placeholder(band.clone());
        }
        vec![range]
    }
}

fn hide_and_show(host: &mut TestHost, on: &Rc<Cell<bool>>, shown: f32, hidden: f32) {
    let first = host.prepare().fitted.unwrap();
    assert_eq!(first.content_height, shown, "nothing hidden yet");
    assert_eq!(host.take_height_change(), Some(shown));

    for (state, height) in [(true, hidden), (false, shown), (true, hidden)] {
        on.set(state);
        host.editor.rehide();
        assert_eq!(
            host.measure(500.0).content_height,
            height,
            "measured, hidden {state}"
        );
        assert_eq!(
            host.take_height_change(),
            None,
            "a measurement is not a frame"
        );
        let fitted = host.prepare().fitted.unwrap();
        assert_eq!(fitted.content_height, height, "drawn, hidden {state}");
        assert_eq!(fitted.height, height);
        assert_eq!(
            host.take_height_change(),
            Some(height),
            "told, hidden {state}"
        );
        host.prepare();
        assert_eq!(host.take_height_change(), None, "told once, hidden {state}");
    }
}

#[test]
fn an_omitted_range_takes_its_rows_out_of_the_fitted_height_and_gives_them_back() {
    let text = "one two three four five six seven eight nine ten eleven twelve";
    let mut host = fitted(paragraphs(&[text, "after"]), FitContent::new());
    let on = Rc::new(Cell::new(false));
    host.editor.set_hidden_text(
        "words",
        Rc::new(Words {
            word: " seven eight nine ten eleven",
            on: on.clone(),
        }),
    );
    let shown = PADDING + 2.0 * ROW + GAP + ROW + PADDING;
    hide_and_show(&mut host, &on, shown, shown - ROW);
    assert_eq!(host.layout.block_layout(0).unwrap().rows(), 1);
}

#[test]
fn a_block_hidden_whole_takes_its_row_and_one_gap_out_and_gives_them_back() {
    let on = Rc::new(Cell::new(false));
    let mut host = fitted(paragraphs(&["one", "two", "three"]), FitContent::new());
    host.editor.set_hidden_text(
        "blocks",
        Rc::new(Blocks {
            texts: vec!["two"],
            on: on.clone(),
            band: None,
        }),
    );
    let shown = PADDING + 3.0 * ROW + 2.0 * GAP + PADDING;
    hide_and_show(&mut host, &on, shown, shown - ROW - GAP);
}

#[test]
fn a_view_never_drawn_is_measured_with_its_hidden_text() {
    let mut host = fitted(paragraphs(&["one", "two", "three"]), FitContent::new());
    host.editor.set_hidden_text(
        "blocks",
        Rc::new(Blocks {
            texts: vec!["two"],
            on: Rc::new(Cell::new(true)),
            band: None,
        }),
    );
    let measured = host.measure(500.0);
    assert_eq!(measured.content_height, PADDING + 2.0 * ROW + GAP + PADDING);
    assert_eq!(host.frame_state().stats().frame, 0, "nothing was drawn");
    assert_eq!(host.prepare().fitted.unwrap(), measured);
}

#[test]
fn a_last_block_hidden_whole_leaves_the_gap_after_the_last_visible_one_out() {
    let doc = document(&[
        (BlockType::Paragraph, "one"),
        (
            BlockType::ListItem {
                kind: ListKind::Bullet,
                depth: 0,
            },
            "item",
        ),
    ]);
    let on = Rc::new(Cell::new(false));
    let mut host = fitted(doc, FitContent::new());
    host.editor.set_hidden_text(
        "blocks",
        Rc::new(Blocks {
            texts: vec!["item"],
            on: on.clone(),
            band: None,
        }),
    );
    let shown = PADDING + ROW + GAP + ROW + PADDING;
    hide_and_show(&mut host, &on, shown, PADDING + ROW + PADDING);

    let doc = document(&[
        (
            BlockType::ListItem {
                kind: ListKind::Bullet,
                depth: 0,
            },
            "item",
        ),
        (BlockType::Paragraph, "two"),
    ]);
    let on = Rc::new(Cell::new(true));
    let mut host = fitted(doc, FitContent::new());
    host.editor.set_hidden_text(
        "blocks",
        Rc::new(Blocks {
            texts: vec!["two"],
            on: on.clone(),
            band: None,
        }),
    );
    let fitted = host.prepare().fitted.unwrap();
    assert_eq!(fitted.content_height, PADDING + ROW + PADDING);
}

struct Fixed(Vec<HiddenRange>);

impl HiddenText for Fixed {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        self.0.clone()
    }
}

#[test]
fn a_last_table_hidden_whole_leaves_the_gap_after_the_last_visible_block_out() {
    let mut doc = document(&[(
        BlockType::ListItem {
            kind: ListKind::Bullet,
            depth: 0,
        },
        "item",
    )]);
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    doc.take_changes();
    let first_cell = doc
        .table(&id)
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .first_block()
        .unwrap();
    let from = doc.block(first_cell).unwrap().range.start;
    let end = doc.len();
    let mut host = fitted(doc, FitContent::new());
    let shown = host.prepare().fitted.unwrap().content_height;
    assert!(shown > PADDING + ROW + PADDING);
    host.editor.set_hidden_text(
        "table",
        Rc::new(Fixed(vec![HiddenRange::folded(Range::new(from, end))])),
    );
    let fitted = host.prepare().fitted.unwrap();
    assert!(host.layout.tables()[0].hidden);
    assert_eq!(fitted.content_height, PADDING + ROW + PADDING);
    assert_eq!(host.measure(500.0), fitted);
}

#[test]
fn a_band_held_for_hidden_blocks_counts_in_the_fitted_height() {
    let band = 30.0;
    let on = Rc::new(Cell::new(false));
    let mut host = fitted(
        paragraphs(&["one", "two", "three", "four"]),
        FitContent::new(),
    );
    host.editor.set_hidden_text(
        "blocks",
        Rc::new(Blocks {
            texts: vec!["three", "four"],
            on: on.clone(),
            band: Some(Placeholder::block(band, "2 paragraphs")),
        }),
    );
    let shown = PADDING + 4.0 * ROW + 3.0 * GAP + PADDING;
    let hidden = PADDING + 2.0 * ROW + 2.0 * GAP + band + PADDING;
    hide_and_show(&mut host, &on, shown, hidden);
    let prepared = host.prepare();
    let held = prepared
        .placeholders
        .iter()
        .find(|p| p.band)
        .expect("the band");
    assert_eq!(held.rect.height, band);
    assert_eq!(
        prepared.fitted.unwrap().content_height,
        PADDING + held.rect.bottom() + PADDING,
        "the fitted height ends where the band does"
    );
}

#[test]
fn a_document_whose_text_is_all_hidden_shows_no_hint_and_takes_only_its_padding() {
    let on = Rc::new(Cell::new(true));
    let mut host = fitted(paragraphs(&["um"]), FitContent::new().min_height(100.0));
    host.layout.set_empty_hint(Some(HINT.to_owned()));
    host.editor.set_hidden_text(
        "words",
        Rc::new(Words {
            word: "um",
            on: on.clone(),
        }),
    );
    let fitted = host.prepare().fitted.unwrap();
    assert!(!host.layout.shows_empty_hint());
    assert_eq!(fitted.content_height, PADDING + PADDING);
    assert_eq!(fitted.height, 100.0);
    assert_eq!(host.measure(500.0), fitted);

    on.set(false);
    host.editor.rehide();
    let fitted = host.prepare().fitted.unwrap();
    assert!(!host.layout.shows_empty_hint());
    assert_eq!(fitted.content_height, PADDING + ROW + PADDING);

    on.set(true);
    host.editor.rehide();
    host.prepare();
    let end = host.editor.document().len();
    host.select(1, end);
    host.key("backspace");
    assert_eq!(host.editor.document().block_text(0).unwrap_or_default(), "");
    let fitted = host.prepare().fitted.unwrap();
    assert!(host.layout.shows_empty_hint());
    assert_eq!(fitted.content_height, PADDING + ROW + PADDING);
}

#[test]
fn an_empty_document_hidden_whole_shows_no_hint_and_is_not_laid_out_again_every_frame() {
    let on = Rc::new(Cell::new(true));
    let mut host = fitted(paragraphs(&[""]), FitContent::new());
    host.layout.set_empty_hint(Some(HINT.to_owned()));
    host.editor.set_hidden_text(
        "blocks",
        Rc::new(Blocks {
            texts: vec![""],
            on: on.clone(),
            band: None,
        }),
    );
    let fitted = host.prepare().fitted.unwrap();
    assert!(host.layout.block_layout(0).unwrap().hiding.whole);
    assert!(!host.layout.shows_empty_hint());
    assert_eq!(fitted.content_height, PADDING + PADDING);
    let performed = host.layout.layouts_performed();
    for _ in 0..3 {
        host.prepare();
    }
    assert_eq!(
        host.layout.layouts_performed(),
        performed,
        "settled: nothing is laid out again"
    );
    assert_eq!(host.take_height_change(), Some(PADDING + PADDING));
    assert_eq!(host.take_height_change(), None);

    on.set(false);
    host.editor.rehide();
    let fitted = host.prepare().fitted.unwrap();
    assert!(host.layout.shows_empty_hint());
    assert_eq!(fitted.content_height, PADDING + ROW + PADDING);
    assert_eq!(host.take_height_change(), Some(PADDING + ROW + PADDING));
}

#[test]
fn the_host_scroller_is_given_the_caret_where_it_is_drawn_past_a_hidden_block() {
    let on = Rc::new(Cell::new(true));
    let mut host = fitted(paragraphs(&["one", "hidden", "three"]), FitContent::new());
    host.editor.set_hidden_text(
        "blocks",
        Rc::new(Blocks {
            texts: vec!["hidden"],
            on,
            band: None,
        }),
    );
    host.prepare();
    host.select(2, 2);
    host.key("down");
    let caret = host.selection().0;
    let third = host.block_start(2).unwrap();
    assert!(
        (third..=third + 6).contains(&caret),
        "the caret stepped over the hidden block into \"three\": {caret}"
    );
    let prepared = host.prepare();
    let rect = prepared.host_reveal.expect("the caret moved");
    let margin = host.layout.typography().caret.reveal_margin;
    assert_eq!(rect.y, PADDING + ROW + GAP - margin);
    assert_eq!(rect.height, ROW + 2.0 * margin);
    let drawn = prepared.decorations.caret.expect("a caret");
    assert_eq!(rect.y, PADDING + drawn.y - margin);
}

#[test]
fn the_host_scroller_is_given_the_caret_where_it_is_drawn_past_hidden_words() {
    let on = Rc::new(Cell::new(true));
    let mut host = fitted(paragraphs(&["aaa um bbb"]), FitContent::new());
    host.editor
        .set_hidden_text("words", Rc::new(Words { word: "um ", on }));
    host.prepare();
    host.select(5, 5);
    host.prepare();
    host.key("right");
    let caret = host.selection().0;
    assert!(caret > 7, "past the hidden words: {caret}");
    let prepared = host.prepare();
    let rect = prepared.host_reveal.expect("the caret moved");
    let visible_before = caret - 1 - 3;
    let shaper = proseframe::view::MonoShaper { advance: 10.0 };
    let at = host
        .layout
        .bounds_for_position(host.editor.document(), caret, &shaper);
    assert_eq!(at.x, visible_before as f32 * 10.0);
    assert_eq!(rect.x, PADDING + at.x);
    assert_eq!(
        rect.y,
        PADDING - host.layout.typography().caret.reveal_margin
    );
}
