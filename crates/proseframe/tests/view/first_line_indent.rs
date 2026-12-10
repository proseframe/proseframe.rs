use crate::view::alignment::{laid_in, text};
use crate::view::proptest_config as props;
use crate::view::view_rig::docs::{nested, paragraphs, table_doc_then};
use crate::view::view_rig::{SHAPER, typography};

use std::rc::Rc;

use proptest::prelude::*;
use proseframe::adapter::front_end::row_glyphs;
use proseframe::extension::layout::{Affinity, DocumentLayout};
use proseframe::extension::node::{Insets, NodeInfo, NodeRef, NodeView};
use proseframe::extension::{BlockParts, MeasureText, Part, PartsBlock};
use proseframe::model::{Block, Document, Range, Schema, builtin};
use proseframe::view::typography::Typography;

const SLACK: f32 = 0.01;

fn indented(indent: f32) -> Typography {
    let mut t = typography();
    t.first_line_indent = indent;
    t.indent_openings = true;
    t
}

fn laid(doc: &Document, width: f32, indent: f32) -> DocumentLayout {
    laid_in(doc, width, indented(indent))
}

fn rows(layout: &DocumentLayout, block: usize) -> Vec<(std::ops::Range<usize>, Vec<f32>)> {
    layout
        .block_layout(block)
        .expect("laid out")
        .fragments
        .iter()
        .map(|f| (f.char_range.clone(), f.xs.clone()))
        .collect()
}

fn shifted(
    rows: Vec<(std::ops::Range<usize>, Vec<f32>)>,
    chars: usize,
    x: f32,
) -> Vec<(std::ops::Range<usize>, Vec<f32>)> {
    rows.into_iter()
        .map(|(range, xs)| {
            (
                range.start + chars..range.end + chars,
                xs.into_iter().map(|v| v + x).collect(),
            )
        })
        .collect()
}

