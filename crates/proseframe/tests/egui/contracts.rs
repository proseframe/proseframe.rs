use crate::egui::common;
use crate::egui::proptest_config as props;

use proptest::prelude::*;
use proseframe::adapter::front_end::shaper::ShapeRequest;
use proseframe::extension::shaper::{Shaper, StyledRun};
use proseframe::view::theme::MarkColors;

use common::shaper;

const SAMPLES: &[&str] = &[
    "",
    " ",
    "\n",
    "a\nbb",
    "Hello world foo bar baz quux and some more words to wrap over rows",
    "office fluffy waffle",
    "Supercalifragilisticexpialidocious",
    "trailing spaces    then more words after them",
    "e\u{301}cole nai\u{308}ve",
    "\u{00A0}\u{00A0}\u{00A0} no-break spaces",
    "a\n\nb",
    "word\u{00A0}\u{00A0}glued to the next",
    "\ttabbed\tand spaced",
];

const UNDRAWABLE: &[&str] = &["😀 😀😀 a😀b", "日本語のテキスト"];

fn request<'a>(text: &'a str, runs: &'a [StyledRun], wrap_width: f32) -> ShapeRequest<'a> {
    ShapeRequest {
        text,
        runs,
        font_size: 18.0,
        line_height: 31.5,
        bold: false,
        mono: false,
        ink: proseframe::view::theme::Color::rgb(0x11_11_11),
        marks: MarkColors::default(),
        wrap_width,
        scale: common::PIXELS_PER_POINT,
        direction: proseframe::model::TextDirection::Auto,
        no_break: &[],
    }
}

fn check_with(shaper: &impl Shaper, text: &str, runs: &[StyledRun], wrap_width: f32) {
    let shaped = shaper.shape(&request(text, runs, wrap_width));
    let total_chars = text.chars().count();

    for (i, f) in shaped.fragments.iter().enumerate() {
        assert_eq!(f.row, i, "rows are numbered in order for {text:?}");
    }
    for f in &shaped.fragments {
        assert_eq!(
            f.xs.len(),
            f.char_range.len() + 1,
            "one x per character plus the right edge, row {} of {text:?}",
            f.row
        );
        assert_eq!(f.xs[0], 0.0, "a row's first x is its left edge");
        for pair in f.xs.windows(2) {
            assert!(
                pair[1] >= pair[0],
                "x positions never go backwards on row {} of {text:?}: {:?}",
                f.row,
                f.xs
            );
            assert!(pair[1].is_finite(), "x positions are finite");
        }
        assert!(
            text.is_char_boundary(f.byte_range.start) && text.is_char_boundary(f.byte_range.end),
            "row {} of {text:?} starts and ends on characters",
            f.row
        );
    }
    let mut at = 0;
    for f in &shaped.fragments {
        assert_eq!(
            f.byte_range.start, at,
            "row {} of {text:?} continues where the last one stopped",
            f.row
        );
        at = f.byte_range.end;
        if f.hard_break {
            assert_eq!(
                text.as_bytes().get(at),
                Some(&b'\n'),
                "row {} of {text:?} is marked a hard break but does not end at one",
                f.row
            );
            at += 1;
        }
    }
    assert_eq!(at, text.len(), "the rows cover {text:?} to the end");

    let char_of: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain([text.len()])
        .collect();
    for f in &shaped.fragments {
        let start = char_of.partition_point(|&b| b < f.byte_range.start);
        let end = char_of.partition_point(|&b| b < f.byte_range.end);
        assert_eq!(
            f.char_range,
            start..end,
            "row {} of {text:?} counts the characters its bytes hold",
            f.row
        );
    }
    assert!(
        shaped
            .fragments
            .last()
            .map(|f| f.char_range.end)
            .unwrap_or(0)
            <= total_chars,
        "no row runs past the text"
    );
    assert!(shaped.ascent > 0.0 && shaped.descent >= 0.0, "{text:?}");
    assert_eq!(
        shaped.paint.len(),
        text.split('\n').count(),
        "one paint line per paragraph line of {text:?}"
    );
    let rows: usize = shaped.paint.iter().map(|p| p.rows()).sum();
    assert_eq!(
        rows,
        shaped.fragments.len(),
        "the paint lines cover the rows"
    );
}

#[test]
fn every_sample_keeps_the_contracts() {
    let shaper = shaper();
    for text in SAMPLES {
        for width in [40.0, 90.0, 300.0, 700.0] {
            check_with(&shaper, text, &[StyledRun::plain(text.len())], width);
        }
    }
}

#[test]
fn contracts_hold_over_text_no_loaded_face_can_draw() {
    let shaper = shaper();
    for text in UNDRAWABLE {
        for width in [40.0, 90.0, 300.0, 700.0] {
            check_with(&shaper, text, &[StyledRun::plain(text.len())], width);
        }
    }
}

#[test]
fn marked_runs_keep_the_contracts() {
    let shaper = shaper();
    let text = "plain bold italic code and a link, then a long tail of words that wraps";
    let runs = [
        StyledRun::plain(6),
        StyledRun {
            len: 5,
            bold: true,
            ..StyledRun::default()
        },
        StyledRun::plain(1),
        StyledRun {
            len: 6,
            italic: true,
            ..StyledRun::default()
        },
        StyledRun::plain(1),
        StyledRun {
            len: 4,
            code: true,
            ..StyledRun::default()
        },
        StyledRun {
            len: text.len() - 23,
            underline: true,
            ..StyledRun::default()
        },
    ];
    for width in [90.0, 300.0, 700.0] {
        check_with(&shaper, text, &runs, width);
    }
}

