use std::collections::BTreeSet;

use crate::view::proptest_config as props;
use crate::view::view_rig::{ADVANCE, SHAPER, typography};
use crate::view::wrap::{Counting, Setup, blocks, laid_with, setup};

use proptest::prelude::*;
use proseframe::adapter::front_end::row_glyphs;
use proseframe::extension::layout::{Affinity, BlockLayout, DocumentLayout};
use proseframe::model::{Alignment, Document};
use proseframe::view::test_host::TestHost;
use proseframe::view::typography::{Hyphenation, Hyphens, TextWrap, Typography};

const SLACK: f32 = 0.01;
const SOFT: char = '\u{AD}';
const SHAPES_PER_PASS: usize = 3;

const WORDS: &[&str] = &[
    "hyphenation",
    "extraordinary",
    "documentation",
    "interdisciplinary",
    "participants",
    "methodological",
    "understanding",
    "conversation",
    "relationship",
    "unfortunately",
    "characteristic",
    "responsibility",
];

fn word(soft: bool) -> impl Strategy<Value = String> {
    let plain = prop_oneof![
        3 => prop::sample::select(WORDS).prop_map(str::to_owned),
        2 => "[a-z]{1,9}",
    ];
    (plain, prop::collection::vec(any::<bool>(), 20)).prop_map(move |(word, marks)| {
        if !soft {
            return word;
        }
        let mut out = String::new();
        for (i, ch) in word.chars().enumerate() {
            if i > 0 && marks[i % marks.len()] && i % 3 == 0 {
                out.push(SOFT);
            }
            out.push(ch);
        }
        out
    })
}

pub(super) fn text(soft: bool) -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![10 => word(soft), 1 => Just("\n".to_owned())],
        1..20,
    )
    .prop_map(|words| {
        let mut out = String::new();
        for word in words {
            if !out.is_empty() && !out.ends_with('\n') && word != "\n" {
                out.push(' ');
            }
            out.push_str(&word);
        }
        out
    })
}

fn hyphenating(mode: Hyphens, limits: (usize, usize, usize), wrap: TextWrap) -> Typography {
    let mut t = typography();
    let style = Hyphenation {
        mode,
        min_word: limits.0,
        min_before: limits.1,
        min_after: limits.2,
        ..Hyphenation::default()
    };
    t.body_hyphenation = style;
    t.heading_hyphenation = [style; 6];
    t.body_wrap = wrap;
    t.heading_wrap = [wrap; 6];
    t.balance_row_limit = usize::MAX;
    t.indent_openings = true;
    t.justify_stretch_limit = f32::INFINITY;
    t
}

#[cfg(feature = "hyphenation")]
fn limits() -> impl Strategy<Value = (usize, usize, usize)> {
    (2usize..8, 1usize..4, 1usize..4)
}

fn in_a_row() -> impl Strategy<Value = Option<u8>> {
    prop_oneof![Just(None), (0u8..3).prop_map(Some)]
}

fn at_most_in_a_row(mut t: Typography, most: Option<u8>) -> Typography {
    t.body_hyphenation.max_consecutive = most;
    for level in &mut t.heading_hyphenation {
        level.max_consecutive = most;
    }
    t
}

#[cfg(feature = "hyphenation")]
fn dictionary_breaks(word: &str, (least, before, after): (usize, usize, usize)) -> Vec<usize> {
    let mut out = Vec::new();
    let mut chars = word.char_indices().peekable();
    while let Some(&(start, _)) = chars.peek() {
        let run: String = std::iter::from_fn(|| chars.next_if(|(_, c)| c.is_alphabetic()))
            .map(|(_, c)| c)
            .collect();
        if run.is_empty() {
            chars.next();
            continue;
        }
        let offset = word[..start].chars().count();
        if run.chars().count() >= least.max(2) {
            let mut end = offset;
            let syllables: Vec<&str> =
                hypher::hyphenate_bounded(&run, hypher::Lang::English, before, after).collect();
            for syllable in &syllables[..syllables.len() - 1] {
                end += syllable.chars().count();
                out.push(end);
            }
        }
    }
    out
}

#[cfg(not(feature = "hyphenation"))]
fn dictionary_breaks(_word: &str, _limits: (usize, usize, usize)) -> Vec<usize> {
    Vec::new()
}