fn block() -> impl Strategy<Value = (&'static str, &'static [&'static str])> {
    prop_oneof![
        4 => Just((builtin::PARAGRAPH, &[][..])),
        2 => Just((builtin::HEADING, &[][..])),
        1 => Just((builtin::HORIZONTAL_RULE, &[][..])),
        1 => Just((builtin::PARAGRAPH, &[builtin::BLOCKQUOTE][..])),
        1 => Just((builtin::CODE_BLOCK, &[][..])),
        1 => Just((builtin::BULLET_ITEM, &[][..])),
    ]
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn the_first_paragraph_and_a_paragraph_after_a_heading_start_flush_and_the_rest_keep_the_indent(
        blocks in prop::collection::vec((block(), "[a-z]{1,9}( [a-z]{1,9}){0,12}"), 1..10),
        width in 40.0f32..400.0,
        indent in 1.0f32..60.0,
    ) {
        let doc = nested(
            Schema::builtin(),
            blocks.iter().map(|((kind, parents), text)| {
                let text = if *kind == builtin::HORIZONTAL_RULE { "" } else { text.as_str() };
                (*kind, *parents, text)
            }),
        );
        let mut openings = indented(indent);
        openings.indent_openings = false;
        let layout = laid_in(&doc, width, openings);
        let every = laid(&doc, width, indent);
        let flush = laid(&doc, width, 0.0);
        let mut opening = true;
        for (block, ((kind, _), _)) in blocks.iter().enumerate() {
            let expected = if opening { &flush } else { &every };
            prop_assert_eq!(rows(&layout, block), rows(expected, block), "block {} ({})", block, kind);
            opening = match *kind {
                builtin::HEADING => true,
                builtin::HORIZONTAL_RULE => opening,
                _ => false,
            };
        }
    }

    #[test]
    fn a_heading_made_or_unmade_anywhere_leaves_the_indents_of_a_fresh_layout(
        blocks in prop::collection::vec((block(), "[a-z]{1,9}( [a-z]{1,9}){0,6}"), 1..10),
        edits in prop::collection::vec((any::<prop::sample::Index>(), any::<bool>()), 1..6),
    ) {
        let mut doc = nested(
            Schema::builtin(),
            blocks.iter().map(|((kind, parents), text)| {
                let text = if *kind == builtin::HORIZONTAL_RULE { "" } else { text.as_str() };
                (*kind, *parents, text)
            }),
        );
        let mut openings = indented(25.0);
        openings.indent_openings = false;
        let mut layout = laid_in(&doc, 200.0, openings.clone());
        for (at, heading) in edits {
            let block = at.index(doc.block_count());
            let info = doc.block(block).unwrap();
            if info.block.parents.is_empty()
                && matches!(info.block.type_name.as_str(), builtin::PARAGRAPH | builtin::HEADING)
            {
                let kind = if heading { builtin::HEADING } else { builtin::PARAGRAPH };
                doc.set_block_type(block, Block::new(kind)).unwrap();
            }
            layout.sync(&doc);
            layout.layout_all(&doc, &SHAPER);
            let fresh = laid_in(&doc, 200.0, openings.clone());
            for block in 0..doc.block_count() {
                prop_assert_eq!(rows(&layout, block), rows(&fresh, block), "block {}", block);
            }
        }
    }

    #[test]
    fn the_first_line_wraps_in_what_the_indent_leaves_and_the_rest_as_a_paragraph_of_its_own(
        text in text(),
        width in 20.0f32..400.0,
        indent in 0.0f32..500.0,
    ) {
        let doc = paragraphs(&[&text]);
        let layout = laid(&doc, width, indent);
        let room = indent.min(width / 2.0);
        let line = text.split('\n').next().unwrap_or_default();
        let (chars, line_chars) = (text.chars().count(), line.chars().count());
        let first_row = rows(&laid(&paragraphs(&[line]), width - room, 0.0), 0).remove(0);
        let after = if first_row.0.end < line_chars {
            Some(first_row.0.end)
        } else {
            (line_chars < chars).then_some(line_chars + 1)
        };
        let mut expected = shifted(vec![first_row], 0, room);
        if let Some(after) = after {
            let rest: String = text.chars().skip(after).collect();
            expected.extend(shifted(rows(&laid(&paragraphs(&[&rest]), width, 0.0), 0), after, 0.0));
        }
        prop_assert_eq!(rows(&layout, 0), expected);
    }

    #[test]
    fn an_indented_paragraph_starts_at_its_indent_takes_a_click_in_it_and_sets_in_only_its_first_row(
        texts in prop::collection::vec(text(), 1..4),
        width in 20.0f32..400.0,
        indent in 0.0f32..500.0,
    ) {
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let doc = paragraphs(&texts);
        let mut layout = laid(&doc, width, indent);
        let room = indent.min(width / 2.0);
        for block in 0..doc.block_count() {
            let start = doc.block(block).unwrap().range.start + 1;
            let caret = layout.bounds_for_caret(&doc, start, Affinity::Downstream, &SHAPER);
            prop_assert!((caret.x - room).abs() < SLACK, "the paragraph starts at the indent");
            for x in [0.0, room / 2.0] {
                let (hit, _) = layout.hit_test(&doc, x, caret.y + caret.height / 2.0, &SHAPER);
                prop_assert_eq!(hit, start, "a click in the indent lands at the paragraph's start");
            }
            let laid = layout.block_layout(block).unwrap();
            for frag in &laid.fragments[1..] {
                prop_assert!(frag.xs[0].abs() < SLACK, "only the first row is set in");
            }
        }
    }
}

#[test]
fn only_paragraphs_of_running_text_take_the_indent() {
    let doc = nested(
        Schema::builtin(),
        [
            (builtin::PARAGRAPH, &[][..], "a paragraph"),
            (builtin::HEADING, &[][..], "a heading"),
            (builtin::CODE_BLOCK, &[][..], "some code"),
            (
                builtin::PARAGRAPH,
                &[builtin::BLOCKQUOTE][..],
                "a quotation",
            ),
            (builtin::BULLET_ITEM, &[][..], "a list item"),
            (
                builtin::PARAGRAPH,
                &[builtin::BULLET_ITEM][..],
                "inside an item",
            ),
        ],
    );
    let layout = laid(&doc, 400.0, 25.0);
    let starts: Vec<f32> = (0..doc.block_count())
        .map(|block| layout.block_layout(block).unwrap().fragments[0].xs[0])
        .collect();
    assert_eq!(starts, [25.0, 0.0, 0.0, 25.0, 0.0, 0.0]);
}

#[test]
fn a_paragraph_in_a_table_cell_takes_no_indent() {
    let (doc, _) = table_doc_then(1, 1, "after the table");
    let layout = laid(&doc, 400.0, 25.0);
    for block in 0..doc.block_count() {
        let laid = layout.block_layout(block).unwrap();
        let in_table = laid.block.parents.iter().any(|p| p == builtin::TABLE);
        let expected = if in_table { 0.0 } else { 25.0 };
        assert_eq!(laid.fragments[0].xs[0], expected, "block {block}");
    }
}

#[test]
fn an_indent_that_is_not_a_positive_length_sets_nothing_in() {
    let doc = paragraphs(&["one two three four five six seven"]);
    let plain = rows(&laid(&doc, 100.0, 0.0), 0);
    for indent in [-30.0, f32::NAN, f32::NEG_INFINITY] {
        assert_eq!(rows(&laid(&doc, 100.0, indent), 0), plain, "{indent}");
    }
    let wide = rows(&laid(&doc, 100.0, f32::INFINITY), 0);
    assert_eq!(wide[0].1[0], 50.0);
}

#[test]
fn the_selection_of_the_first_row_starts_at_the_indent() {
    let doc = paragraphs(&["one two three four five six seven"]);
    let mut layout = laid(&doc, 100.0, 25.0);
    let rects = layout.rects_for_range(&doc, Range::new(1, doc.len()), &SHAPER);
    assert_eq!(rects[0].x, 25.0);
    assert!(rects[1..].iter().all(|rect| rect.x == 0.0));
    let pieces = layout.glyph_rects_for_range(&doc, Range::new(1, doc.len()), &SHAPER);
    assert!(pieces.iter().all(|piece| piece.starts_block));
    assert!(pieces.iter().all(|piece| piece.first_line_left == 25.0));
}

#[test]
fn the_first_row_s_glyphs_are_painted_at_the_indent() {
    let doc = paragraphs(&["one two three four five six seven", "x\ny"]);
    let layout = laid(&doc, 100.0, 25.0);
    for block in 0..doc.block_count() {
        let laid = layout.block_layout(block).unwrap();
        for row in 0..laid.rows() {
            let first = row_glyphs(laid, 0.0, row).next().expect("a glyph");
            let frag = &laid.fragments[row];
            assert_eq!(first.x, laid.text_x + frag.xs[0], "block {block} row {row}");
        }
        let lefts: Vec<f32> = laid.paint.iter().map(|line| laid.line_left(line)).collect();
        assert_eq!(lefts[0], 25.0);
        assert!(lefts[1..].iter().all(|left| *left == 0.0));
    }
}

struct Turns(Vec<usize>);

impl BlockParts for Turns {
    fn parts(&self, _: &PartsBlock<'_>) -> Vec<Part> {
        self.0.iter().map(|&at| Part::at(at, 12.0)).collect()
    }
}

#[test]
fn each_part_of_a_block_takes_the_indent_as_a_paragraph_of_its_own() {
    let turns = [
        "Edith said the ferry left before the tide turned. ",
        "Jules said it waited for the cars. ",
        "Edith did not remember it that way at all.",
    ];
    let joined = turns.concat();
    let doc = paragraphs(&[&joined]);
    let mut layout = DocumentLayout::new(indented(25.0));
    layout.set_width(120.0);
    let starts = [
        0,
        turns[0].chars().count(),
        turns[0].chars().count() + turns[1].chars().count(),
    ];
    layout.set_block_parts("turns", Rc::new(Turns(starts.to_vec())));
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let apart = laid(&paragraphs(&turns), 120.0, 25.0);
    let expected: Vec<_> = (0..turns.len())
        .flat_map(|block| shifted(rows(&apart, block), starts[block], 0.0))
        .collect();
    assert_eq!(rows(&layout, 0), expected);
}

struct Hang(std::cell::Cell<f32>);

impl NodeView for Hang {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::ZERO.with_hanging(self.0.get())
    }
}

