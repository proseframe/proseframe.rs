use crate::view::alignment::{ALIGNMENTS, text as words};
use crate::view::common::geometry;
use crate::view::display_case::text as scripts;
use crate::view::hyphens::text as long_words;
use crate::view::proptest_config as props;
use crate::view::view_rig::{SHAPER, typography};
use crate::view::wrap::{Setup, blocks, laid_with, setup};

use proptest::prelude::*;
use proptest::sample::Index;
use proseframe::adapter::front_end::row_glyphs;
use proseframe::model::{Alignment, Document, Mark, Range, TextDirection, builtin};
use proseframe::view::typography::{Hyphens, TextCase, TextSpacing, TextWrap, Typography};

const SLACK: f32 = 0.01;
const SOFT: char = '\u{AD}';
const CASES: [TextCase; 4] = [
    TextCase::None,
    TextCase::Upper,
    TextCase::Lower,
    TextCase::Capitalize,
];
const RUN_MARKS: [&str; 3] = [
    builtin::SUPERSCRIPT,
    builtin::SUBSCRIPT,
    builtin::SMALL_CAPS,
];

type RunMark = (Index, Index, usize);

#[derive(Clone, Debug)]
struct Mix {
    texts: Vec<String>,
    levels: Vec<u8>,
    setup: Setup,
    wrap: TextWrap,
    hyphens: Hyphens,
    body_case: TextCase,
    heading_case: [TextCase; 6],
    direction: TextDirection,
    spacing: TextSpacing,
    marks: Vec<RunMark>,
}

impl Mix {
    fn of(texts: &[&str], width: f32) -> Mix {
        Mix {
            texts: texts.iter().map(|text| (*text).to_owned()).collect(),
            levels: vec![0],
            setup: Setup {
                width,
                first_line: 0.0,
                hang: 0.0,
                alignment: Alignment::Start,
            },
            wrap: TextWrap::Auto,
            hyphens: Hyphens::None,
            body_case: TextCase::None,
            heading_case: [TextCase::None; 6],
            direction: TextDirection::Auto,
            spacing: TextSpacing::default(),
            marks: Vec::new(),
        }
    }

    fn settings(&self) -> Typography {
        let mut t = typography();
        t.heading_sizes = [20.0, 15.0, 12.0, 11.0, 10.0, 9.0];
        t.heading_line_heights = [30.0, 24.0, 20.0, 20.0, 16.0, 14.0];
        t.body_wrap = self.wrap;
        t.heading_wrap = [self.wrap; 6];
        t.balance_row_limit = usize::MAX;
        t.first_line_indent = self.setup.first_line;
        t.indent_openings = true;
        t.justify_stretch_limit = f32::INFINITY;
        t.body_hyphenation.mode = self.hyphens;
        for level in &mut t.heading_hyphenation {
            level.mode = self.hyphens;
        }
        t.body_case = self.body_case;
        t.heading_case = self.heading_case;
        t.body_spacing = self.spacing;
        t.heading_spacing = [self.spacing; 6];
        t
    }

    fn document(&self) -> Document {
        let mut doc = blocks(&self.texts, &self.levels, self.setup.alignment);
        if self.direction != TextDirection::Auto {
            for block in 0..doc.block_count() {
                let info = doc.block(block).unwrap().block;
                doc.set_block_type(block, info.with_attr(builtin::DIR, self.direction))
                    .unwrap();
            }
        }
        for (a, b, which) in &self.marks {
            let range = doc.block(a.index(doc.block_count())).unwrap().range;
            let at = |i: &Index| (range.start + 1 + i.index(range.len())).min(range.end - 1);
            let (a, b) = (at(a), at(b));
            if a != b {
                let mark = Mark::flag(RUN_MARKS[*which]);
                doc.set_mark(Range::new(a.min(b), a.max(b)), &mark, true)
                    .unwrap();
            }
        }
        doc.take_changes();
        doc
    }

    fn draws_each_character_as_typed(&self) -> bool {
        self.body_case == TextCase::None
            && self.heading_case == [TextCase::None; 6]
            && self.direction != TextDirection::Rtl
            && self
                .texts
                .iter()
                .flat_map(|text| text.chars())
                .all(|c| c.is_ascii() || c == SOFT)
    }

