use crate::common;

#[cfg(feature = "automerge")]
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
];

const UNDRAWABLE: &[&str] = &[
    "😀 😀😀 a😀b",
    "日本語のテキスト",
    "مرحبا بالعالم",
    "mixed 日本 and العربية and 😀 in one line",
];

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
        scale: 1.0,
        direction: proseframe::model::TextDirection::Auto,
        no_break: &[],
    }
}

fn glue_range(text: &str) -> std::ops::Range<usize> {
    let start = text.find('\u{00A0}').expect("a run of no-break spaces");
    let end = text.rfind('\u{00A0}').unwrap() + '\u{00A0}'.len_utf8();
    start..end
}

fn check(text: &str, runs: &[StyledRun], wrap_width: f32) {
    let shaper = shaper();
    check_with(&shaper, text, runs, wrap_width);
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
        }
        assert!(
            text.is_char_boundary(f.byte_range.start) && text.is_char_boundary(f.byte_range.end),
            "row {} of {text:?} starts and ends on a character",
            f.row
        );
        assert_eq!(
            text[f.byte_range.clone()].chars().count(),
            f.char_range.len(),
            "byte and character ranges agree on row {} of {text:?}",
            f.row
        );
    }

    let mut at = 0usize;
    let mut chars_at = 0usize;
    for f in &shaped.fragments {
        assert_eq!(
            f.byte_range.start, at,
            "row {} of {text:?} starts where the last one ended",
            f.row
        );
        assert_eq!(
            f.char_range.start, chars_at,
            "character ranges tile {text:?}"
        );
        at = f.byte_range.end;
        chars_at = f.char_range.end;
        if f.hard_break {
            assert_eq!(
                &text[at..at + 1],
                "\n",
                "hard_break is set only where a newline is, row {} of {text:?}",
                f.row
            );
            at += 1;
            chars_at += 1;
        }
    }
    assert_eq!(at, text.len(), "the rows cover every byte of {text:?}");
    assert_eq!(chars_at, total_chars, "the rows cover every character");

    let lines: Vec<&str> = text.split('\n').collect();
    assert_eq!(
        shaped.paint.len(),
        lines.len(),
        "one paint line per paragraph line of {text:?}"
    );
    let mut row = 0;
    let mut byte = 0;
    for (paint, line) in shaped.paint.iter().zip(&lines) {
        assert_eq!(paint.row, row, "paint lines follow the rows of {text:?}");
        assert!(paint.rows() >= 1, "a paint line occupies at least one row");
        assert_eq!(paint.start_byte, byte, "paint line byte offset in {text:?}");
        let data = paint.line.data();
        assert_eq!(
            data.wrap_boundaries().len() + 1,
            paint.rows(),
            "one wrap boundary per row after the first, in {text:?}"
        );
        assert_eq!(data.font_size(), 18.0);
        row += paint.rows();
        byte += line.len() + 1;
    }
    assert_eq!(row, shaped.fragments.len(), "every row has a paint line");

    assert!(shaped.ascent > 0.0, "ascent for {text:?}");
    assert!(shaped.descent > 0.0, "descent for {text:?}");
}

#[test]
fn contracts_hold_for_the_awkward_samples() {
    let shaper = shaper();
    for text in SAMPLES {
        for width in [40.0, 120.0, 400.0] {
            check_with(&shaper, text, &[StyledRun::plain(text.len())], width);
        }
    }
}

#[test]
fn contracts_hold_over_text_no_loaded_face_can_draw() {
    let shaper = shaper();
    for text in UNDRAWABLE {
        for width in [40.0, 120.0, 400.0] {
            check_with(&shaper, text, &[StyledRun::plain(text.len())], width);
        }
    }
}

