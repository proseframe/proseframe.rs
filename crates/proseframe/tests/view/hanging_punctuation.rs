use crate::view::alignment::{ALIGNMENTS, laid_in};
use crate::view::proptest_config as props;
use crate::view::right_to_left::{cell, directed};
use crate::view::view_rig::{ADVANCE, SHAPER, typography};

use proptest::prelude::*;
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{Alignment, Document, TextDirection};
use proseframe::view::typography::{HangEnd, HangingPunctuation, Typography};

const SLACK: f32 = 0.01;

const OPENERS: [char; 5] = ['\u{201C}', '\u{2018}', '\u{AB}', '(', '"'];
const CLOSERS: [char; 5] = ['\u{201D}', '\u{2019}', '\u{BB}', ')', '"'];

fn opens(c: char) -> bool {
    OPENERS.contains(&c) || CLOSERS.contains(&c) && c != ')'
}

fn closes(c: char) -> bool {
    CLOSERS.contains(&c) || OPENERS.contains(&c) && c != '('
}

fn stop(c: char) -> bool {
    matches!(c, '.' | ',')
}

fn quoted(hebrew: u32) -> impl Strategy<Value = String> {
    let words = prop::collection::vec(
        prop_oneof![
            6 => "[a-z]{1,8}",
            hebrew => "[\u{05D0}-\u{05EA}]{1,6}",
        ]
        .prop_flat_map(|word| {
            prop_oneof![
                3 => Just(word.clone()),
                1 => Just(format!("{word},")),
                1 => Just(format!("{word}.")),
            ]
        }),
        0..20,
    );
    around(words.prop_map(|words| words.join(" ")))
}

pub(super) fn around(inner: impl Strategy<Value = String>) -> impl Strategy<Value = String> {
    (
        prop::option::of(prop::sample::select(OPENERS.to_vec())),
        inner,
        prop::option::of(prop::sample::select(CLOSERS.to_vec())),
    )
        .prop_map(|(open, inner, close)| {
            let mut out: String = open.into_iter().collect();
            out.push_str(&inner);
            out.extend(close);
            out
        })
}

pub(super) fn hanging() -> impl Strategy<Value = HangingPunctuation> {
    (any::<bool>(), any::<bool>(), 0usize..3).prop_map(|(first, last, end)| HangingPunctuation {
        first,
        last,
        end: [HangEnd::Never, HangEnd::Allow, HangEnd::Force][end],
    })
}

fn hung(hanging: HangingPunctuation, indent: f32) -> Typography {
    let mut t = typography();
    t.body_hanging_punctuation = hanging;
    t.first_line_indent = indent;
    t.indent_openings = true;
    t.justify_stretch_limit = f32::INFINITY;
    t
}

struct Cells {
    chars: Vec<char>,
    spans: Vec<(f32, f32)>,
    text_width: f32,
}

