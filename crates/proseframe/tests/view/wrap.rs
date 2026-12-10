use std::cell::RefCell;
use std::rc::Rc;

use crate::view::alignment::{ALIGNMENTS, text};
use crate::view::proptest_config as props;
use crate::view::view_rig::docs::document;
use crate::view::view_rig::{SHAPER, typography};

use proptest::prelude::*;
use proseframe::adapter::front_end::shaper::{LineMetrics, ShapeRequest, ShapedMarker, ShapedText};
use proseframe::extension::MeasureText;
use proseframe::extension::layout::{BlockLayout, DocumentLayout};
use proseframe::extension::node::{Insets, NodeInfo, NodeView};
use proseframe::extension::shaper::{GlyphDetail, Shaper};
use proseframe::model::{Alignment, BlockType, Document, builtin};
use proseframe::view::MonoShaper;
use proseframe::view::theme::Color;
use proseframe::view::typography::{TextWrap, Typography};

const SLACK: f32 = 0.01;
const SHAPES_PER_PASS: usize = 3;
const BALANCE_SHAPES_PER_LINE: usize = SHAPES_PER_PASS * (1 + 12);
const PRETTY_SHAPES_PER_LINE: usize = SHAPES_PER_PASS * 2 + PRETTY_ROWS;
const PRETTY_ROWS: usize = 4;

pub(super) struct Hang(pub(super) f32);