    fn check(&self) -> Result<(), String> {
        let doc = self.document();
        let mut layout = laid_with(&doc, self.setup, self.settings(), &SHAPER);
        geometry::rows_tile(&mut layout, &doc, &SHAPER)?;
        geometry::carets_round_trip(&mut layout, &doc, &SHAPER)?;
        if !self.draws_each_character_as_typed() {
            return Ok(());
        }
        if !self.texts.iter().any(|text| text.contains(SOFT)) {
            geometry::distinct_carets(&mut layout, &doc, &SHAPER)?;
        }
        for block in 0..doc.block_count() {
            let laid = layout.block_layout(block).unwrap();
            let chars: Vec<char> = laid.text.chars().collect();
            for (row, frag) in laid.fragments.iter().enumerate() {
                let end = laid.text_x + frag.xs[frag.xs.len() - 1];
                for glyph in row_glyphs(laid, 0.0, row) {
                    if glyph.x >= end - SLACK {
                        continue;
                    }
                    let at = laid.text[..glyph.byte_index].chars().count() - frag.char_range.start;
                    let caret = laid.text_x + frag.xs[at];
                    if (glyph.x - caret).abs() >= SLACK {
                        return Err(format!(
                            "block {block} row {row} paints a glyph at {} where its caret is {caret}",
                            glyph.x
                        ));
                    }
                }
                let drawn = &chars[frag.char_range.clone()];
                let inked = drawn
                    .iter()
                    .rposition(|c| !c.is_whitespace())
                    .map_or(0, |last| last + 1);
                if drawn.len() > 1
                    && drawn.contains(&' ')
                    && frag.xs[inked] > laid.text_width + SLACK
                {
                    return Err(format!(
                        "block {block} row {row} {:?} has a place to break and runs to {} in a column of {}",
                        drawn.iter().collect::<String>(),
                        frag.xs[inked],
                        laid.text_width
                    ));
                }
            }
        }
        Ok(())
    }
}

fn case() -> impl Strategy<Value = TextCase> {
    prop::sample::select(&CASES[..])
}

fn mix() -> impl Strategy<Value = Mix> {
    let text = prop_oneof![3 => words(), 2 => long_words(true), 2 => scripts()];
    let cases = prop_oneof![
        3 => Just((TextCase::None, [TextCase::None; 6])),
        2 => (case(), prop::array::uniform6(case())),
    ];
    let direction = prop_oneof![
        3 => Just(TextDirection::Auto),
        1 => Just(TextDirection::Ltr),
        1 => Just(TextDirection::Rtl),
    ];
    let spacing = prop_oneof![
        Just(TextSpacing::default()),
        (-0.05f32..0.3, 0.0f32..1.0).prop_map(|(letter, word)| TextSpacing { letter, word }),
    ];
    let mark = (any::<Index>(), any::<Index>(), 0..RUN_MARKS.len());
    (
        prop::collection::vec(text, 1..4),
        prop::collection::vec(0u8..4, 1..4),
        setup(ALIGNMENTS.len()),
        prop::sample::select(&[TextWrap::Auto, TextWrap::Balance, TextWrap::Pretty][..]),
        prop::sample::select(&[Hyphens::None, Hyphens::Manual, Hyphens::Auto][..]),
        cases,
        direction,
        spacing,
        prop::collection::vec(mark, 0..4),
    )
        .prop_map(
            |(
                texts,
                levels,
                setup,
                wrap,
                hyphens,
                (body_case, heading_case),
                direction,
                spacing,
                marks,
            )| Mix {
                texts,
                levels,
                setup,
                wrap,
                hyphens,
                body_case,
                heading_case,
                direction,
                spacing,
                marks,
            },
        )
}

proptest! {
    #![proptest_config(props::config(256))]

    #[test]
    fn text_set_with_any_mix_of_typography_keeps_every_geometry_contract_and_paints_each_glyph_where_its_caret_is(
        mix in mix(),
    ) {
        mix.check().map_err(TestCaseError::fail)?;
    }
}

#[test]
fn the_layouts_that_once_broke_a_geometry_contract_keep_them_all() {
    let indented = |first_line: f32, mix: Mix| Mix {
        setup: Setup {
            first_line,
            ..mix.setup
        },
        ..mix
    };
    let hung = |hang: f32, mix: Mix| Mix {
        setup: Setup { hang, ..mix.setup },
        ..mix
    };
    let upper_headings = Mix {
        levels: vec![2],
        heading_case: [TextCase::Upper; 6],
        ..Mix::of(&["", "ﬁ"], 30.0)
    };
    let lower = Mix {
        body_case: TextCase::Lower,
        ..Mix::of(&["AaaaaaAAaaaAaİ"], 73.888_054)
    };
    let cases: [(&str, Mix); 6] = [
        ("an empty paragraph", Mix::of(&[""], 30.0)),
        ("a ligature capitalised in a heading", upper_headings),
        ("a dotted capital I in lower case", lower),
        (
            "an empty paragraph set in further than its column",
            indented(218.614_84, Mix::of(&[""], 20.0)),
        ),
        (
            "two words set in by more than half the column",
            indented(275.145_57, Mix::of(&["aaaaaaaaaaa aaaaaaaa"], 394.950_04)),
        ),
        (
            "rows hung by more than half the column",
            hung(
                450.0,
                Mix::of(&["one two three four five six seven\neight"], 120.0),
            ),
        ),
    ];
    for (name, mix) in cases {
        assert_eq!(mix.check(), Ok(()), "{name}");
    }
}