fn allowed(text: &str, mode: Hyphens, limits: (usize, usize, usize)) -> BTreeSet<usize> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = BTreeSet::new();
    if mode == Hyphens::None {
        return out;
    }
    let mut start = 0;
    while start < chars.len() {
        if chars[start].is_whitespace() {
            start += 1;
            continue;
        }
        let end = (start..chars.len())
            .find(|&i| chars[i].is_whitespace())
            .unwrap_or(chars.len());
        let word: String = chars[start..end].iter().collect();
        if word.contains(SOFT) {
            out.extend(
                (start..end)
                    .filter(|&i| chars[i] == SOFT && i > start && i + 1 < end)
                    .map(|i| i + 1),
            );
        } else if mode == Hyphens::Auto {
            out.extend(
                dictionary_breaks(&word, limits)
                    .into_iter()
                    .map(|at| start + at),
            );
        }
        start = end;
    }
    out
}

fn hyphen_glyph(laid: &BlockLayout, row: usize) -> Option<f32> {
    let frag = &laid.fragments[row];
    let end = laid.text_x + frag.xs.last().copied().unwrap_or(0.0);
    row_glyphs(laid, 0.0, row)
        .find(|glyph| glyph.x >= end - SLACK)
        .map(|glyph| glyph.x)
}

fn width_of(chars: &[char]) -> f32 {
    chars.iter().filter(|&&c| c != SOFT).count() as f32 * ADVANCE
}

fn word_end(chars: &[char], from: usize) -> usize {
    (from..chars.len())
        .find(|&i| chars[i].is_whitespace())
        .unwrap_or(chars.len())
}

fn fits(laid: &BlockLayout, right: f32) -> bool {
    right <= laid.text_width + SLACK
}

fn check_breaks(
    laid: &BlockLayout,
    mode: Hyphens,
    limits: (usize, usize, usize),
    most_in_a_row: Option<u8>,
    greedy: bool,
) -> Result<(), String> {
    let chars: Vec<char> = laid.text.chars().collect();
    let points = allowed(&laid.text, mode, limits);
    let rows = laid.fragments.len();
    let mut in_a_row = 0;
    for (k, frag) in laid.fragments.iter().enumerate() {
        let right = frag.xs.last().copied().unwrap_or(0.0);
        let end = frag.char_range.end;
        let continues = k + 1 < rows && !frag.hard_break;
        let Some(x) = hyphen_glyph(laid, k) else {
            let limited = most_in_a_row.is_some_and(|most| in_a_row >= usize::from(most));
            in_a_row = 0;
            if greedy && continues && !limited {
                if chars.get(end).is_none_or(|c| c.is_whitespace()) {
                    continue;
                }
                let cut = end > 0 && !chars[end - 1].is_whitespace();
                let reach = word_end(&chars, end);
                let missed = points.iter().find(|&&at| {
                    let ink = if cut {
                        at > frag.char_range.start && at <= end && {
                            let i = at - frag.char_range.start;
                            fits(laid, frag.xs[i] + ADVANCE)
                        }
                    } else {
                        at > end
                            && at < reach
                            && fits(laid, right + width_of(&chars[end..at]) + ADVANCE)
                    };
                    ink && chars[frag.char_range.start..end]
                        .iter()
                        .any(|c| !c.is_whitespace())
                });
                if let Some(at) = missed {
                    return Err(format!(
                        "row {k} {:?} could have taken the next word to {at} with a hyphen",
                        chars[frag.char_range.clone()].iter().collect::<String>()
                    ));
                }
            }
            continue;
        };
        if !continues {
            return Err(format!("row {k} ends its line with a hyphen"));
        }
        in_a_row += 1;
        if most_in_a_row.is_some_and(|most| in_a_row > usize::from(most)) {
            return Err(format!(
                "rows {} to {k} end with a hyphen, more than {most_in_a_row:?} in a row",
                k + 1 - in_a_row
            ));
        }
        if (x - (laid.text_x + right)).abs() > SLACK {
            return Err(format!(
                "row {k}'s hyphen is at {x}, not at its end {right}"
            ));
        }
        if !points.contains(&end) {
            return Err(format!(
                "row {k} breaks at {end}, which is no break of {:?}: {points:?}",
                laid.text
            ));
        }
        if !fits(laid, right + ADVANCE) {
            return Err(format!(
                "row {k} with its hyphen ends at {} past {}",
                right + ADVANCE,
                laid.text_width
            ));
        }
        if greedy {
            let reach = word_end(&chars, end);
            let space = if reach < chars.len() { ADVANCE } else { 0.0 };
            if fits(laid, right + width_of(&chars[end..reach]) + space) {
                return Err(format!("row {k} breaks a word that fits whole"));
            }
            if let Some(later) = points.iter().find(|&&at| {
                at > end && at < reach && fits(laid, right + width_of(&chars[end..at]) + ADVANCE)
            }) {
                return Err(format!("row {k} breaks at {end} though {later} fits"));
            }
        }
    }
    Ok(())
}