proptest! {
    #![proptest_config(props::config(256))]

    #[test]
    fn arbitrary_text_keeps_the_contracts(
        text in "[a-z A-Z\\n\u{2007}\u{301}😀]{0,60}",
        width in 30.0f32..700.0,
    ) {
        let shaper = shaper();
        check_with(&shaper, &text, &[StyledRun::plain(text.len())], width);
    }
}

#[test]
fn a_stated_no_break_range_is_kept_whole() {
    let shaper = shaper();
    let text = "Supercalifragilistic\u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{00A0}expialidocious";
    let runs = [StyledRun::plain(text.len())];
    let glue = [glue_range(text)];
    let shaped = shaper.shape(&ShapeRequest {
        direction: proseframe::model::TextDirection::Auto,
        no_break: &glue,
        ..request(text, &runs, 90.0)
    });
    assert_eq!(
        proseframe::adapter::front_end::shaper::no_break_violations(&shaped, &glue),
        0,
        "a row ended inside the run: {:?}",
        shaped
            .fragments
            .iter()
            .map(|f| f.byte_range.clone())
            .collect::<Vec<_>>()
    );
}

fn glue_range(text: &str) -> std::ops::Range<usize> {
    let start = text.find('\u{00A0}').expect("a run of no-break spaces");
    let end = text.rfind('\u{00A0}').unwrap() + '\u{00A0}'.len_utf8();
    start..end
}

#[test]
fn a_ligature_keeps_one_position_per_character() {
    let shaper = shaper();
    let text = "office";
    let shaped = shaper.shape(&request(text, &[StyledRun::plain(text.len())], 700.0));
    let f = &shaped.fragments[0];
    assert_eq!(f.xs.len(), 7, "six characters and the right edge");
    for pair in f.xs.windows(2) {
        assert!(pair[1] >= pair[0]);
    }
}

#[test]
fn a_run_is_measured_in_its_own_face() {
    let shaper = shaper();
    let plain = StyledRun::plain(1);
    let bold = StyledRun {
        len: 1,
        bold: true,
        ..StyledRun::default()
    };
    let code = StyledRun {
        len: 1,
        code: true,
        ..StyledRun::default()
    };
    let placeholder = "\u{00A0}";
    let a = shaper.measure_run_text(placeholder, 18.0, &plain, false, false);
    let b = shaper.measure_run_text(placeholder, 18.0, &bold, false, false);
    let c = shaper.measure_run_text(placeholder, 18.0, &code, false, false);
    assert!(a > 0.0 && b > 0.0 && c > 0.0);
    assert!(
        (a - c).abs() > 0.01,
        "a placeholder in code is not the reading face's: {a} vs {c}"
    );
    assert!(
        shaper
            .shape_label("•", None, 18.0, proseframe::view::theme::Color::rgb(0))
            .width
            > 0.0
    );
}

#[test]
fn a_runs_letter_spacing_follows_each_of_its_characters_and_rows_wrap_with_it() {
    let shaper = shaper();
    let text = "ab cd ef gh";
    let spaced = |len: usize, letter_spacing: f32| StyledRun {
        len,
        letter_spacing,
        ..StyledRun::default()
    };
    let runs = [spaced(2, 2.0), spaced(1, 9.0), spaced(8, 2.0)];
    let spacing = [2.0, 2.0, 9.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0];
    let plain = shaper.shape(&request(text, &[StyledRun::plain(text.len())], 10_000.0));
    let wide = shaper.shape(&request(text, &runs, 10_000.0));
    let (plain, wide) = (&plain.fragments[0].xs, &wide.fragments[0].xs);
    for (i, want) in spacing.iter().enumerate() {
        let grew = (wide[i + 1] - wide[i]) - (plain[i + 1] - plain[i]);
        assert!(
            (grew - want).abs() < 0.01,
            "character {i} grew {grew}, not {want}"
        );
    }
    let one_row = plain[text.len()] + 1.0;
    let wrapped = shaper.shape(&request(text, &runs, one_row));
    assert!(wrapped.fragments.len() > 1, "the spaced row no longer fits");
    for f in &wrapped.fragments {
        let ink = text[f.byte_range.clone()].trim_end().chars().count();
        assert!(
            f.xs[ink] <= one_row + 0.01,
            "row {} is {} wide",
            f.row,
            f.xs[ink]
        );
    }
}

#[test]
fn a_right_to_left_runs_glyphs_name_their_own_characters() {
    use proseframe::adapter::front_end::shaper::GlyphIndex;
    let shaper = shaper();
    let text = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
    let runs = [StyledRun::plain(text.len())];
    let shaped = shaper.shape(&ShapeRequest {
        direction: proseframe::model::TextDirection::Rtl,
        ..request(text, &runs, f32::MAX)
    });
    let line = shaped.paint[0].line.data();
    let mut drawn: Vec<(f32, usize)> = Vec::new();
    for run in 0..line.runs() {
        for glyph in 0..line.run_len(run) {
            let glyph = line.glyph(GlyphIndex { run, glyph }).unwrap();
            if glyph.byte_index < text.len() {
                drawn.push((glyph.x, glyph.byte_index));
            }
        }
    }
    drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
    let bytes: Vec<usize> = drawn.iter().map(|(_, byte)| *byte).collect();
    assert_eq!(bytes, [6, 4, 2, 0], "the first letter rightmost: {drawn:?}");
}
