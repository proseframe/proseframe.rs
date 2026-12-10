use crate::view::alignment::{laid_in, rows_of};
use crate::view::proptest_config as props;
use crate::view::view_rig::{ADVANCE, SHAPER, typography};

use proptest::prelude::*;
use proseframe::adapter::front_end::row_glyphs;
use proseframe::extension::layout::{Affinity, DocumentLayout};
use proseframe::model::{
    Alignment, BlockType, Document, TabKind, TabStop, TabStops, TextDirection, builtin, testing,
};
use proseframe::view::typography::{TabSize, Typography};

const SLACK: f32 = 0.01;
const PIXEL: f32 = 1.0;

fn tabbed_text(hebrew: u32) -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            5 => "[a-z]{1,8}",
            hebrew => "[\u{05D0}-\u{05EA}]{1,6}",
            2 => Just("\t".to_owned()),
            3 => Just(" ".to_owned()),
            1 => Just("\n".to_owned()),
        ],
        0..24,
    )
    .prop_map(|pieces| pieces.concat())
}

fn tabbed(
    texts: &[String],
    direction: TextDirection,
    alignment: Alignment,
    stops: &TabStops,
) -> Document {
    let mut doc = testing::fresh();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        if !text.is_empty() {
            doc.insert(doc.len(), text).unwrap();
        }
    }
    for block in 0..doc.block_count() {
        let mut info = doc
            .block(block)
            .unwrap()
            .block
            .with_attr(builtin::ALIGN, alignment)
            .with_attr(builtin::DIR, direction);
        if !stops.stops().is_empty() {
            info = info.with_attr(builtin::TAB_STOPS, stops);
        }
        doc.set_block_type(block, info).unwrap();
    }
    doc.take_changes();
    doc
}

fn sized(tab_size: TabSize, indent: f32) -> Typography {
    let mut t = typography();
    t.tab_size = tab_size;
    t.first_line_indent = indent;
    t.indent_openings = true;
    t.justify_stretch_limit = f32::INFINITY;
    t
}

fn cell(layout: &mut DocumentLayout, doc: &Document, pos: usize) -> (f32, f32) {
    let a = layout
        .bounds_for_caret(doc, pos, Affinity::Downstream, &SHAPER)
        .x;
    let b = layout
        .bounds_for_caret(doc, pos + 1, Affinity::Upstream, &SHAPER)
        .x;
    (a.min(b), a.max(b))
}

struct Tab {
    from_start_edge: f32,
    width: f32,
}

fn tabs_of(layout: &mut DocumentLayout, doc: &Document, block: usize, rtl: bool) -> Vec<Tab> {
    let first = doc.block(block).unwrap().range.start + 1;
    let chars: Vec<char> = doc.block_text(block).unwrap().chars().collect();
    let laid = layout.ensure_block(doc, block, &SHAPER).clone();
    let left = layout.block_place(block).x + laid.text_x;
    let right = left + laid.text_width;
    chars
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == '\t')
        .map(|(c, _)| {
            let (a, b) = cell(layout, doc, first + c);
            Tab {
                from_start_edge: if rtl { right - a } else { b - left },
                width: b - a,
            }
        })
        .collect()
}

