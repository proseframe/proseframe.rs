use std::ops::Range as Chars;

use crate::view::common::geometry;
use crate::view::view_rig::docs::{layout_for, numbered, paragraphs};
use crate::view::view_rig::{ADVANCE, ROW, SHAPER, typography};

use proseframe::engine::{Command, Editor, Granularity, SurfaceConfig};
use proseframe::extension::layout::{Affinity, Anchor, DocumentLayout, LayoutPass};
use proseframe::model::{Block, BlockType, Document, Mark, Range, builtin, testing};
use proseframe::view::Rect;
use proseframe::view::typography::Scaled;

const GAP: f32 = 10.0;
const PROSE: &str = "the quick brown fox jumps over the lazy dog and keeps running far away";
const STEPS: &str = "aaaa bbbb cccc";

type Shape = Vec<(f32, f32, Vec<Chars<usize>>)>;
type WrapCase = (&'static str, f32, &'static [&'static str]);
type EditCase = (&'static str, usize, Command, usize);
type HitCase = (&'static str, (f32, f32), usize);
type BreakCase = (
    &'static str,
    &'static [&'static str],
    Chars<usize>,
    Vec<(Rect, bool)>,
);
type BlocksCase = (&'static str, (usize, usize), Option<(usize, usize)>);

fn laid(doc: &Document, width: f32) -> DocumentLayout {
    let mut layout = layout_for(doc, width);
    layout.layout_all(doc, &SHAPER);
    layout
}

fn shape(layout: &mut DocumentLayout, doc: &Document) -> Shape {
    (0..doc.block_count())
        .map(|block| {
            let rows = layout
                .ensure_block(doc, block, &SHAPER)
                .fragments
                .iter()
                .map(|f| f.char_range.clone())
                .collect();
            (layout.block_top(block), layout.block_height(block), rows)
        })
        .collect()
}

fn row_texts(layout: &mut DocumentLayout, doc: &Document, block: usize) -> Vec<String> {
    let text: Vec<char> = doc.block_text(block).unwrap().chars().collect();
    layout
        .ensure_block(doc, block, &SHAPER)
        .fragments
        .iter()
        .map(|f| text[f.char_range.clone()].iter().collect())
        .collect()
}

fn geometry_holds(layout: &mut DocumentLayout, doc: &Document) -> Result<(), String> {
    geometry::rows_tile(layout, doc, &SHAPER)?;
    geometry::distinct_carets(layout, doc, &SHAPER)?;
    geometry::carets_round_trip(layout, doc, &SHAPER)
}

#[test]
fn blocks_stack_from_the_top_each_as_tall_as_its_rows_plus_the_gap() {
    let doc = paragraphs(&["one", PROSE, "", "four"]);
    let mut layout = laid(&doc, 200.0);
    let rows: Vec<usize> = (0..4)
        .map(|i| layout.block_layout(i).unwrap().rows())
        .collect();
    assert_eq!(rows, [1, 4, 1, 1]);
    let mut top = 0.0;
    for (block, rows) in rows.iter().enumerate() {
        let height = *rows as f32 * ROW + GAP;
        assert_eq!(
            layout.block_bounds(block),
            Rect::new(0.0, top, 200.0, height),
            "block {block}"
        );
        top += height;
    }
    assert_eq!(layout.total_height(), top);
    assert_eq!(layout.content_height(), top - GAP);
    assert_eq!(layout.measured_rows(), 7);
}

#[test]
fn rows_break_after_the_last_space_that_fits_and_inside_a_word_wider_than_the_column() {
    let cases: &[WrapCase] = &[
        ("everything fits", 400.0, &["aaaa bbbb cccc"]),
        ("one word a row", 50.0, &["aaaa ", "bbbb ", "cccc"]),
        ("two words fit", 100.0, &["aaaa bbbb ", "cccc"]),
        (
            "a long word splits",
            30.0,
            &["aaa", "a ", "bbb", "b ", "ccc", "c"],
        ),
    ];
    for (name, width, expected) in cases {
        let doc = paragraphs(&[STEPS]);
        let mut layout = laid(&doc, *width);
        assert_eq!(row_texts(&mut layout, &doc, 0), *expected, "{name}");
        assert_eq!(
            layout.block_height(0),
            expected.len() as f32 * ROW + GAP,
            "{name}"
        );
    }
}

#[test]
fn every_row_fits_the_column_and_every_caret_hits_back_to_itself_at_any_width() {
    let doc = paragraphs(&[
        PROSE,
        "",
        "short",
        "unbreakablewordthatislongerthananyrow end",
    ]);
    for width in [50.0, 130.0, 400.0] {
        let mut layout = laid(&doc, width);
        geometry_holds(&mut layout, &doc).unwrap_or_else(|e| panic!("{width} px: {e}"));
        for block in 0..doc.block_count() {
            let laid_out = layout.block_layout(block).unwrap().clone();
            for f in &laid_out.fragments {
                let ink = f.xs.last().unwrap() - f.xs.first().unwrap();
                assert!(
                    ink <= width + ADVANCE,
                    "{width} px: block {block} row {:?} is {ink} wide",
                    f.char_range
                );
            }
        }
    }
}

#[test]
fn changing_the_width_lays_out_exactly_what_a_fresh_layout_at_that_width_does() {
    let doc = paragraphs(&[PROSE, "short", PROSE]);
    let mut layout = laid(&doc, 400.0);
    let mut heights = Vec::new();
    for width in [400.0, 120.0, 60.0, 120.0, 400.0] {
        layout.set_width(width);
        assert_eq!(layout.width(), width);
        layout.layout_all(&doc, &SHAPER);
        assert_eq!(
            shape(&mut layout, &doc),
            shape(&mut laid(&doc, width), &doc),
            "{width} px"
        );
        heights.push(layout.total_height());
    }
    assert!(heights[0] < heights[1] && heights[1] < heights[2]);
    assert_eq!(heights[1], heights[3]);
    assert_eq!(heights[0], heights[4]);
}

#[test]
fn setting_the_same_width_again_keeps_every_laid_out_block() {
    let doc = paragraphs(&[PROSE, "short"]);
    let mut layout = laid(&doc, 120.0);
    layout.set_width(120.0);
    assert_eq!(layout.layout_all(&doc, &SHAPER), 0);
    layout.set_width(80.0);
    assert_eq!(layout.layout_all(&doc, &SHAPER), 2);
}

#[test]
fn an_edit_lays_out_only_the_blocks_it_touched_and_matches_a_layout_from_scratch() {
    let cases: &[EditCase] = &[
        (
            "typing",
            90,
            Command::InsertText("more words that wrap ".into()),
            1,
        ),
        ("splitting", 90, Command::SplitBlock, 2),
        ("a line break", 90, Command::InsertLineBreak, 1),
        (
            "deleting",
            90,
            Command::DeleteForward(Granularity::Grapheme),
            1,
        ),
        (
            "joining",
            73,
            Command::DeleteBackward(Granularity::Grapheme),
            1,
        ),
    ];
    for (name, pos, command, relaid) in cases {
        let doc = paragraphs(&[PROSE, PROSE, "three", "four", "five", "six"]);
        let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
        let mut layout = laid(editor.document(), 120.0);
        let before = shape(&mut layout, editor.document());
        editor
            .execute(Command::MoveTo {
                pos: *pos,
                extend: false,
            })
            .unwrap();
        editor.execute(command.clone()).unwrap();
        layout.sync(editor.document());
        assert_eq!(layout.block_count(), editor.document().block_count());
        assert_eq!(
            layout.layout_all(editor.document(), &SHAPER),
            *relaid,
            "{name}"
        );
        let after = shape(&mut layout, editor.document());
        assert_ne!(after, before, "{name}");
        assert_eq!(
            after,
            shape(&mut laid(editor.document(), 120.0), editor.document()),
            "{name}"
        );
        geometry_holds(&mut layout, editor.document()).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn only_the_blocks_in_view_are_laid_out_and_the_rest_keep_an_estimate() {
    let doc = numbered(50);
    let mut layout = layout_for(&doc, 400.0);
    assert_eq!(layout.measured_count(), 0);
    assert!(layout.total_height() > 0.0);
    let pass: LayoutPass = layout.layout_visible(&doc, 0.0..100.0, 0.0, &SHAPER);
    assert_eq!(pass.first_block, 0);
    assert!((4..50).contains(&pass.end_block), "{pass:?}");
    assert_eq!(pass.blocks_laid_out, pass.end_block);
    assert_eq!(layout.measured_count(), pass.end_block);
    assert!(layout.block_layout(49).is_none());
    assert_eq!(
        layout
            .layout_visible(&doc, 0.0..100.0, 0.0, &SHAPER)
            .blocks_laid_out,
        0
    );
    assert_eq!(layout.layout_all(&doc, &SHAPER), 50 - pass.end_block);
    assert_eq!(layout.total_height(), 50.0 * (ROW + GAP));
}

#[test]
fn an_empty_document_is_one_row_with_one_caret_and_nothing_to_select() {
    let doc = paragraphs(&[""]);
    let mut layout = laid(&doc, 400.0);
    assert_eq!(layout.block_count(), 1);
    assert_eq!(layout.block_layout(0).unwrap().rows(), 1);
    assert_eq!(layout.content_height(), ROW);
    let caret = Rect::new(0.0, 0.0, 0.0, ROW);
    for affinity in [Affinity::Downstream, Affinity::Upstream] {
        assert_eq!(layout.bounds_for_caret(&doc, 1, affinity, &SHAPER), caret);
    }
    for point in [(-10.0, -10.0), (0.0, 0.0), (200.0, 10.0), (900.0, 900.0)] {
        assert_eq!(
            layout.position_for_point(&doc, point.0, point.1, &SHAPER),
            1,
            "{point:?}"
        );
    }
    assert!(
        layout
            .rects_for_range(&doc, Range::new(1, 1), &SHAPER)
            .is_empty()
    );
    geometry_holds(&mut layout, &doc).unwrap();
}

#[test]
fn a_layout_that_has_seen_no_document_answers_with_nothing() {
    let doc = paragraphs(&["text"]);
    let mut layout = DocumentLayout::new(typography());
    assert_eq!(layout.block_count(), 0);
    assert_eq!(layout.total_height(), 0.0);
    assert_eq!(layout.content_height(), 0.0);
    assert_eq!(layout.locate_position(3), (0, 0));
    assert_eq!(
        layout.bounds_for_position(&doc, 3, &SHAPER),
        Rect::default()
    );
    assert_eq!(
        layout.layout_visible(&doc, 0.0..100.0, 0.0, &SHAPER),
        LayoutPass::default()
    );
    layout.set_width(-5.0);
    assert_eq!(layout.width(), 1.0);
}

#[test]
fn a_point_resolves_to_the_nearest_caret_and_clamps_outside_the_text() {
    let doc = paragraphs(&["hello world", "second"]);
    let mut layout = laid(&doc, 400.0);
    let second = layout.block_top(1) + 5.0;
    let cases: &[HitCase] = &[
        ("above and left of everything", (-50.0, -50.0), 1),
        ("the near half of a letter", (34.0, 10.0), 4),
        ("the far half of a letter", (36.0, 10.0), 5),
        ("left of a row", (-20.0, 10.0), 1),
        ("right of a row", (390.0, 10.0), 12),
        ("the start of the second block", (0.0, second), 13),
        ("inside the second block", (21.0, second), 15),
        ("below everything keeps the column", (20.0, 10_000.0), 15),
        ("below and right of everything", (900.0, 10_000.0), 19),
    ];
    for (name, (x, y), pos) in cases {
        assert_eq!(
            layout.position_for_point(&doc, *x, *y, &SHAPER),
            *pos,
            "{name}"
        );
    }
}

#[test]
fn a_position_at_a_soft_wrap_has_a_caret_on_each_row_chosen_by_affinity() {
    let doc = paragraphs(&[STEPS]);
    let mut layout = laid(&doc, 50.0);
    let wrap = 6;
    let down = layout.caret_row(&doc, wrap, Affinity::Downstream, &SHAPER);
    let up = layout.caret_row(&doc, wrap, Affinity::Upstream, &SHAPER);
    assert_eq!((down.row, down.x, down.y), (1, 0.0, ROW));
    assert_eq!((up.row, up.y), (0, 0.0));
    assert!(up.x >= 4.0 * ADVANCE, "{up:?}");
    assert_eq!(
        layout.bounds_for_position(&doc, wrap, &SHAPER),
        Rect::new(0.0, ROW, 0.0, ROW)
    );
    let (pos, affinity) = layout.hit_test(&doc, 49.0, 5.0, &SHAPER);
    assert_eq!(affinity, Affinity::Upstream);
    assert_eq!(layout.caret_row(&doc, pos, affinity, &SHAPER).row, 0);
    assert_eq!(
        layout.hit_test(&doc, 1.0, ROW + 5.0, &SHAPER),
        (wrap, Affinity::Downstream)
    );
}

#[test]
fn a_selection_is_one_rectangle_a_row_spanning_the_carets_at_its_ends() {
    let doc = paragraphs(&[PROSE, "", "tail"]);
    let mut layout = laid(&doc, 200.0);
    assert_eq!(
        layout.rects_for_range(&doc, Range::new(5, 10), &SHAPER),
        [Rect::new(40.0, 0.0, 50.0, ROW)]
    );
    assert!(
        layout
            .rects_for_range(&doc, Range::new(5, 5), &SHAPER)
            .is_empty()
    );
    let all = layout.rects_for_range(&doc, Range::new(1, doc.len()), &SHAPER);
    let page = Rect::new(0.0, 0.0, 200.0, layout.total_height());
    assert_eq!(all.len(), layout.measured_rows(), "{all:?}");
    for pair in all.windows(2) {
        assert!(pair[1].y >= pair[0].bottom(), "{pair:?}");
    }
    for rect in &all {
        assert!(page.contains_rect(rect), "{rect:?}");
        assert_eq!(rect.height, ROW);
    }
    let first = layout.bounds_for_caret(&doc, 1, Affinity::Downstream, &SHAPER);
    let last = layout.bounds_for_caret(&doc, doc.len(), Affinity::Upstream, &SHAPER);
    assert_eq!((all[0].x, all[0].y), (first.x, first.y));
    let end = all.last().unwrap();
    assert_eq!((end.right(), end.y), (last.x, last.y));
}

#[test]
fn moving_by_rows_keeps_the_goal_column_and_ends_at_the_documents_edges() {
    let doc = paragraphs(&[STEPS, "xy"]);
    let mut layout = laid(&doc, 50.0);
    let down = Affinity::Downstream;
    let mut step = |pos, goal_x, delta| {
        layout
            .move_vertical(&doc, pos, down, goal_x, delta, &SHAPER)
            .0
    };
    assert_eq!(step(3, 20.0, 1), 8);
    assert_eq!(step(3, 20.0, 2), 13);
    assert_eq!(step(8, 20.0, -1), 3);
    assert_eq!(step(13, 40.0, 1), 18);
    assert_eq!(step(18, 40.0, -1), 15);
    assert_eq!(step(3, 20.0, -1), 1);
    assert_eq!(step(17, 0.0, 1), doc.len());
    assert_eq!(step(3, 20.0, 99), doc.len());
}

#[test]
fn a_y_or_a_position_names_its_block_and_an_anchor_survives_a_taller_block_above() {
    let doc = numbered(10);
    let mut editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let mut layout = laid(editor.document(), 100.0);
    let top = layout.block_top(3);
    assert_eq!(layout.block_at_y(-5.0), 0);
    assert_eq!(layout.block_at_y(top + 1.0), 3);
    assert_eq!(layout.block_at_y(1.0e6), 9);
    let start = layout.block_start(4);
    assert_eq!(layout.block_at_position(start + 2), 4);
    assert_eq!(layout.locate_position(start + 2), (4, 1));
    assert_eq!(layout.locate_position(start), (3, 7));

    let anchor = layout.anchor_for(top + 7.0);
    assert_eq!(
        anchor,
        Anchor {
            block: 3,
            offset: 7.0
        }
    );
    editor
        .execute(Command::MoveTo {
            pos: 3,
            extend: false,
        })
        .unwrap();
    editor
        .execute(Command::InsertText("words enough to wrap twice ".into()))
        .unwrap();
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    let moved = layout.block_top(3);
    assert!(moved > top, "{moved} is not below {top}");
    assert_eq!(layout.scroll_for(anchor), moved + 7.0);
}

#[test]
fn a_selection_adds_a_narrow_box_at_each_line_break_it_holds() {
    const WRAPPED: &[&str] = &["Hello world foo", "second", ""];
    const GAPPED: &[&str] = &["ab", "", "cd\nef"];
    let cases: [BreakCase; 4] = [
        (
            "inside one row",
            WRAPPED,
            10..16,
            vec![(Rect::new(30.0, ROW, 60.0, ROW), false)],
        ),
        (
            "up to a block's end and no further",
            WRAPPED,
            13..16,
            vec![(Rect::new(60.0, ROW, 30.0, ROW), false)],
        ),
        (
            "over a block's end into the next",
            WRAPPED,
            15..19,
            vec![
                (Rect::new(80.0, ROW, 10.0, ROW), true),
                (Rect::new(0.0, 50.0, 20.0, ROW), false),
            ],
        ),
        (
            "across an empty paragraph and a hard break",
            GAPPED,
            2..9,
            vec![
                (Rect::new(10.0, 0.0, 10.0, ROW), true),
                (Rect::new(0.0, 30.0, 0.0, ROW), true),
                (Rect::new(0.0, 60.0, 20.0, ROW), true),
                (Rect::new(0.0, 80.0, 10.0, ROW), false),
            ],
        ),
    ];
    for (name, texts, range, expected) in cases {
        let doc = paragraphs(texts);
        let mut layout = laid(&doc, 100.0);
        for range in [
            Range::new(range.start, range.end),
            Range::new(range.end, range.start),
        ] {
            let painted = layout.rects_for_range(&doc, range, &SHAPER);
            assert_eq!(painted.len(), expected.len(), "{name}: {painted:?}");
            for (rect, (letters, line_break)) in painted.iter().zip(&expected) {
                let at = (rect.x, rect.y, rect.height);
                assert_eq!(at, (letters.x, letters.y, letters.height), "{name}");
                let past = rect.width - letters.width;
                let narrow = 0.0 < past && past <= ADVANCE / 2.0;
                assert_eq!(narrow, *line_break, "{name}: {past} past {letters:?}");
                assert!(*line_break || past == 0.0, "{name}: {rect:?}");
            }
        }
    }
}

#[test]
fn a_layout_too_far_behind_or_given_another_document_lays_it_out_again() {
    let mut doc = numbered(10);
    let mut layout = laid(&doc, 400.0);
    for _ in 0..1500 {
        doc.split_block(doc.len() - 1, BlockType::Paragraph)
            .unwrap();
        doc.take_changes();
    }
    let other = paragraphs(&["one", PROSE]);
    for (name, doc) in [("1,500 changes behind", &doc), ("another document", &other)] {
        layout.sync(doc);
        assert_eq!(layout.block_count(), doc.block_count(), "{name}");
        layout.layout_all(doc, &SHAPER);
        assert_eq!(
            shape(&mut layout, doc),
            shape(&mut laid(doc, 400.0), doc),
            "{name}"
        );
    }
}

#[test]
fn text_blocks_for_range_names_the_blocks_whose_text_a_range_covers_without_laying_any_out() {
    let doc = paragraphs(&["Hello world foo", "second block", "", "fourth"]);
    let layout = layout_for(&doc, 100.0);
    let cases: &[BlocksCase] = &[
        ("inside the first block", (1, 3), Some((0, 0))),
        ("the same range reversed", (3, 1), Some((0, 0))),
        ("an empty range", (3, 3), None),
        ("a block marker alone", (16, 17), None),
        ("a marker and the letter after it", (16, 18), Some((1, 1))),
        ("two blocks", (15, 18), Some((0, 1))),
        ("an empty block alone", (29, 31), None),
        ("an empty block between two others", (28, 32), Some((1, 3))),
        ("the whole document", (1, doc.len()), Some((0, 3))),
    ];
    for (name, (start, end), expected) in cases {
        let range = Range::new(*start, *end);
        assert_eq!(layout.text_blocks_for_range(range), *expected, "{name}");
    }
    assert_eq!(layout.measured_count(), 0, "no block was laid out");

    let mut shaped = layout_for(&doc, 100.0);
    for start in 0..doc.len() {
        for end in start + 1..=doc.len().min(start + 9) {
            let range = Range::new(start, end);
            let glyphs = shaped.glyph_rects_for_range(&doc, range, &SHAPER);
            let visited = glyphs.first().zip(glyphs.last());
            assert_eq!(
                layout.text_blocks_for_range(range),
                visited.map(|(first, last)| (first.row.block, last.row.block)),
                "{range:?} against the blocks its glyphs are in"
            );
        }
    }
}

#[test]
fn typography_out_of_its_ranges_lays_out_finite_boxes() {
    let inverted = Scaled {
        fraction: 0.5,
        min: 10.0,
        max: 5.0,
    };
    let unbounded = Scaled {
        fraction: 0.5,
        min: f32::NAN,
        max: f32::NAN,
    };
    assert_eq!(inverted.of(100.0), 5.0, "the max wins");
    assert_eq!(unbounded.of(100.0), 50.0, "a NaN bound is no bound");

    let mut doc = testing::fresh();
    doc.insert(1, "some code here").unwrap();
    doc.set_mark(Range::new(6, 10), &Mark::flag(builtin::CODE), true)
        .unwrap();
    doc.split_block(doc.len(), BlockType::bullet(0)).unwrap();
    doc.insert(doc.len(), "item").unwrap();
    doc.take_changes();
    for (name, gap, inset) in [
        ("inverted", inverted, -1.0),
        ("not a number", unbounded, f32::NAN),
    ] {
        let mut typography = typography();
        typography.list_item_gap = gap;
        typography.code_inset_y = inset;
        let mut layout = DocumentLayout::new(typography);
        layout.set_width(400.0);
        layout.sync(&doc);
        layout.layout_all(&doc, &SHAPER);
        let code = &layout.block_layout(0).unwrap().decorations;
        assert!(!code.is_empty(), "{name}");
        for decoration in code {
            let height = decoration.rect.height;
            assert!(height.is_finite() && height >= 0.0, "{name}: {height}");
        }
        assert!(layout.total_height().is_finite(), "{name}");
    }
}

#[test]
fn a_huge_image_is_clamped_and_the_blocks_after_it_keep_their_own_places() {
    let mut doc = testing::fresh();
    doc.insert(1, "above").unwrap();
    let image = Block::new(builtin::IMAGE)
        .with_attr("src", "x.png")
        .with_attr("height", 1_000_000_000_000_i64);
    doc.split_block(doc.len(), image).unwrap();
    for text in ["one", "two", "three"] {
        doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        doc.insert(doc.len(), text).unwrap();
    }
    doc.take_changes();
    let mut layout = laid(&doc, 400.0);
    assert_eq!(layout.block_layout(1).unwrap().height, 100_000.0);
    let tops: Vec<f32> = (2..5).map(|i| layout.block_top(i)).collect();
    assert!(tops.windows(2).all(|w| w[1] > w[0]), "{tops:?}");
    let (hit, _) = layout.hit_test(&doc, 5.0, tops[1] + 15.0, &SHAPER);
    assert_eq!(doc.block_at(hit).index, 3, "a click on \"two\" lands in it");
}