#[test]
fn no_face_draws_any_of_the_undrawable_samples() {
    let shaper = shaper();
    for text in UNDRAWABLE {
        let shaped = shaper.shape(&request(text, &[StyledRun::plain(text.len())], 400.0));
        let mut checked = 0;
        for line in &shaped.paint {
            let cosmic = line
                .line
                .downcast::<proseframe_cosmic::shaper::CosmicLine>()
                .expect("this crate's own line");
            for row in &cosmic.rows {
                for glyph in &row.glyphs {
                    let c = text[glyph.start..].chars().next().expect("a character");
                    if c.is_ascii() {
                        continue;
                    }
                    assert_eq!(glyph.glyph_id, 0, "{c:?} in {text:?} draws now");
                    checked += 1;
                }
            }
        }
        assert!(checked > 0, "{text:?} shaped to nothing at all");
    }
}

#[test]
#[cfg(feature = "automerge")]
fn contracts_hold_for_the_article() {
    let shaper = shaper();
    let doc = common::article();
    let mut checked = 0;
    for i in 0..doc.block_count() {
        let Some(text) = doc.block_text(i) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        check_with(&shaper, &text, &[StyledRun::plain(text.len())], 500.0);
        checked += 1;
    }
    assert!(checked > 10, "the fixture has blocks to check");
}

#[test]
fn a_cluster_gets_one_position_per_character() {
    let shaper = shaper();
    for text in ["office", "e\u{301}cole"] {
        let shaped = shaper.shape(&request(text, &[StyledRun::plain(text.len())], 500.0));
        let xs = &shaped.fragments[0].xs;
        assert_eq!(xs.len(), text.chars().count() + 1);
        for pair in xs.windows(2) {
            assert!(
                pair[1] > pair[0],
                "no two characters share a slot in {text:?}: {xs:?}"
            );
        }
    }
}

#[test]
fn a_word_wider_than_the_row_is_broken_rather_than_overflowing() {
    let shaper = shaper();
    let text = "Supercalifragilisticexpialidocious";
    let shaped = shaper.shape(&request(text, &[StyledRun::plain(text.len())], 80.0));
    assert!(shaped.fragments.len() > 1, "the word broke");
    for f in &shaped.fragments {
        assert!(
            f.width() <= 80.0 + 0.5,
            "row {} is {} wide, over the 80 asked for",
            f.row,
            f.width()
        );
    }
}