fn every_block(
    layout: &DocumentLayout,
    doc: &Document,
    check: impl Fn(&BlockLayout) -> Result<(), String>,
) -> Result<(), TestCaseError> {
    for block in 0..doc.block_count() {
        let laid = layout.block_layout(block).unwrap();
        check(laid).map_err(|e| TestCaseError::fail(format!("block {block}: {e}")))?;
    }
    Ok(())
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn a_row_ends_with_a_hyphen_only_at_a_soft_hyphen_where_the_word_would_otherwise_move_fits_with_it_and_keeps_the_limit_in_a_row(
        texts in prop::collection::vec(text(true), 1..4),
        levels in prop::collection::vec(0u8..3, 1..4),
        setup in setup(5),
        wrap in prop_oneof![Just(TextWrap::Auto), Just(TextWrap::Balance), Just(TextWrap::Pretty)],
        most in in_a_row(),
    ) {
        let doc = blocks(&texts, &levels, setup.alignment);
        let t = at_most_in_a_row(hyphenating(Hyphens::Manual, (5, 2, 2), wrap), most);
        let layout = laid_with(&doc, setup, t, &SHAPER);
        let greedy = wrap == TextWrap::Auto && setup.alignment == Alignment::Start;
        every_block(&layout, &doc, |laid| check_breaks(laid, Hyphens::Manual, (5, 2, 2), most, greedy))?;
    }

    #[test]
    fn with_hyphens_off_no_row_ends_with_a_hyphen_and_a_soft_hyphen_takes_no_room(
        texts in prop::collection::vec(text(true), 1..4),
        setup in setup(5),
    ) {
        let doc = blocks(&texts, &[0], setup.alignment);
        let off = laid_with(&doc, setup, hyphenating(Hyphens::None, (5, 2, 2), TextWrap::Auto), &SHAPER);
        let stripped: Vec<String> = texts.iter().map(|t| t.replace(SOFT, "")).collect();
        let plain_doc = blocks(&stripped, &[0], setup.alignment);
        let plain = laid_with(&plain_doc, setup, hyphenating(Hyphens::None, (5, 2, 2), TextWrap::Auto), &SHAPER);
        for block in 0..doc.block_count() {
            let (laid, flat) = (off.block_layout(block).unwrap(), plain.block_layout(block).unwrap());
            prop_assert_eq!(laid.fragments.len(), flat.fragments.len(), "block {}", block);
            for (k, (frag, flat_frag)) in laid.fragments.iter().zip(&flat.fragments).enumerate() {
                prop_assert!(hyphen_glyph(laid, k).is_none(), "block {} row {}", block, k);
                prop_assert!((frag.xs.last().unwrap() - flat_frag.xs.last().unwrap()).abs() < SLACK, "block {} row {}", block, k);
            }
        }
    }

    #[cfg(feature = "hyphenation")]
    #[test]
    fn auto_hyphenation_breaks_only_at_dictionary_points_within_the_limits_where_the_word_would_otherwise_move_and_keeps_the_limit_in_a_row(
        texts in prop::collection::vec(text(false), 1..4),
        levels in prop::collection::vec(0u8..3, 1..4),
        setup in setup(5),
        limits in limits(),
        wrap in prop_oneof![Just(TextWrap::Auto), Just(TextWrap::Balance), Just(TextWrap::Pretty)],
        most in in_a_row(),
    ) {
        let doc = blocks(&texts, &levels, setup.alignment);
        let t = at_most_in_a_row(hyphenating(Hyphens::Auto, limits, wrap), most);
        let layout = laid_with(&doc, setup, t, &SHAPER);
        let greedy = wrap == TextWrap::Auto && setup.alignment == Alignment::Start;
        every_block(&layout, &doc, |laid| check_breaks(laid, Hyphens::Auto, limits, most, greedy))?;
    }

    #[test]
    fn a_rows_hyphen_is_a_glyph_of_its_last_character_and_the_caret_sits_on_either_side_of_the_break(
        texts in prop::collection::vec(text(true), 1..4),
        setup in setup(5),
        mode in prop_oneof![Just(Hyphens::Manual), Just(Hyphens::Auto)],
        wrap in prop_oneof![Just(TextWrap::Auto), Just(TextWrap::Balance), Just(TextWrap::Pretty)],
    ) {
        let doc = blocks(&texts, &[0], setup.alignment);
        let layout = laid_with(&doc, setup, hyphenating(mode, (5, 2, 2), wrap), &SHAPER);
        for block in 0..doc.block_count() {
            let laid = layout.block_layout(block).unwrap().clone();
            let char_of = |byte: usize| laid.text[..byte].chars().count();
            for (row, frag) in laid.fragments.iter().enumerate() {
                let hyphen = hyphen_glyph(&laid, row);
                if let Some(glyph) = row_glyphs(&laid, 0.0, row).find(|glyph| hyphen == Some(glyph.x)) {
                    prop_assert_eq!(char_of(glyph.byte_index) + 1, frag.char_range.end, "block {} row {}: the hyphen is a glyph of the row's last character", block, row);
                }
                if hyphen.is_some() {
                    let end = frag.char_range.end;
                    let next = &laid.fragments[row + 1];
                    prop_assert_eq!(laid.caret_at(end, Affinity::Upstream), (row, *frag.xs.last().unwrap()));
                    prop_assert_eq!(laid.caret_at(end, Affinity::Downstream), (row + 1, next.xs[0]));
                }
            }
        }
    }

    #[test]
    fn the_text_the_accessibility_tree_and_copy_hold_no_hyphen_the_layout_drew(
        texts in prop::collection::vec(text(true), 1..3),
        width in 60.0f32..200.0,
        mode in prop_oneof![Just(Hyphens::Manual), Just(Hyphens::Auto)],
    ) {
        let texts: Vec<String> = texts.iter().map(|t| t.replace('\n', " ")).collect();
        let doc = blocks(&texts, &[0], Alignment::Start);
        let mut t = hyphenating(mode, (2, 1, 1), TextWrap::Auto);
        t.padding = 0.0;
        t.max_width = width;
        let blocks_count = doc.block_count();
        let mut host = TestHost::with(doc, t, SHAPER);
        let snapshot = host.a11y_snapshot();
        let read: String = snapshot.runs.iter().map(|run| run.value.as_str()).collect();
        prop_assert_eq!(read, texts.join("\n"));
        let end = host.block_start(blocks_count - 1).unwrap()
            + texts.last().unwrap().chars().count();
        host.select(1, end);
        let copied = host.key("cmd-c").clipboard.unwrap_or_default();
        prop_assert!(!copied.contains('-'), "{:?}", copied);
        prop_assert!(copied == texts.join("\n") || copied == texts.join("\n\n"), "{:?}", copied);
    }
}