impl NodeView for Hang {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::ZERO.with_hanging(self.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Setup {
    pub(super) width: f32,
    pub(super) first_line: f32,
    pub(super) hang: f32,
    pub(super) alignment: Alignment,
}

pub(super) fn setup(alignments: usize) -> impl Strategy<Value = Setup> {
    (
        40.0f32..400.0,
        prop_oneof![Just(0.0f32), 0.0f32..60.0],
        prop_oneof![2 => Just(0.0f32), 1 => 0.0f32..60.0],
        0..alignments,
    )
        .prop_map(|(width, first_line, hang, which)| Setup {
            width,
            first_line,
            hang,
            alignment: ALIGNMENTS[which],
        })
}

pub(super) fn blocks(texts: &[String], levels: &[u8], alignment: Alignment) -> Document {
    let kinds: Vec<(BlockType, &str)> = texts
        .iter()
        .zip(levels.iter().cycle())
        .map(|(text, &level)| {
            let kind = if level == 0 {
                BlockType::Paragraph
            } else {
                BlockType::heading(level).unwrap()
            };
            (kind, text.as_str())
        })
        .collect();
    let mut doc = document(&kinds);
    for block in 0..doc.block_count() {
        let info = doc.block(block).unwrap().block;
        doc.set_block_type(block, info.with_attr(builtin::ALIGN, alignment))
            .unwrap();
    }
    doc
}

fn wrapping(wrap: TextWrap, first_line: f32) -> Typography {
    let mut t = typography();
    t.body_wrap = wrap;
    t.heading_wrap = [wrap; 6];
    t.balance_row_limit = usize::MAX;
    t.first_line_indent = first_line;
    t.indent_openings = true;
    t.justify_stretch_limit = f32::INFINITY;
    t
}

pub(super) fn laid_with(
    doc: &Document,
    setup: Setup,
    typography: Typography,
    shaper: &dyn Shaper,
) -> DocumentLayout {
    let mut layout = DocumentLayout::new(typography);
    layout.set_width(setup.width);
    if setup.hang > 0.0 {
        layout.set_node_view(builtin::PARAGRAPH, Rc::new(Hang(setup.hang)));
        layout.set_node_view(builtin::HEADING, Rc::new(Hang(setup.hang)));
    }
    layout.sync(doc);
    layout.layout_all(doc, shaper);
    layout
}

fn laid(doc: &Document, setup: Setup, typography: Typography) -> DocumentLayout {
    laid_with(doc, setup, typography, &SHAPER)
}

struct Row {
    left: f32,
    ink: f32,
    full: f32,
    room: f32,
    text: String,
}

fn row_left(laid: &BlockLayout, row: usize) -> f32 {
    if row == 0 {
        laid.first_line_indent
    } else {
        laid.hanging_indent
    }
}

fn lines_of(laid: &BlockLayout) -> Vec<Vec<Row>> {
    let chars: Vec<char> = laid.text.chars().collect();
    let mut lines = vec![Vec::new()];
    for (k, f) in laid.fragments.iter().enumerate() {
        let row: String = chars[f.char_range.clone()].iter().collect();
        let end = row
            .chars()
            .enumerate()
            .filter(|(_, c)| !c.is_whitespace())
            .last()
            .map_or(0, |(i, _)| i + 1);
        lines.last_mut().unwrap().push(Row {
            left: f.xs[0],
            ink: f.xs[end] - f.xs[0],
            full: f.xs[f.xs.len() - 1] - f.xs[0],
            room: laid.text_width - row_left(laid, k),
            text: row,
        });
        if f.hard_break {
            lines.push(Vec::new());
        }
    }
    lines
}

fn breaks_inside_words(laid: &BlockLayout) -> usize {
    let chars: Vec<char> = laid.text.chars().collect();
    let rows = laid.fragments.len();
    laid.fragments
        .iter()
        .take(rows.saturating_sub(1))
        .filter(|f| {
            let end = f.char_range.end;
            !f.hard_break && end > 0 && !chars[end - 1].is_whitespace()
        })
        .count()
}

fn counts(lines: &[Vec<Row>]) -> Vec<usize> {
    lines.iter().map(Vec::len).collect()
}

fn fits(laid: &BlockLayout, row: &Row) -> bool {
    row.left + row.ink <= laid.text_width + SLACK || row.text.trim().chars().count() <= 1
}

fn widest_gap(rows: &[Row]) -> f32 {
    let line: String = rows.iter().map(|row| row.text.as_str()).collect();
    let word = line
        .split_whitespace()
        .map(|w| w.chars().count())
        .max()
        .unwrap_or(0);
    (word + 2) as f32 * SHAPER.advance
}

fn two_row_move_reaches(rows: &[Row], least: f32) -> bool {
    let n = rows.len();
    if n < 2 || !rows[n - 2].text.ends_with(' ') {
        return false;
    }
    let (before, last) = (&rows[n - 2], &rows[n - 1]);
    let emptiest = widest_gap(&rows[n - 2..]);
    let words: Vec<&str> = before.text.split_whitespace().collect();
    let width = |text: &str| text.chars().count() as f32 * SHAPER.advance;
    (1..words.len()).any(|moved| {
        let kept = width(&words[..words.len() - moved].join(" "));
        let down = width(&words[words.len() - moved..].join(" "))
            + SHAPER.advance
            + width(last.text.trim());
        down >= least && down <= last.room && before.room - kept <= emptiest
    })
}

fn plain(alignment: Alignment) -> bool {
    !matches!(alignment, Alignment::Justify | Alignment::JustifyAll)
}

fn greedy_rows_at(doc: &Document, block: usize, setup: Setup, text_width: f32) -> (usize, usize) {
    let narrower = Setup {
        width: text_width,
        ..setup
    };
    let layout = laid(doc, narrower, wrapping(TextWrap::Auto, setup.first_line));
    let flat = layout.block_layout(block).unwrap();
    (flat.fragments.len(), breaks_inside_words(flat))
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn a_balanced_block_keeps_greedy_s_rows_per_line_fits_its_column_and_splits_no_word_greedy_kept_whole(
        texts in prop::collection::vec(text(), 1..4),
        levels in prop::collection::vec(0u8..4, 1..4),
        setup in setup(5),
    ) {
        let doc = blocks(&texts, &levels, setup.alignment);
        let balanced = laid(&doc, setup, wrapping(TextWrap::Balance, setup.first_line));
        let greedy = laid(&doc, setup, wrapping(TextWrap::Auto, setup.first_line));
        for block in 0..doc.block_count() {
            let (laid, flat) = (balanced.block_layout(block).unwrap(), greedy.block_layout(block).unwrap());
            let lines = lines_of(laid);
            prop_assert_eq!(counts(&lines), counts(&lines_of(flat)), "block {}", block);
            prop_assert!(
                breaks_inside_words(laid) <= breaks_inside_words(flat),
                "block {}: balance breaks {} rows inside a word, greedy {}: {:?}",
                block, breaks_inside_words(laid), breaks_inside_words(flat), lines.iter().flatten().map(|r| r.text.clone()).collect::<Vec<_>>()
            );
            for (k, row) in lines.iter().flatten().enumerate() {
                prop_assert!(fits(laid, row), "block {} row {} is {} past {}", block, k, row.left + row.ink, laid.text_width);
            }
        }
    }

    #[test]
    fn no_narrower_column_keeps_a_balanced_line_s_row_count_without_breaking_inside_more_words(
        texts in prop::collection::vec("[a-z]{1,12}( [a-z]{1,12}){0,16}", 1..3),
        levels in prop::collection::vec(0u8..4, 1..3),
        setup in setup(3),
    ) {
        let doc = blocks(&texts, &levels, setup.alignment);
        let balanced = laid(&doc, setup, wrapping(TextWrap::Balance, setup.first_line));
        for block in 0..doc.block_count() {
            let laid = balanced.block_layout(block).unwrap();
            let rows = laid.fragments.len();
            let needed = lines_of(laid)
                .iter()
                .flatten()
                .enumerate()
                .map(|(k, row)| row.full + row_left(laid, k))
                .fold(0.0f32, f32::max);
            let narrower = needed - 1.0;
            let indents = laid.first_line_indent.max(laid.hanging_indent);
            if rows < 2
                || 2.0 * indents > narrower
                || needed > laid.text_width + SLACK
            {
                continue;
            }
            let (at, inside) = greedy_rows_at(&doc, block, setup, narrower);
            prop_assert!(
                at > rows || inside > breaks_inside_words(laid),
                "block {}: {} rows at {} as at {}, breaking {} inside words",
                block, at, narrower, needed, inside
            );
        }
    }

    #[test]
    fn a_pretty_line_keeps_its_rows_and_lengthens_a_short_last_row_as_far_as_moving_words_down_allows(
        texts in prop::collection::vec(text(), 1..4),
        levels in prop::collection::vec(0u8..4, 1..4),
        setup in setup(5),
        last_row in 0.05f32..0.6,
    ) {
        let doc = blocks(&texts, &levels, setup.alignment);
        let mut t = wrapping(TextWrap::Pretty, setup.first_line);
        t.pretty_last_row = last_row;
        let pretty = laid(&doc, setup, t);
        let greedy = laid(&doc, setup, wrapping(TextWrap::Auto, setup.first_line));
        for block in 0..doc.block_count() {
            let (laid, flat) = (pretty.block_layout(block).unwrap(), greedy.block_layout(block).unwrap());
            let (lines, flat_lines) = (lines_of(laid), lines_of(flat));
            prop_assert_eq!(counts(&lines), counts(&flat_lines), "block {}: pretty never adds a row", block);
            for (line, (rows, flat_rows)) in lines.iter().zip(&flat_lines).enumerate() {
                let n = rows.len();
                let emptiest = widest_gap(flat_rows);
                for (k, (row, flat_row)) in rows.iter().zip(flat_rows).enumerate() {
                    prop_assert!(fits(laid, row), "block {} line {} row {} overflows", block, line, k);
                    if k + PRETTY_ROWS < n {
                        prop_assert_eq!(&row.text, &flat_row.text, "block {} line {} row {} is not among the last rows", block, line, k);
                    }
                    if k + 1 < n && plain(setup.alignment) {
                        prop_assert!(row.room - row.ink <= emptiest + SLACK, "block {} line {} row {} is left emptier than greedy leaves a row", block, line, k);
                    }
                }
                let least = last_row * (laid.text_width - laid.hanging_indent);
                let short = flat_rows.last().is_some_and(|row| row.ink < least);
                let (last, had) = (rows[n - 1].ink, flat_rows[n - 1].ink);
                prop_assert!(last >= had - SLACK, "block {} line {} ends shorter than greedy's", block, line);
                if short && plain(setup.alignment) && two_row_move_reaches(flat_rows, least) {
                    prop_assert!(last >= least - SLACK, "block {} line {} still ends on {:?}", block, line, rows[n - 1].text);
                }
                if short && plain(setup.alignment) && two_row_move_reaches(flat_rows, 0.0) {
                    prop_assert!(last > had + SLACK, "block {} line {} could take a word and still ends on {:?}", block, line, rows[n - 1].text);
                }
            }
        }
    }

    #[test]
    fn a_balanced_or_pretty_block_shapes_within_its_bound_of_passes_per_line(
        text in text(),
        level in 0u8..4,
        setup in setup(1),
        pretty in any::<bool>(),
    ) {
        let doc = blocks(std::slice::from_ref(&text), &[level], Alignment::Start);
        let (wrap, bound) = if pretty {
            (TextWrap::Pretty, PRETTY_SHAPES_PER_LINE)
        } else {
            (TextWrap::Balance, BALANCE_SHAPES_PER_LINE)
        };
        let shaper = Counting::default();
        laid_with(&doc, setup, wrapping(wrap, setup.first_line), &shaper);
        let lines = text.split('\n').count();
        let shaped = shaper.texts.borrow().len();
        prop_assert!(shaped <= lines * bound, "{} shapings for {} lines", shaped, lines);
    }
}

#[derive(Clone, Default)]
pub(super) struct Counting {
    pub(super) texts: Rc<RefCell<Vec<String>>>,
}

impl Shaper for Counting {
    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        self.texts.borrow_mut().push(request.text.to_owned());
        SHAPER.shape(request)
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> ShapedMarker {
        SHAPER.shape_label(text, family, font_size, color)
    }

    fn line_metrics(&self, font_size: f32, bold: bool, mono: bool) -> LineMetrics {
        SHAPER.line_metrics(font_size, bold, mono)
    }

    fn glyph_detail(&self) -> GlyphDetail {
        MonoShaper::glyph_detail(&SHAPER)
    }
}

#[test]
fn a_heading_balances_into_even_rows_and_stays_centered_in_the_full_column() {
    let text = "The ferry left before the tide turned at Kerrera".to_owned();
    let doc = blocks(&[text], &[1], Alignment::Center);
    let setup = Setup {
        width: 400.0,
        first_line: 0.0,
        hang: 0.0,
        alignment: Alignment::Center,
    };
    let balanced = laid(&doc, setup, wrapping(TextWrap::Balance, 0.0));
    let greedy = laid(&doc, setup, wrapping(TextWrap::Auto, 0.0));
    let (laid, flat) = (
        balanced.block_layout(0).unwrap(),
        greedy.block_layout(0).unwrap(),
    );
    let inks =
        |laid: &BlockLayout| -> Vec<f32> { lines_of(laid)[0].iter().map(|row| row.ink).collect() };
    let spread = |inks: &[f32]| {
        inks.iter().fold(0.0f32, |a, &b| a.max(b)) - inks.iter().fold(f32::MAX, |a, &b| a.min(b))
    };
    assert_eq!(inks(laid).len(), 2);
    assert!(spread(&inks(laid)) < spread(&inks(flat)));
    for row in &lines_of(laid)[0] {
        let right = laid.text_width - row.left - row.ink;
        assert!((row.left - right).abs() <= SHAPER.advance);
    }
}

#[test]
fn a_block_of_more_rows_than_the_limit_wraps_as_auto() {
    let text = "aaa bbb ccc ddd eee fff g".to_owned();
    let doc = blocks(&[text], &[0], Alignment::Start);
    let setup = Setup {
        width: 120.0,
        first_line: 0.0,
        hang: 0.0,
        alignment: Alignment::Start,
    };
    let rows = |limit: usize| {
        let mut t = wrapping(TextWrap::Balance, 0.0);
        t.balance_row_limit = limit;
        let layout = laid(&doc, setup, t);
        let laid = layout.block_layout(0).unwrap();
        lines_of(laid)[0]
            .iter()
            .map(|row| row.text.clone())
            .collect::<Vec<_>>()
    };
    let greedy = rows(0);
    assert_eq!(greedy.len(), 3);
    assert_eq!(rows(2), greedy);
    assert_ne!(rows(3), greedy);
}

#[test]
fn a_line_break_balances_each_line_on_its_own() {
    let lines = [
        "aaaa bb cccccc dd eee",
        "the ferry left before the tide turned",
    ];
    let joined = lines.join("\n");
    let setup = Setup {
        width: 120.0,
        first_line: 0.0,
        hang: 0.0,
        alignment: Alignment::Start,
    };
    let rows_of = |doc: &Document, block: usize| -> Vec<Vec<String>> {
        let layout = laid(doc, setup, wrapping(TextWrap::Balance, 0.0));
        lines_of(layout.block_layout(block).unwrap())
            .into_iter()
            .map(|line| {
                line.into_iter()
                    .map(|row| row.text.trim_end().to_owned())
                    .collect()
            })
            .collect()
    };
    let together = rows_of(&blocks(&[joined], &[0], Alignment::Start), 0);
    let apart = blocks(&lines.map(str::to_owned), &[0], Alignment::Start);
    assert_eq!(
        together,
        vec![rows_of(&apart, 0).remove(0), rows_of(&apart, 1).remove(0)]
    );
}

#[test]
fn a_typed_key_wraps_only_its_block_again() {
    let text = "Edith said the ferry left the pier before the tide turned and nobody stopped it";
    let texts: Vec<String> = (0..40).map(|_| text.to_owned()).collect();
    let levels: Vec<u8> = (0..40).map(|i| if i % 5 == 0 { 1 } else { 0 }).collect();
    let mut doc = blocks(&texts, &levels, Alignment::Start);
    let mut t = wrapping(TextWrap::Pretty, 0.0);
    t.heading_wrap = [TextWrap::Balance; 6];
    let shaper = Counting::default();
    let mut layout = DocumentLayout::new(t);
    layout.set_width(270.0);
    layout.sync(&doc);
    layout.layout_all(&doc, &shaper);
    for block in [20, 21] {
        let (before, performed) = (shaper.texts.borrow().len(), layout.layouts_performed());
        doc.insert(doc.block(block).unwrap().range.start + 12, "x")
            .unwrap();
        layout.sync(&doc);
        layout.layout_all(&doc, &shaper);
        let typed = doc.block_text(block).unwrap().to_owned();
        assert_eq!(layout.layouts_performed() - performed, 1, "block {block}");
        let shaped = shaper.texts.borrow()[before..].to_vec();
        assert!(shaped.len() > 1, "block {block} wraps again");
        assert!(
            shaped.iter().all(|piece| typed.contains(piece.as_str())),
            "{shaped:?}"
        );
    }
}

#[test]
fn a_pretty_line_takes_no_row_more_to_lengthen_its_last() {
    let doc = blocks(
        &["aaaaaaaaaaaa aaaaaaaaa aa a".to_owned()],
        &[0],
        Alignment::Start,
    );
    let setup = Setup {
        width: 129.5,
        first_line: 0.0,
        hang: 0.0,
        alignment: Alignment::Start,
    };
    let mut t = wrapping(TextWrap::Pretty, 0.0);
    t.pretty_last_row = 0.385;
    let pretty = laid(&doc, setup, t);
    let greedy = laid(&doc, setup, wrapping(TextWrap::Auto, 0.0));
    let rows = |layout: &DocumentLayout| layout.block_layout(0).unwrap().fragments.len();
    assert_eq!(rows(&greedy), 3);
    assert_eq!(rows(&pretty), rows(&greedy));
}

#[test]
fn a_pretty_line_never_lengthens_its_last_row_past_the_column() {
    let doc = blocks(&["a a aaaaaaaaaaa".to_owned()], &[0], Alignment::Start);
    let setup = Setup {
        width: 109.5,
        first_line: 0.0,
        hang: 0.0,
        alignment: Alignment::Start,
    };
    let mut t = wrapping(TextWrap::Pretty, 0.0);
    t.pretty_last_row = 0.13;
    let pretty = laid(&doc, setup, t);
    let laid = pretty.block_layout(0).unwrap();
    for row in lines_of(laid).iter().flatten() {
        assert!(fits(laid, row), "{:?} runs past the column", row.text);
    }
}