#[test]
fn a_glue_run_that_fits_is_not_broken() {
    let shaper = shaper();
    let text = "before \u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{00A0} after the atom";
    let shaped = shaper.shape(&request(text, &[StyledRun::plain(text.len())], 200.0));
    for f in &shaped.fragments {
        assert!(
            !text[f.byte_range.clone()].starts_with('\u{00A0}')
                || f.byte_range.start == text.find('\u{00A0}').unwrap(),
            "a row started inside the glue run: {:?}",
            &text[f.byte_range.clone()]
        );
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

#[test]
fn a_soft_wrap_keeps_the_space_on_the_row_it_ended() {
    let shaper = shaper();
    let text = "Hello world foo bar";
    let shaped = shaper.shape(&request(text, &[StyledRun::plain(text.len())], 120.0));
    assert!(shaped.fragments.len() > 1);
    let first = &shaped.fragments[0];
    assert!(
        text[first.byte_range.clone()].ends_with(' '),
        "the space before the break stays on the upper row: {:?}",
        &text[first.byte_range.clone()]
    );
    assert!(first.width() > first.xs[first.xs.len() - 2]);
}

#[test]
fn a_run_is_measured_in_the_font_it_would_be_shaped_in() {
    let shaper = shaper();
    let plain = StyledRun::plain(3);
    let bold = StyledRun {
        len: 3,
        bold: true,
        ..StyledRun::default()
    };
    let regular = shaper.measure_run_text("MMM", 18.0, &plain, false, false);
    let heavy = shaper.measure_run_text("MMM", 18.0, &bold, false, false);
    let block_bold = shaper.measure_run_text("MMM", 18.0, &plain, true, false);
    assert!(regular > 0.0);
    assert!(
        (heavy - regular).abs() > 0.01,
        "bold measures differently from regular: {heavy} vs {regular}"
    );
    assert!(
        (block_bold - heavy).abs() < 0.01,
        "a plain run inside a bold block measures as bold: {block_bold} vs {heavy}"
    );
    let label = shaper.shape_label("MMM", None, 18.0, proseframe::view::theme::Color::rgb(0));
    assert!((label.width - regular).abs() < 0.01);
}

#[test]
fn marks_change_the_face_and_the_shaping() {
    let shaper = shaper();
    let text = "bolditalic";
    let runs = [
        StyledRun {
            len: 4,
            bold: true,
            ..StyledRun::default()
        },
        StyledRun {
            len: 6,
            italic: true,
            ..StyledRun::default()
        },
    ];
    let shaped = shaper.shape(&request(text, &runs, 500.0));
    assert!(
        shaped.fonts.len() >= 2,
        "two cuts were used: {:?}",
        shaped.fonts
    );
    assert!(
        shaped.fonts.iter().any(|f| f.font.italic),
        "an italic cut was resolved: {:?}",
        shaped.fonts
    );
    assert!(
        shaped.fonts.iter().any(|f| f.font.weight.0 >= 600.0),
        "a bold cut was resolved: {:?}",
        shaped.fonts
    );
}

#[cfg(feature = "automerge")]
proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn contracts_hold_for_slices_of_real_text(
        start in 0usize..2000,
        len in 1usize..200,
        width in 30.0f32..600.0,
    ) {
        let shaper = shaper();
        let doc = common::article();
        let mut text = String::new();
        for i in 0..doc.block_count() {
            text.push_str(&doc.block_text(i).unwrap_or_default());
            text.push('\n');
            if text.len() > 4000 {
                break;
            }
        }
        let chars: Vec<char> = text.chars().collect();
        let start = start.min(chars.len().saturating_sub(1));
        let end = (start + len).min(chars.len());
        let slice: String = chars[start..end].iter().collect();
        let runs = [StyledRun::plain(slice.len())];
        check_with(&shaper, &slice, &runs, width);
    }
}

#[test]
fn the_reading_face_answers_its_own_cap_height_below_its_ascent_and_in_scale_with_its_size() {
    let shaper = shaper();
    let at = |size: f32| shaper.line_metrics(size, false, false);
    let (small, large) = (at(20.0), at(40.0));
    let cap = small.cap_height.expect("Noto Serif has an OS/2 cap height");
    assert!(cap > 0.0 && cap < small.ascent, "{small:?}");
    assert!(
        (large.cap_height.unwrap() - 2.0 * cap).abs() < 0.01,
        "{large:?}"
    );
}

#[test]
fn a_block_with_no_text_still_has_metrics_and_a_row() {
    check("", &[], 200.0);
    let shaper = shaper();
    let shaped = shaper.shape(&request("", &[], 200.0));
    assert_eq!(shaped.rows(), 1);
    assert!(shaped.ascent > 0.0 && shaped.descent > 0.0);
}

#[test]
fn a_joined_row_has_the_positions_of_an_unwrapped_one() {
    let shaper = shaper();
    let text = "Supercalifragilistic\u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{00A0}expialidocious";
    let runs = [StyledRun::plain(text.len())];
    let glue = [glue_range(text)];
    let wide = shaper.shape(&ShapeRequest {
        direction: proseframe::model::TextDirection::Auto,
        no_break: &glue,
        ..request(text, &runs, 10_000.0)
    });
    let joined = shaper.shape(&ShapeRequest {
        direction: proseframe::model::TextDirection::Auto,
        no_break: &glue,
        ..request(text, &runs, 90.0)
    });
    let from = text[..glue[0].start].chars().count();
    let to = text[..glue[0].end].chars().count();
    let row = joined
        .fragments
        .iter()
        .find(|f| f.char_range.contains(&from))
        .expect("a row holds the glue run");
    assert!(
        row.char_range.end >= to,
        "the whole glue run is on one row: {:?}",
        row.char_range
    );
    let reference = &wide.fragments[0].xs;
    let base = row.xs[from - row.char_range.start];
    for i in from..=to {
        let x = row.xs[i - row.char_range.start] - base;
        let want = reference[i] - reference[from];
        assert!(
            (x - want).abs() < 0.01,
            "character {i} of the joined row is at {x}, unwrapped it is at {want}"
        );
    }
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
    let spacing = [2.0, 2.0, 9.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0];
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
fn a_runs_features_reach_the_shaping_so_tabular_figures_share_an_advance_and_oldstyle_differ() {
    use proseframe::adapter::front_end::shaper::GlyphIndex;
    use proseframe::view::typography::{FigureSpacing, FontFeatures, Numerals};
    let shaper = shaper();
    let text = "0123456789";
    let shape = |features: FontFeatures| {
        let runs = [StyledRun {
            features,
            ..StyledRun::plain(text.len())
        }];
        shaper.shape(&request(text, &runs, 10_000.0))
    };
    let advances = |features: FontFeatures| -> Vec<f32> {
        let xs = &shape(features).fragments[0].xs;
        xs.windows(2).map(|w| w[1] - w[0]).collect()
    };
    let glyphs = |features: FontFeatures| -> Vec<u32> {
        let shaped = shape(features);
        let line = shaped.paint[0].line.data();
        (0..line.run_len(0))
            .filter_map(|glyph| line.glyph(GlyphIndex { run: 0, glyph }))
            .map(|glyph| glyph.id.0)
            .collect()
    };
    let mut tabular = FontFeatures::default();
    tabular.figure_spacing = Some(FigureSpacing::Tabular);
    let mut proportional = FontFeatures::default();
    proportional.figure_spacing = Some(FigureSpacing::Proportional);
    let mut oldstyle = FontFeatures::default();
    oldstyle.numerals = Some(Numerals::Oldstyle);
    let even = advances(tabular);
    assert!(
        even.iter().all(|advance| (advance - even[0]).abs() < 0.01),
        "tabular: {even:?}"
    );
    let uneven = advances(proportional);
    assert!(
        uneven
            .iter()
            .any(|advance| (advance - uneven[0]).abs() > 0.01),
        "proportional: {uneven:?}"
    );
    assert_ne!(glyphs(oldstyle), glyphs(FontFeatures::default()));
}

#[test]
fn a_right_to_left_run_is_laid_out_from_the_right_with_its_brackets_mirrored() {
    use proseframe::adapter::front_end::shaper::GlyphIndex;
    let shaper = shaper();
    let glyphs = |text: &str, direction| {
        let runs = [StyledRun::plain(text.len())];
        let shaped = shaper.shape(&ShapeRequest {
            direction,
            ..request(text, &runs, f32::MAX)
        });
        let line = shaped.paint[0].line.data();
        let mut out = Vec::new();
        for run in 0..line.runs() {
            for glyph in 0..line.run_len(run) {
                let glyph = line.glyph(GlyphIndex { run, glyph }).unwrap();
                out.push((glyph.byte_index, glyph.x, glyph.id));
            }
        }
        out
    };
    let ltr = proseframe::model::TextDirection::Ltr;
    let rtl = proseframe::model::TextDirection::Rtl;
    let closing = glyphs(")", ltr)[0].2;
    let ran = glyphs(").", rtl);
    assert_eq!(ran.len(), 2, "no glyph for the mark: {ran:?}");
    let x_of = |byte: usize| ran.iter().find(|g| g.0 == byte).unwrap().1;
    assert!(
        x_of(1) < x_of(0),
        "the period is left of the bracket: {ran:?}"
    );
    let opening = glyphs("(", ltr)[0].2;
    let bracket = ran.iter().find(|g| g.0 == 0).unwrap().2;
    assert_eq!(bracket, opening, "drawn mirrored");
    assert_ne!(bracket, closing);
}