fn cells(layout: &mut DocumentLayout, doc: &Document, block: usize, rtl: bool) -> Cells {
    let first = doc.block(block).unwrap().range.start + 1;
    let chars: Vec<char> = doc.block_text(block).unwrap().chars().collect();
    let laid = layout.ensure_block(doc, block, &SHAPER).clone();
    let left = layout.block_place(block).x + laid.text_x;
    let right = left + laid.text_width;
    let spans = (0..chars.len())
        .map(|c| {
            let (a, b) = cell(layout, doc, first + c);
            if rtl {
                (right - b, right - a)
            } else {
                (a - left, b - left)
            }
        })
        .collect();
    Cells {
        chars,
        spans,
        text_width: laid.text_width,
    }
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn an_opening_quote_hangs_wholly_before_the_start_edge_and_a_closing_one_wholly_past_the_end(
        texts in prop::collection::vec(quoted(1), 1..4),
        width in 140.0f32..400.0,
        indent in prop_oneof![Just(0.0f32), 1.0f32..20.0],
        rtl in any::<bool>(),
    ) {
        let direction = if rtl { TextDirection::Rtl } else { TextDirection::Ltr };
        let both = HangingPunctuation { first: true, last: true, end: HangEnd::Never };
        let flush = directed(&texts, direction, Alignment::Start);
        let ragged = directed(&texts, direction, Alignment::End);
        let mut start = laid_in(&flush, width, hung(both, indent));
        let mut end = laid_in(&ragged, width, hung(both, indent));
        for block in 0..flush.block_count() {
            let laid = start.ensure_block(&flush, block, &SHAPER).clone();
            let Cells { chars, spans, .. } = cells(&mut start, &flush, block, rtl);
            if chars.len() >= 2 && opens(chars[0]) {
                let quote = spans[0];
                prop_assert!((quote.1 - indent).abs() < SLACK && (quote.0 - (indent - ADVANCE)).abs() < SLACK,
                    "block {} hangs its opening quote at {:?}, the indent is {}", block, quote, indent);
                let rest = laid.fragments[0].char_range.clone().skip(1).map(|c| spans[c].0);
                let nearest = rest.fold(f32::INFINITY, f32::min);
                prop_assert!((nearest - indent).abs() < SLACK, "the rest of the first row starts at {}", nearest);
            }
            let laid = end.ensure_block(&ragged, block, &SHAPER).clone();
            let Cells { chars, spans, text_width } = cells(&mut end, &ragged, block, rtl);
            let n = chars.len();
            if n >= 2 && closes(chars[n - 1]) {
                let quote = spans[n - 1];
                prop_assert!((quote.0 - text_width).abs() < SLACK && (quote.1 - (text_width + ADVANCE)).abs() < SLACK,
                    "block {} hangs its closing quote at {:?}, the edge is {}", block, quote, text_width);
                let row = laid.fragments.last().unwrap().char_range.clone();
                let farthest = row.filter(|&c| c + 1 < n).map(|c| spans[c].1).fold(f32::NEG_INFINITY, f32::max);
                prop_assert!(farthest == f32::NEG_INFINITY || (farthest - text_width).abs() < SLACK,
                    "the rest of the last row ends at {}", farthest);
            }
        }
    }

    #[test]
    fn rows_fit_their_column_but_for_hung_punctuation_and_each_alignment_sets_the_rest_against_its_edges(
        texts in prop::collection::vec(quoted(1), 1..4),
        width in 140.0f32..400.0,
        indent in prop_oneof![Just(0.0f32), 1.0f32..20.0],
        rtl in any::<bool>(),
        which in 0usize..5,
        hanging in hanging(),
    ) {
        let direction = if rtl { TextDirection::Rtl } else { TextDirection::Ltr };
        let alignment = ALIGNMENTS[which];
        let doc = directed(&texts, direction, alignment);
        let mut layout = laid_in(&doc, width, hung(hanging, indent));
        for block in 0..doc.block_count() {
            let Cells { chars, spans, text_width } = cells(&mut layout, &doc, block, rtl);
            let laid = layout.ensure_block(&doc, block, &SHAPER).clone();
            let ink_end = chars.iter().rposition(|c| !c.is_whitespace());
            let rows = laid.fragments.len();
            for (k, frag) in laid.fragments.iter().enumerate() {
                let row_indent = if k == 0 { indent } else { 0.0 };
                let room = text_width - row_indent;
                let ink: Vec<usize> = frag.char_range.clone().filter(|&c| !chars[c].is_whitespace()).collect();
                let (Some(&head), Some(&tail)) = (ink.first(), ink.last()) else { continue };
                let first_drawn = ink.iter().map(|&c| spans[c].0).fold(f32::INFINITY, f32::min);
                let last_drawn = ink.iter().map(|&c| spans[c].1).fold(f32::NEG_INFINITY, f32::max);
                let hung_head = k == 0 && head == 0 && hanging.first && opens(chars[0])
                    && chars.get(1).is_some_and(|c| !c.is_whitespace())
                    && spans[0].0 <= first_drawn + SLACK;
                let body: Vec<usize> = ink.iter().copied().filter(|&c| !(hung_head && c == head)).collect();
                let a = body.iter().map(|&c| spans[c].0).fold(f32::INFINITY, f32::min);
                let reach = |cs: &mut dyn Iterator<Item = usize>| cs.map(|c| spans[c].1).fold(f32::NEG_INFINITY, f32::max);
                let with_tail = reach(&mut body.iter().copied());
                let tail_hangs = ink.len() > 1 && spans[tail].1 >= last_drawn - SLACK && (
                    (hanging.last && Some(tail) == ink_end && closes(chars[tail]))
                    || (stop(chars[tail]) && match hanging.end {
                        HangEnd::Never => false,
                        HangEnd::Allow => with_tail - a > room + SLACK,
                        HangEnd::Force => true,
                    })
                );
                let rest: Vec<usize> = body.iter().copied().filter(|&c| !(tail_hangs && c == tail)).collect();
                if rest.is_empty() {
                    continue;
                }
                let a = rest.iter().map(|&c| spans[c].0).fold(f32::INFINITY, f32::min);
                let b = reach(&mut rest.iter().copied());
                prop_assert!(b - a <= room + SLACK, "block {} row {} is {} wide in {} beside its hung punctuation", block, k, b - a, room);
                let ends_line = frag.hard_break || k + 1 == rows;
                let spaced = chars[head..=tail].contains(&' ');
                let spreads = spaced && (alignment == Alignment::JustifyAll || alignment == Alignment::Justify && !ends_line);
                let (to_start, to_end) = (a - row_indent, text_width - b);
                let flush = match alignment {
                    Alignment::Start => to_start.abs() < SLACK,
                    Alignment::Center => (to_start - to_end).abs() <= 1.0,
                    Alignment::End => to_end.abs() < SLACK,
                    _ if spreads => to_start.abs() < SLACK && to_end.abs() < SLACK,
                    _ => to_start.abs() < SLACK,
                };
                prop_assert!(flush, "block {} row {} {:?} sits {} from its start and {} from its end", block, k, alignment, to_start, to_end);
            }
        }
    }
}