proptest! {
    #![proptest_config(props::config(48))]

    #[test]
    fn a_hyphenated_line_shapes_within_one_pass_and_two_passes_and_two_shapes_per_broken_row(
        text in text(true),
        setup in setup(1),
        mode in prop_oneof![Just(Hyphens::Manual), Just(Hyphens::Auto)],
    ) {
        let doc = blocks(std::slice::from_ref(&text), &[0], Alignment::Start);
        let shaper = Counting::default();
        let layout = laid_with(&doc, setup, hyphenating(mode, (5, 2, 2), TextWrap::Auto), &shaper);
        let laid = layout.block_layout(0).unwrap();
        let broken = (0..laid.fragments.len()).filter(|&row| hyphen_glyph(laid, row).is_some()).count();
        let lines = text.split('\n').count();
        let shaped = shaper.texts.borrow().len();
        let pass = if setup.first_line > 0.0 || setup.hang > 0.0 { SHAPES_PER_PASS } else { 1 };
        let bound = pass * lines + (2 * pass + 2) * broken;
        prop_assert!(
            shaped <= bound,
            "{} shapings for {} lines and {} broken rows",
            shaped,
            lines,
            broken
        );
    }
}

fn english(t: &mut Typography) {
    t.body_hyphenation.mode = Hyphens::Auto;
    t.language = "en-US".to_owned();
}