fn hung_in(doc: &Document, width: f32, typography: Typography, hang: Rc<Hang>) -> DocumentLayout {
    let mut layout = DocumentLayout::new(typography);
    layout.set_width(width);
    layout.set_node_view(builtin::PARAGRAPH, hang);
    layout.sync(doc);
    layout.layout_all(doc, &SHAPER);
    layout
}

fn hung(doc: &Document, width: f32, hang: f32) -> DocumentLayout {
    hung_in(
        doc,
        width,
        typography(),
        Rc::new(Hang(std::cell::Cell::new(hang))),
    )
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn a_hung_paragraph_s_first_row_keeps_to_the_edge_and_the_rows_under_it_wrap_in_what_the_hang_leaves(
        text in text(),
        width in 20.0f32..400.0,
        hang in 0.0f32..500.0,
    ) {
        let doc = paragraphs(&[&text]);
        let layout = hung(&doc, width, hang);
        let room = hang.min(width / 2.0);
        let line = text.split('\n').next().unwrap_or_default();
        let (chars, line_chars) = (text.chars().count(), line.chars().count());
        let first_row = rows(&laid(&paragraphs(&[line]), width, 0.0), 0).remove(0);
        let after = if first_row.0.end < line_chars {
            Some(first_row.0.end)
        } else {
            (line_chars < chars).then_some(line_chars + 1)
        };
        let mut expected = vec![first_row];
        if let Some(after) = after {
            let rest: String = text.chars().skip(after).collect();
            expected.extend(shifted(rows(&laid(&paragraphs(&[&rest]), width - room, 0.0), 0), after, room));
        }
        prop_assert_eq!(rows(&layout, 0), expected);
    }

    #[test]
    fn a_hung_paragraph_s_first_row_stands_out_the_rest_hang_and_each_row_is_painted_where_it_is_hit(
        texts in prop::collection::vec(text(), 1..4),
        width in 20.0f32..400.0,
        hang in 0.0f32..500.0,
        first_line in 0.0f32..60.0,
    ) {
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let doc = paragraphs(&texts);
        let hang_view = Rc::new(Hang(std::cell::Cell::new(hang)));
        let mut layout = hung_in(&doc, width, indented(first_line), hang_view);
        let room = hang.min(width / 2.0);
        let first_room = if room > 0.0 { 0.0 } else { first_line.min(width / 2.0) };
        for block in 0..doc.block_count() {
            let laid = layout.block_layout(block).unwrap().clone();
            prop_assert!((laid.fragments[0].xs[0] - first_room).abs() < SLACK, "the first row stands out");
            for frag in &laid.fragments[1..] {
                prop_assert!((frag.xs[0] - room).abs() < SLACK, "every other row hangs");
            }
            let top = layout.block_top(block) + laid.text_y;
            for (row, frag) in laid.fragments.iter().enumerate() {
                let y = top + laid.row_top(row) + laid.style.line_height / 2.0;
                let start = doc.block(block).unwrap().range.start + 1 + frag.char_range.start;
                for x in [0.0, frag.xs[0] / 2.0] {
                    let (hit, _) = layout.hit_test(&doc, x, y, &SHAPER);
                    prop_assert_eq!(hit, start, "a click left of row {} lands at its start", row);
                }
                if let Some(glyph) = row_glyphs(&laid, 0.0, row).next() {
                    prop_assert!((glyph.x - (laid.text_x + frag.xs[0])).abs() < SLACK, "row {} is painted where it is hit", row);
                }
            }
        }
    }
}

