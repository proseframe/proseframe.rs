use crate::view::alignment::laid_in;
use crate::view::proptest_config as props;
use crate::view::view_rig::docs::paragraphs;
use crate::view::view_rig::{ADVANCE, typography};

use proptest::prelude::*;
use proseframe::adapter::front_end::row_glyphs;
use proseframe::model::{Document, Mark, Range, builtin};
use proseframe::view::typography::Typography;

const SLACK: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Baseline,
    Super,
    Sub,
    SmallCaps,
}

fn marked(pieces: &[(String, Place)]) -> Document {
    let text: String = pieces.iter().map(|(text, _)| text.as_str()).collect();
    let mut doc = paragraphs(&[&text]);
    let mut at = 1;
    for (text, place) in pieces {
        let end = at + text.chars().count();
        let mark = match place {
            Place::Baseline => None,
            Place::Super => Some(builtin::SUPERSCRIPT),
            Place::Sub => Some(builtin::SUBSCRIPT),
            Place::SmallCaps => Some(builtin::SMALL_CAPS),
        };
        if let Some(mark) = mark
            && end > at
        {
            doc.set_mark(Range::new(at, end), &Mark::flag(mark), true)
                .unwrap();
        }
        at = end;
    }
    doc
}

fn places(pieces: &[(String, Place)]) -> Vec<(Place, char)> {
    pieces
        .iter()
        .flat_map(|(text, place)| text.chars().map(move |ch| (*place, ch)))
        .collect()
}

fn piece() -> impl Strategy<Value = (String, Place)> {
    (
        "[a-zA-Z]{1,8}( [a-z]{1,6})?",
        prop_oneof![
            3 => Just(Place::Baseline),
            1 => Just(Place::Super),
            1 => Just(Place::Sub),
            1 => Just(Place::SmallCaps),
        ],
    )
}

fn script((place, ch): (Place, char), typography: &Typography) -> Option<(f32, f32)> {
    match place {
        Place::Baseline => None,
        Place::Super => Some((typography.superscript.scale, typography.superscript.shift)),
        Place::Sub => Some((typography.subscript.scale, typography.subscript.shift)),
        Place::SmallCaps => ch.is_lowercase().then_some((typography.small_caps, 0.0)),
    }
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn a_raised_lowered_or_small_capital_run_is_set_smaller_and_the_text_around_it_is_not(
        pieces in prop::collection::vec(piece(), 1..8),
        scale in 0.4f32..1.0,
        shift in 0.1f32..0.5,
    ) {
        let doc = marked(&pieces);
        let mut t = typography();
        t.superscript.scale = scale;
        t.superscript.shift = shift;
        t.subscript.scale = scale;
        t.subscript.shift = -shift;
        t.small_caps = scale;
        let layout = laid_in(&doc, 10_000.0, t.clone());
        let laid = layout.block_layout(0).expect("laid out");
        let size = laid.style.font_size;
        let row = &laid.fragments[0];
        let glyphs: Vec<_> = row_glyphs(laid, 0.0, 0).collect();
        let baseline = laid.baseline_y(0.0, 0);
        for (i, place) in places(&pieces).into_iter().enumerate() {
            let (scale, shift) = script(place, &t).unwrap_or((1.0, 0.0));
            let advance = row.xs[i + 1] - row.xs[i];
            prop_assert!((advance - ADVANCE * scale).abs() < SLACK, "char {} ({:?}) advances {}", i, place, advance);
            let glyph = glyphs[i];
            prop_assert!((glyph.font_size - size * scale).abs() < SLACK, "char {} ({:?}) is drawn at {}", i, place, glyph.font_size);
            prop_assert!((glyph.y - (baseline - size * shift)).abs() < SLACK, "char {} ({:?}) sits at {}", i, place, glyph.y);
        }
    }

}

#[test]
fn superscript_and_subscript_exclude_each_other() {
    let mut doc = paragraphs(&["H2O"]);
    let all = Range::new(1, 4);
    doc.set_mark(all, &Mark::flag(builtin::SUBSCRIPT), true)
        .unwrap();
    doc.set_mark(all, &Mark::flag(builtin::SUPERSCRIPT), true)
        .unwrap();
    let marks: Vec<String> = doc.block_runs(0).unwrap()[0]
        .formatting
        .iter()
        .map(|mark| mark.name.clone())
        .collect();
    assert_eq!(marks, [builtin::SUPERSCRIPT]);
}