#[test]
fn a_soft_hyphen_breaks_a_long_word_with_a_hyphen_and_takes_no_room_elsewhere() {
    let text = format!("the hyphen{SOFT}ation");
    let doc = blocks(std::slice::from_ref(&text), &[0], Alignment::Start);
    let setup = Setup {
        width: 120.0,
        first_line: 0.0,
        hang: 0.0,
        alignment: Alignment::Start,
    };
    let layout = laid_with(
        &doc,
        setup,
        hyphenating(Hyphens::Manual, (5, 2, 2), TextWrap::Auto),
        &SHAPER,
    );
    let laid = layout.block_layout(0).unwrap();
    let rows: Vec<String> = laid
        .fragments
        .iter()
        .map(|f| {
            laid.text
                .chars()
                .skip(f.char_range.start)
                .take(f.char_range.len())
                .collect()
        })
        .collect();
    assert_eq!(rows, [format!("the hyphen{SOFT}"), "ation".to_owned()]);
    assert_eq!(hyphen_glyph(laid, 0), Some(laid.text_x + 100.0));
    let wide = Setup {
        width: 400.0,
        ..setup
    };
    let layout = laid_with(
        &doc,
        wide,
        hyphenating(Hyphens::Manual, (5, 2, 2), TextWrap::Auto),
        &SHAPER,
    );
    let laid = layout.block_layout(0).unwrap();
    assert_eq!(laid.fragments.len(), 1);
    assert_eq!(*laid.fragments[0].xs.last().unwrap(), 150.0);
}

#[cfg(feature = "hyphenation")]
#[test]
fn a_block_s_own_language_without_a_dictionary_hyphenates_only_at_soft_hyphens() {
    use proseframe::model::builtin;
    let text = "the hyphenation".to_owned();
    let mut doc = blocks(&[text.clone(), text], &[0, 0], Alignment::Start);
    let second = doc.block(1).unwrap().block.with_attr(builtin::LANG, "zz");
    doc.set_block_type(1, second).unwrap();
    let mut t = typography();
    english(&mut t);
    let setup = Setup {
        width: 120.0,
        first_line: 0.0,
        hang: 0.0,
        alignment: Alignment::Start,
    };
    let layout = laid_with(&doc, setup, t, &SHAPER);
    let (english, other) = (
        layout.block_layout(0).unwrap(),
        layout.block_layout(1).unwrap(),
    );
    assert!(hyphen_glyph(english, 0).is_some());
    assert!(hyphen_glyph(other, 0).is_none());
}

#[test]
fn a_typed_key_hyphenates_only_its_block_again() {
    let text = format!("the documentation of interdisciplinary conver{SOFT}sations went on");
    let texts: Vec<String> = (0..30).map(|_| text.clone()).collect();
    let levels: Vec<u8> = vec![0];
    let mut doc = blocks(&texts, &levels, Alignment::Justify);
    let mut t = hyphenating(Hyphens::Auto, (5, 2, 2), TextWrap::Pretty);
    english(&mut t);
    let shaper = Counting::default();
    let mut layout = DocumentLayout::new(t);
    layout.set_width(150.0);
    layout.sync(&doc);
    layout.layout_all(&doc, &shaper);
    for block in [10, 11] {
        let (before, performed) = (shaper.texts.borrow().len(), layout.layouts_performed());
        doc.insert(doc.block(block).unwrap().range.start + 6, "x")
            .unwrap();
        layout.sync(&doc);
        layout.layout_all(&doc, &shaper);
        let typed = doc.block_text(block).unwrap().replace(SOFT, "");
        assert_eq!(layout.layouts_performed() - performed, 1, "block {block}");
        let shaped = shaper.texts.borrow()[before..].to_vec();
        assert!(shaped.len() > 1, "block {block} wraps again");
        assert!(
            shaped
                .iter()
                .all(|piece| typed.contains(piece.strip_suffix('-').unwrap_or(piece))),
            "{shaped:?}"
        );
    }
}