fn ends_on_a_stop(end: f32, stops: &[f32], interval: f32, text_width: f32, width: f32) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() <= SLACK * 10.0;
    let on_grid = interval > 0.0 && {
        let n = (end / interval).round();
        n >= 1.0 && near(end, n * interval)
    };
    on_grid || stops.iter().any(|&s| near(end, s)) || near(end, text_width) || width <= SLACK
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn every_tab_ends_at_a_multiple_of_the_tab_size_from_the_start_edge_or_at_its_rows_end(
        texts in prop::collection::vec(tabbed_text(2), 1..4),
        width in 40.0f32..400.0,
        size in prop_oneof![
            (0.5f32..6.0).prop_map(TabSize::Spaces),
            (2.0f32..60.0).prop_map(TabSize::Length),
        ],
        indent in prop_oneof![Just(0.0f32), 1.0f32..40.0],
        rtl in any::<bool>(),
        justify in any::<bool>(),
    ) {
        let (direction, alignment) = (
            if rtl { TextDirection::Rtl } else { TextDirection::Ltr },
            if justify { Alignment::JustifyAll } else { Alignment::Start },
        );
        let doc = tabbed(&texts, direction, alignment, &TabStops::default());
        let mut layout = laid_in(&doc, width, sized(size, indent));
        let interval = match size {
            TabSize::Spaces(spaces) => spaces * ADVANCE,
            TabSize::Length(length) => length,
        };
        for block in 0..doc.block_count() {
            let text_width = layout.block_layout(block).unwrap().text_width;
            for tab in tabs_of(&mut layout, &doc, block, rtl) {
                prop_assert!(
                    ends_on_a_stop(tab.from_start_edge, &[], interval, text_width, tab.width),
                    "block {} has a tab ending {} from its start edge, {} wide, stops every {} in {}",
                    block, tab.from_start_edge, tab.width, interval, text_width
                );
            }
            if !rtl {
                for (k, row) in rows_of(&layout, block).iter().enumerate() {
                    prop_assert!(row.ink + row.left <= text_width + SLACK, "block {} row {} is {} wide in {}", block, k, row.left + row.ink, text_width);
                }
            }
        }
    }

    #[test]
    fn text_after_a_tab_paints_where_its_caret_is(
        texts in prop::collection::vec(tabbed_text(0), 1..4),
        width in 40.0f32..400.0,
        size in 0.5f32..6.0,
        which in 0usize..4,
    ) {
        let alignment = [Alignment::Start, Alignment::Center, Alignment::End, Alignment::Justify][which];
        let doc = tabbed(&texts, TextDirection::Ltr, alignment, &TabStops::default());
        let mut layout = laid_in(&doc, width, sized(TabSize::Spaces(size), 0.0));
        for block in 0..doc.block_count() {
            let laid = layout.ensure_block(&doc, block, &SHAPER).clone();
            let char_of = |byte: usize| laid.text[..byte].chars().count();
            for frag in &laid.fragments {
                for glyph in row_glyphs(&laid, 0.0, frag.row) {
                    let at = char_of(glyph.byte_index) - frag.char_range.start;
                    prop_assert!(
                        (glyph.x - (laid.text_x + frag.xs[at])).abs() < SLACK,
                        "row {} paints a glyph at {} where its caret is {}",
                        frag.row,
                        glyph.x,
                        laid.text_x + frag.xs[at]
                    );
                }
            }
        }
    }

    #[test]
    fn each_kind_of_stop_places_the_text_after_its_tab_at_the_stop(
        lead in "[a-z]{0,6}",
        segment in "[a-z0-9]{0,5}(\\.[0-9]{1,3})?",
        kind in 0usize..4,
        gap in 1.0f32..200.0,
    ) {
        let kind = [TabKind::Start, TabKind::Center, TabKind::End, TabKind::Decimal][kind];
        let lead_width = lead.chars().count() as f32 * ADVANCE;
        let width = segment.chars().count() as f32 * ADVANCE;
        let position = lead_width + gap + width;
        let stops = TabStops::from(vec![TabStop { position, kind }]);
        let text = format!("{lead}\t{segment}");
        let doc = tabbed(&[text], TextDirection::Ltr, Alignment::Start, &stops);
        let mut layout = laid_in(&doc, 1000.0, sized(TabSize::Spaces(8.0), 0.0));
        let left = layout.block_place(0).x + layout.ensure_block(&doc, 0, &SHAPER).text_x;
        let from_start = |x: f32| x - left;
        let first = doc.block(0).unwrap().range.start + 1;
        let after = first + lead.chars().count() + 1;
        let starts = from_start(layout.bounds_for_caret(&doc, after, Affinity::Downstream, &SHAPER).x);
        let ends = starts + width;
        let point = segment.find('.').map(|byte| {
            let c = segment[..byte].chars().count();
            from_start(layout.bounds_for_caret(&doc, after + c, Affinity::Downstream, &SHAPER).x)
        });
        let at = match kind {
            TabKind::Start => starts,
            TabKind::Center => (starts + ends) / 2.0,
            TabKind::Decimal => point.unwrap_or(ends),
            _ => ends,
        };
        prop_assert!((at - position).abs() <= PIXEL, "{:?} stop at {} puts {:?} at {}", kind, position, segment, at);
    }
}

#[test]
fn a_tab_size_given_as_a_length_puts_the_stops_that_many_pixels_apart_at_any_font_size() {
    for body_size in [12.0, 16.0, 32.0] {
        let doc = tabbed(
            &["ab\tc\td".to_owned()],
            TextDirection::Ltr,
            Alignment::Start,
            &TabStops::default(),
        );
        let mut t = sized(TabSize::Length(37.0), 0.0);
        t.body_size = body_size;
        let mut layout = laid_in(&doc, 1000.0, t);
        let ends: Vec<f32> = tabs_of(&mut layout, &doc, 0, false)
            .iter()
            .map(|tab| tab.from_start_edge)
            .collect();
        assert!(
            ends.len() == 2 && (ends[0] - 37.0).abs() <= SLACK && (ends[1] - 74.0).abs() <= SLACK,
            "at {body_size} px the tabs end {ends:?} from the start edge"
        );
    }
}

#[test]
fn a_block_s_stored_hanging_indent_is_a_stop_for_its_first_row_s_tab_and_its_other_rows_start_there()
 {
    let mut doc = tabbed(
        &[
            "00:01\tAda\tthe ferry left before the tide turned and the cars waited on the quay"
                .to_owned(),
        ],
        TextDirection::Ltr,
        Alignment::Start,
        &TabStops::from(vec![TabStop {
            position: 60.0,
            kind: TabKind::Start,
        }]),
    );
    let block = doc.block(0).unwrap().block.with_attr(
        builtin::HANGING_INDENT,
        &proseframe::model::HangingIndent::from(150.0),
    );
    doc.set_block_type(0, block).unwrap();
    doc.take_changes();
    let mut layout = laid_in(&doc, 400.0, sized(TabSize::Length(48.0), 0.0));
    let ends: Vec<f32> = tabs_of(&mut layout, &doc, 0, false)
        .iter()
        .map(|tab| tab.from_start_edge)
        .collect();
    assert!(
        ends.len() == 2 && (ends[0] - 60.0).abs() <= SLACK && (ends[1] - 150.0).abs() <= SLACK,
        "the tabs end {ends:?} from the start edge"
    );
    let laid = layout.block_layout(0).unwrap();
    assert!(laid.fragments.len() > 1, "the speech wraps");
    for frag in &laid.fragments[1..] {
        assert!(
            (frag.xs[0] - 150.0).abs() <= SLACK,
            "a wrapped row starts at {}",
            frag.xs[0]
        );
    }
}