fn first_row_text(layout: &mut DocumentLayout, doc: &Document) -> String {
    let laid = layout.ensure_block(doc, 0, &SHAPER).clone();
    let chars: Vec<char> = laid.text.chars().collect();
    chars[laid.fragments[0].char_range.clone()].iter().collect()
}

#[test]
fn a_word_whose_stop_alone_would_not_fit_stays_on_its_row_when_stops_may_hang() {
    let texts = ["aaaa bbbbb, cc".to_owned()];
    let doc = directed(&texts, TextDirection::Ltr, Alignment::Start);
    for (end, kept) in [
        (HangEnd::Never, "aaaa "),
        (HangEnd::Allow, "aaaa bbbbb, "),
        (HangEnd::Force, "aaaa bbbbb, "),
    ] {
        let hanging = HangingPunctuation {
            end,
            ..HangingPunctuation::default()
        };
        let mut layout = laid_in(&doc, 100.0, hung(hanging, 0.0));
        assert_eq!(first_row_text(&mut layout, &doc), kept, "{end:?}");
    }
}

#[test]
fn a_last_word_whose_closing_quote_alone_would_not_fit_stays_on_the_last_row_when_the_last_hangs() {
    let texts = ["aaaa bbbbb\u{201D}".to_owned()];
    let doc = directed(&texts, TextDirection::Ltr, Alignment::Start);
    for (last, rows) in [(false, 2), (true, 1)] {
        let hanging = HangingPunctuation {
            last,
            ..HangingPunctuation::default()
        };
        let mut layout = laid_in(&doc, 100.0, hung(hanging, 0.0));
        assert_eq!(
            layout.ensure_block(&doc, 0, &SHAPER).fragments.len(),
            rows,
            "last {last}"
        );
    }
}