#[test]
fn a_hang_asked_for_again_lays_the_paragraph_out_as_a_fresh_layout_would() {
    let doc = paragraphs(&[
        "one two three four five six seven eight nine ten",
        "eleven twelve",
    ]);
    let view = Rc::new(Hang(std::cell::Cell::new(10.0)));
    let mut layout = hung_in(&doc, 100.0, typography(), view.clone());
    for hang in [30.0, 0.0, 20.0] {
        view.0.set(hang);
        assert!(layout.invalidate_node_insets(&NodeRef::block(doc.block(0).unwrap().range.start)));
        layout.layout_visible(&doc, 0.0..1000.0, 0.0, &SHAPER);
        layout.layout_all(&doc, &SHAPER);
        assert_eq!(
            rows(&layout, 0),
            rows(&hung(&doc, 100.0, hang), 0),
            "hang {hang}"
        );
        assert_eq!(
            rows(&layout, 1),
            rows(&hung(&doc, 100.0, 10.0), 1),
            "the other paragraph keeps its own"
        );
    }
}

#[test]
fn each_part_of_a_hung_block_hangs_as_a_paragraph_of_its_own() {
    let turns = [
        "Edith said the ferry left before the tide turned. ",
        "Jules said it waited for the cars. ",
    ];
    let joined = turns.concat();
    let doc = paragraphs(&[&joined]);
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(120.0);
    layout.set_node_view(
        builtin::PARAGRAPH,
        Rc::new(Hang(std::cell::Cell::new(18.0))),
    );
    let starts = [0, turns[0].chars().count()];
    layout.set_block_parts("turns", Rc::new(Turns(starts.to_vec())));
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let apart = hung(&paragraphs(&turns), 120.0, 18.0);
    let expected: Vec<_> = (0..turns.len())
        .flat_map(|block| shifted(rows(&apart, block), starts[block], 0.0))
        .collect();
    assert_eq!(rows(&layout, 0), expected);
}
