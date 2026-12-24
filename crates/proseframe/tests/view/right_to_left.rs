use crate::support::{paragraphs, schema_with_atoms};
use crate::view::alignment::{ALIGNMENTS, aligned, laid_in};
use crate::view::common::Laid;
use crate::view::common::geometry;
use crate::view::common::right_to_left::{ARABIC, HEBREW, MIXED, MIXED_RTL_BASE, long_hebrew};
use crate::view::proptest_config as props;
use crate::view::view_rig::docs::{document, layout_for};
use crate::view::view_rig::{SHAPER, typography};

use std::cell::RefCell;

use proptest::prelude::*;
use proseframe::adapter::front_end::shaper::{
    LineMetrics, LineShape, ShapeRequest, ShapedMarker, ShapedText, line_fragments,
};
use proseframe::extension::PointerInput;
use proseframe::extension::layout::{Affinity, DocumentLayout};
use proseframe::extension::shaper::{GlyphDetail, Shaper};
use proseframe::model::{Alignment, BlockType, Document, Payload, TextDirection, builtin, testing};
use proseframe::view::test_host::TestHost;
use proseframe::view::theme::Color;
use unicode_bidi::{BidiInfo, Level, get_base_direction_full};

use TextDirection::{Auto, Ltr, Rtl};

const JOINED: &str = "abcשלום";
const COLUMN: f32 = 420.0;
const ROW: f32 = 20.0;
const NEXT_BLOCK: f32 = 30.0;

pub(super) fn directed(
    texts: &[String],
    direction: TextDirection,
    alignment: Alignment,
) -> Document {
    let mut doc = aligned(texts, alignment);
    for block in 0..doc.block_count() {
        let info = doc.block(block).unwrap().block;
        doc.set_block_type(block, info.with_attr(builtin::DIR, direction))
            .unwrap();
    }
    doc.take_changes();
    doc
}

pub(super) fn cell(layout: &mut DocumentLayout, doc: &Document, pos: usize) -> (f32, f32) {
    let lead = layout.bounds_for_caret(doc, pos, Affinity::Downstream, &SHAPER);
    let trail = layout.bounds_for_caret(doc, pos + 1, Affinity::Upstream, &SHAPER);
    (lead.x.min(trail.x), lead.x.max(trail.x))
}

fn host(texts: &[&str], direction: TextDirection, column: f32) -> TestHost {
    let texts: Vec<String> = texts.iter().map(|t| (*t).to_owned()).collect();
    let mut host = TestHost::new(directed(&texts, direction, Alignment::Start));
    host.size = (column + 2.0 * TestHost::typography().padding, 600.0);
    host.draw();
    host
}

fn caret(host: &mut TestHost) -> (f32, f32) {
    let bar = host.prepare().decorations.caret.expect("a caret is drawn");
    (bar.x + bar.width / 2.0, bar.y)
}

fn drag(host: &mut TestHost, from: f32, to: f32, row: usize) {
    let y = row as f32 * ROW + ROW / 2.0;
    host.pointer(PointerInput::down((from, y)));
    if to != from {
        host.pointer(PointerInput::moved((to, y), true));
    }
    host.pointer(PointerInput::up((to, y)));
}

fn click(host: &mut TestHost, x: f32, row: usize) {
    drag(host, x, x, row);
}

fn text(host: &TestHost) -> String {
    host.editor.document().block_text(0).unwrap()
}

fn drawn(host: &mut TestHost) -> (String, f32) {
    let letters: Vec<char> = text(host).chars().collect();
    let mut cells: Vec<(f32, char)> = letters
        .iter()
        .enumerate()
        .map(|(i, c)| (cell(&mut host.layout, host.editor.document(), 1 + i).0, *c))
        .collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    let left = cells.first().map_or(0.0, |c| c.0);
    (cells.into_iter().map(|c| c.1).collect(), left)
}

#[test]
fn letters_are_drawn_in_their_own_reading_order_from_the_side_the_paragraph_starts_on() {
    let cases: [(&str, TextDirection, &str, f32); 9] = [
        (MIXED, Auto, "abc םולש def", 0.0),
        (MIXED_RTL_BASE, Auto, "םלוע abc םולש", 290.0),
        ("מחיר 123 שקל", Auto, "לקש 123 ריחמ", 300.0),
        ("123 שלום", Auto, "םולש 123", 340.0),
        ("שלום.", Ltr, "םולש.", 0.0),
        ("שלום.", Auto, ".םולש", 370.0),
        ("abc.", Rtl, ".abc", 380.0),
        ("abc.", Auto, "abc.", 0.0),
        (ARABIC, Ltr, "ملاعلاب ابحرم", 0.0),
    ];
    for (text, direction, shown, left) in cases {
        let mut host = host(&[text], direction, COLUMN);
        assert_eq!(
            drawn(&mut host),
            (shown.to_owned(), left),
            "{text} {direction:?}"
        );
    }
    for (direction, x) in [(Auto, 0.0), (Ltr, 0.0), (Rtl, COLUMN)] {
        let mut host = host(&[""], direction, COLUMN);
        assert_eq!(
            caret(&mut host).0,
            x,
            "an empty paragraph set {direction:?}"
        );
    }
}

#[test]
fn left_and_right_step_the_caret_one_letter_across_the_screen_and_stop_on_both_sides_of_a_direction_change()
 {
    let cases: [(&str, &str, &str, &str); 2] = [
        (MIXED, "right", "left", "2 3 4 5 8 7 6 5 10 11 12 13"),
        (
            MIXED_RTL_BASE,
            "left",
            "right",
            "2 3 4 5 6 8 7 6 10 11 12 13 14",
        ),
    ];
    for (text, key, back, stops) in cases {
        let mut host = host(&[text], Auto, COLUMN);
        let step = if key == "right" { 10.0 } else { -10.0 };
        let start = caret(&mut host).0;
        let mut walked = Vec::new();
        for i in 1..=stops.split(' ').count() {
            host.key(key);
            walked.push(host.selection().1.to_string());
            assert_eq!(
                caret(&mut host).0,
                start + step * i as f32,
                "{key} in {text}"
            );
        }
        assert_eq!(walked.join(" "), stops, "{key} through {text}");
        let end = caret(&mut host).0;
        host.key(key);
        assert_eq!(caret(&mut host).0, end, "{key} at the end of {text} stays");
        for i in 1..=walked.len() {
            host.key(back);
            assert_eq!(
                caret(&mut host).0,
                end - step * i as f32,
                "{back} in {text}"
            );
        }
        assert_eq!(host.selection(), (1, 1), "{back} ends where {text} starts");
    }
}

#[test]
fn an_arrow_leaves_a_paragraph_from_the_edge_it_reached_and_enters_the_next_at_the_edge_it_comes_from()
 {
    let cases: [([&str; 2], TextDirection, &str, &str, &str); 3] = [
        (
            [JOINED, "next"],
            Auto,
            "right",
            "left",
            "0 10 20 30 40 50 60 70 | 0 10 20 30 40 40",
        ),
        (
            ["next", JOINED],
            Auto,
            "right",
            "left",
            "0 10 20 30 40 | 0 10 20 30 40 50 60 70 70",
        ),
        (
            ["abc", "def"],
            Rtl,
            "left",
            "right",
            "420 410 400 390 | 420 410 400 390 390",
        ),
    ];
    for (texts, direction, key, back, stops) in cases {
        let mut host = host(&texts, direction, COLUMN);
        let rows: Vec<Vec<f32>> = stops
            .split(" | ")
            .map(|row| row.split(' ').map(|x| x.parse().unwrap()).collect())
            .collect();
        let mut want: Vec<(f32, f32)> = rows
            .iter()
            .enumerate()
            .flat_map(|(block, xs)| xs.iter().map(move |x| (*x, block as f32 * NEXT_BLOCK)))
            .collect();
        click(&mut host, want[0].0, 0);
        for (key, last) in [(key, "stays at the end"), (back, "stays at the start")] {
            let mut walked = vec![caret(&mut host)];
            while walked.len() < want.len() {
                host.key(key);
                walked.push(caret(&mut host));
            }
            assert_eq!(walked, want, "{key} through {texts:?}, which {last}");
            want.pop();
            want.reverse();
            want.push(*want.last().unwrap());
        }
    }
}

#[test]
fn the_arrows_walk_a_wrapped_right_to_left_paragraph_leftward_along_each_row_and_then_down() {
    let text = long_hebrew(8);
    let mut host = host(&[&text], Auto, 120.0);
    let mut at = caret(&mut host);
    assert_eq!(at, (120.0, 0.0), "the paragraph starts at the top right");
    for pos in 2..=text.chars().count() + 1 {
        host.key("left");
        let next = caret(&mut host);
        assert_eq!(host.selection(), (pos, pos));
        assert!(
            (next.1 == at.1 && next.0 < at.0) || (next.1 > at.1 && next.0 == 120.0),
            "left from {at:?} went to {next:?}"
        );
        at = next;
    }
    let cases: [(&str, usize, (f32, f32)); 6] = [
        ("down", 22, (100.0, 40.0)),
        ("up", 3, (100.0, 0.0)),
        ("home", 11, (120.0, 20.0)),
        ("cmd-right", 11, (120.0, 20.0)),
        ("end", 19, (40.0, 20.0)),
        ("cmd-left", 19, (40.0, 20.0)),
    ];
    for (key, pos, place) in cases {
        click(&mut host, 102.0, 1);
        assert_eq!(host.selection(), (13, 13));
        host.key(key);
        assert_eq!(
            (host.selection().1, caret(&mut host)),
            (pos, place),
            "{key}"
        );
    }
}

#[test]
fn selecting_word_and_row_edge_keys_move_through_the_text_with_left_and_right_read_by_the_paragraph()
 {
    let cases: [(&str, f32, f32, &str); 10] = [
        (
            MIXED,
            72.0,
            72.0,
            "shift-left 6-5, shift-right 6-7, alt-shift-right 6-9",
        ),
        (
            MIXED,
            72.0,
            72.0,
            "alt-left 5-5, alt-right 9-9, shift-home 6-1, shift-end 6-13",
        ),
        (
            MIXED,
            72.0,
            72.0,
            "cmd-left 1-1, cmd-right 13-13, home 1-1, end 13-13",
        ),
        (MIXED, 12.0, 62.0, "left 2-2, right 7-7"),
        (MIXED, 62.0, 12.0, "left 2-2, right 7-7"),
        (
            MIXED_RTL_BASE,
            342.0,
            342.0,
            "shift-left 6-7, shift-right 6-5, alt-shift-right 6-1",
        ),
        (
            MIXED_RTL_BASE,
            342.0,
            342.0,
            "alt-left 9-9, alt-right 1-1, shift-home 6-1",
        ),
        (
            MIXED_RTL_BASE,
            342.0,
            342.0,
            "cmd-left 14-14, cmd-right 1-1, home 1-1, end 14-14",
        ),
        (
            MIXED_RTL_BASE,
            352.0,
            408.0,
            "left 7-7, right 2-2, shift-end 7-14",
        ),
        (MIXED_RTL_BASE, 408.0, 352.0, "left 7-7, right 2-2"),
    ];
    for (text, from, to, keys) in cases {
        for (key, want) in keys.split(", ").map(|case| case.split_once(' ').unwrap()) {
            let mut host = host(&[text], Auto, COLUMN);
            drag(&mut host, from, to, 0);
            let before = host.selection();
            host.key(key);
            let (anchor, head) = host.selection();
            assert_eq!(
                format!("{anchor}-{head}"),
                want,
                "{key} from {before:?} in {text}"
            );
        }
    }
}

#[test]
fn a_click_puts_the_caret_on_the_nearer_edge_of_the_letter_under_the_pointer() {
    let cases: [(&str, TextDirection, &str); 3] = [
        (
            MIXED,
            Auto,
            "7>2@10 27>4@30 52>8@50 72>6@70 77>5@80 87>10@90 300>13@120",
        ),
        (HEBREW, Auto, "2>14@290 293>14@290 412>2@410 418>1@420"),
        (ARABIC, Ltr, "2>14@0 7>13@10 127>1@130 300>1@130"),
    ];
    for (text, direction, clicks) in cases {
        let mut host = host(&[text], direction, COLUMN);
        for want in clicks.split(' ') {
            let x = want.split_once('>').unwrap().0;
            click(&mut host, x.parse().unwrap(), 0);
            let landed = format!("{x}>{}@{}", host.selection().1, caret(&mut host).0);
            assert_eq!(landed, want, "a click in {text}");
        }
    }
}

#[test]
fn a_selection_across_a_direction_change_is_one_stretch_of_text_drawn_as_a_piece_per_run() {
    let mut host = host(&[MIXED], Auto, COLUMN);
    let pieces = |host: &mut TestHost| -> Vec<(f32, f32)> {
        let selection = host.prepare().decorations.selection;
        selection.iter().map(|r| (r.x, r.width)).collect()
    };
    let chosen = |host: &TestHost| -> String {
        let (from, to) = host.selection();
        text(host).chars().skip(from - 1).take(to - from).collect()
    };

    drag(&mut host, 12.0, 62.0, 0);
    assert_eq!(chosen(&host), "bc של");
    assert_eq!(pieces(&mut host), [(10.0, 30.0), (60.0, 20.0)]);

    let mut press = PointerInput::down((95.0, 10.0));
    press.modifiers.shift = true;
    host.pointer(press);
    assert_eq!(chosen(&host), "bc שלום d");
    assert_eq!(pieces(&mut host), [(10.0, 90.0)]);
}

#[test]
fn a_typed_letter_goes_in_at_the_caret_and_the_caret_stays_beside_it_where_the_direction_changes() {
    let cases: [(&str, f32, &str, &str, &[f32]); 7] = [
        (JOINED, 28.0, "de", "abcdeשלום", &[40.0, 50.0]),
        (JOINED, 28.0, "אב", "abcאבשלום", &[70.0, 70.0]),
        (JOINED, 68.0, "אב", "abcאבשלום", &[70.0, 70.0]),
        (JOINED, 32.0, "de", "abcשלוםde", &[80.0, 90.0]),
        (JOINED, 32.0, "אב", "abcשלוםאב", &[30.0, 30.0]),
        ("", 0.0, "שa", "שa", &[410.0, 410.0]),
        ("", 0.0, "aש", "aש", &[10.0, 10.0]),
    ];
    for (start, x, typed, want, carets) in cases {
        let mut host = host(&[start], Auto, COLUMN);
        click(&mut host, x, 0);
        let seen: Vec<f32> = typed
            .chars()
            .map(|letter| {
                assert!(host.type_text(&letter.to_string()));
                caret(&mut host).0
            })
            .collect();
        assert_eq!(
            (text(&host).as_str(), &seen[..]),
            (want, carets),
            "{typed} at {x} in {start}"
        );
    }
}

#[test]
fn a_screen_reader_gets_a_mixed_row_as_runs_that_each_read_one_way_with_the_text_in_its_own_order()
{
    let cases: [(&str, &[(&str, bool)]); 3] = [
        (MIXED, &[("abc ", false), ("שלום", true), (" def", false)]),
        (
            MIXED_RTL_BASE,
            &[("שלום ", true), ("abc", false), (" עולם", true)],
        ),
        (HEBREW, &[(HEBREW, true)]),
    ];
    for (text, want) in cases {
        let mut host = host(&[text], Auto, COLUMN);
        let runs = host.a11y_snapshot().runs;
        let heard: Vec<(&str, bool)> = runs
            .iter()
            .map(|run| (run.value.trim_end_matches('\n'), run.right_to_left))
            .collect();
        assert_eq!(heard, want, "{text}");
    }
}

fn selection_paints_its_letters_and_its_breaks(
    layout: &mut DocumentLayout,
    doc: &Document,
    selected: std::ops::Range<usize>,
) -> Result<(), String> {
    const SLACK: f32 = 0.01;
    let range = proseframe::model::Range::new(selected.start, selected.end);
    let painted = layout.rects_for_range(doc, range, &SHAPER);
    for block in 0..doc.block_count() {
        let first = doc.block(block).unwrap().range.start + 1;
        let laid = layout.ensure_block(doc, block, &SHAPER).clone();
        let top = layout.block_place(block).y + laid.text_y;
        for row in &laid.fragments {
            let y = top + laid.row_top(row.row);
            let on_row = painted.iter().filter(|r| (r.y - y).abs() <= SLACK);
            let on_row: Vec<(f32, f32)> = on_row.map(|r| (r.x, r.right())).collect();
            let letters = row.char_range.clone().map(|c| first + c);
            let letters: Vec<(f32, f32)> = letters
                .filter(|pos| selected.contains(pos))
                .map(|pos| cell(layout, doc, pos))
                .collect();
            let bare = letters.iter().find(|(a, b)| {
                !on_row
                    .iter()
                    .any(|(x, right)| *x <= a + SLACK && b - SLACK <= *right)
            });
            if let Some(bare) = bare {
                return Err(format!(
                    "block {block} row {}: {bare:?} is not in {on_row:?}",
                    row.row
                ));
            }
            let width = |spans: &[(f32, f32)]| spans.iter().map(|(a, b)| b - a).sum::<f32>();
            let past = width(&on_row) - width(&letters);
            let ends_block = row.char_range.end == laid.char_count && block + 1 < doc.block_count();
            let holds_break =
                (row.hard_break || ends_block) && selected.contains(&(first + row.char_range.end));
            let narrow = SLACK < past && past <= laid.style.font_size / 2.0;
            let as_selected = (holds_break && narrow) || (!holds_break && past.abs() <= SLACK);
            if !as_selected {
                return Err(format!(
                    "block {block} row {}: {past} is painted past the letters, line break: {holds_break}",
                    row.row
                ));
            }
        }
    }
    Ok(())
}

type Glyphs = &'static [(usize, f32)];

const CORETEXT: [(&str, Glyphs, f32); 3] = [
    (
        HEBREW,
        &[
            (22, 0.000),
            (20, 9.008),
            (18, 14.125),
            (17, 24.430),
            (15, 28.875),
            (13, 40.086),
            (11, 48.617),
            (9, 53.734),
            (8, 63.344),
            (6, 67.789),
            (4, 79.000),
            (2, 84.117),
            (0, 92.648),
        ],
        104.109,
    ),
    (
        ARABIC,
        &[
            (23, 0.000),
            (21, 6.510),
            (19, 10.235),
            (17, 14.915),
            (15, 21.700),
            (13, 25.425),
            (11, 30.105),
            (10, 34.850),
            (8, 39.295),
            (6, 43.975),
            (4, 48.720),
            (2, 57.089),
            (0, 63.613),
        ],
        70.637,
    ),
    (
        MIXED,
        &[
            (0, 0.000),
            (1, 8.898),
            (2, 17.797),
            (3, 25.797),
            (10, 30.242),
            (8, 41.453),
            (6, 46.570),
            (4, 55.102),
            (12, 66.562),
            (13, 71.008),
            (14, 79.906),
            (15, 88.805),
        ],
        93.250,
    ),
];

#[derive(Default)]
struct Recorded {
    labels: RefCell<Vec<String>>,
}

impl Shaper for Recorded {
    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        let mut shaped = SHAPER.shape(request);
        if let Some((text, glyphs, width)) = CORETEXT.iter().find(|s| s.0 == request.text) {
            let line = LineShape {
                text,
                glyphs: glyphs.to_vec(),
                width: *width,
                boundaries: Vec::new(),
            };
            shaped.fragments = line_fragments(line, 0, 0, &mut 0, false);
        }
        shaped
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> ShapedMarker {
        self.labels.borrow_mut().push(text.to_owned());
        SHAPER.shape_label(text, family, font_size, color)
    }

    fn glyph_detail(&self) -> GlyphDetail {
        SHAPER.glyph_detail()
    }

    fn line_metrics(&self, font_size: f32, bold: bool, mono: bool) -> LineMetrics {
        SHAPER.line_metrics(font_size, bold, mono)
    }
}

#[test]
fn text_set_as_macos_shapes_it_gives_every_letter_a_caret_an_arrow_stop_and_a_box_of_its_own() {
    let shaper = Recorded::default();
    for (text, _, width) in CORETEXT {
        let letters = text.chars().count();
        let mut host = TestHost::with(
            paragraphs(&[text]),
            TestHost::typography(),
            Recorded::default(),
        );
        host.draw();
        let doc = host.editor.document();
        let xs = host.layout.ensure_block(doc, 0, &shaper).fragments[0]
            .xs
            .clone();
        assert_eq!(xs.len(), letters + 1, "{text}");
        assert!((xs[letters] - xs[0] - width).abs() < 0.01, "{text}: {xs:?}");
        geometry::distinct_carets(&mut host.layout, doc, &shaper).unwrap();
        geometry::carets_round_trip(&mut host.layout, doc, &shaper).unwrap();

        let leftward = get_base_direction_full(text) == unicode_bidi::Direction::Rtl;
        let key = if leftward { "left" } else { "right" };
        let mut at = caret(&mut host).0;
        for step in 1..=letters {
            host.key(key);
            let next = caret(&mut host).0;
            assert!(
                if leftward { next < at } else { next > at },
                "{key} {step} in {text} went from {at} to {next}"
            );
            at = next;
        }
        assert_eq!(host.selection(), (letters + 1, letters + 1), "{text}");

        for run in host.a11y_snapshot().runs {
            let laid = run.laid();
            let shown = run.char_len - usize::from(run.ends_paragraph);
            assert!(
                laid.character_widths[..shown].iter().all(|w| *w > 0.0)
                    && laid.character_positions.windows(2).all(|w| w[1] > w[0]),
                "{:?} of {text}: {laid:?}",
                run.value
            );
        }
    }
}

#[test]
fn rows_cut_from_whatever_a_shaper_reports_still_tile_the_line_with_a_place_for_every_letter() {
    let wrapped: Vec<(usize, f32)> = (0..30).map(|i| (2 * (29 - i), 10.0 * i as f32)).collect();
    let alefs = "א".repeat(30);
    type Case<'a> = (&'a str, Vec<(usize, f32)>, f32, Vec<usize>, bool);
    let cases: [Case<'_>; 5] = [
        (&alefs, wrapped, 300.0, vec![38, 18], false),
        (
            "אב cd הו",
            vec![(99, 1.0), (1, 5.0), (0, f32::NAN)],
            20.0,
            vec![99, 0, 3, 3],
            true,
        ),
        (
            "אב cd הו",
            vec![(0, f32::INFINITY), (2, -4.0)],
            f32::NAN,
            vec![usize::MAX, 6],
            true,
        ),
        (
            "אב cd הו",
            vec![(10, 0.0), (8, 10.0), (5, 20.0), (0, 30.0)],
            f32::INFINITY,
            vec![8, 5, 0],
            true,
        ),
        ("אב cd הו", Vec::new(), 0.0, vec![4, 2, 9, 1], true),
    ];
    for (text, glyphs, width, boundaries, hard_break) in cases {
        let (well_formed, least) = (!hard_break, if hard_break { 0.0 } else { 1.0 });
        let line = LineShape {
            text,
            glyphs,
            width,
            boundaries,
        };
        let rows = line_fragments(line, 0, 0, &mut 0, hard_break);
        let mut at = 0;
        for row in &rows {
            assert_eq!(row.char_range.start, at, "{rows:?}");
            assert_eq!(row.xs.len(), row.char_range.len() + 1, "{row:?}");
            assert!(
                row.xs
                    .windows(2)
                    .all(|w| w[1].is_finite() && w[1] - w[0] >= least),
                "{row:?}"
            );
            at = row.char_range.end;
        }
        assert_eq!(at, text.chars().count(), "{rows:?}");
        assert_eq!(rows.last().map(|row| row.hard_break), Some(hard_break));
        if well_formed {
            assert_eq!(rows.len(), 3, "a row per boundary and one more");
        }
    }
}

fn mixed(text: &str, atoms: &[usize], direction: TextDirection, alignment: Alignment) -> Document {
    let mut doc = testing::fresh_with_schema(schema_with_atoms(&["mention"]));
    if !text.is_empty() {
        doc.insert(1, text).unwrap();
    }
    let info = doc.block(0).unwrap().block;
    let info = info
        .with_attr(builtin::ALIGN, alignment)
        .with_attr(builtin::DIR, direction);
    doc.set_block_type(0, info).unwrap();
    for at in atoms {
        doc.insert_atom(1 + at, "mention", &Payload::new().with("text", "cite"))
            .unwrap();
    }
    doc.take_changes();
    doc
}

fn bidi_order(text: &str, direction: TextDirection, row: std::ops::Range<usize>) -> Vec<usize> {
    if row.is_empty() {
        return Vec::new();
    }
    let rtl = match direction {
        Rtl => true,
        Ltr => false,
        _ => get_base_direction_full(text) == unicode_bidi::Direction::Rtl,
    };
    let level = if rtl { Level::rtl() } else { Level::ltr() };
    let info = BidiInfo::new(text, Some(level));
    let bytes: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain([text.len()])
        .collect();
    let line = bytes[row.start]..bytes[row.end];
    let para = info
        .paragraphs
        .iter()
        .find(|para| para.range.contains(&line.start))
        .unwrap();
    let levels = info.reordered_levels_per_char(para, line);
    BidiInfo::reorder_visual(&levels[row.clone()])
        .into_iter()
        .map(|i| row.start + i)
        .collect()
}

fn rows_in_bidi_order(
    layout: &mut DocumentLayout,
    doc: &Document,
    direction: TextDirection,
) -> Result<(), String> {
    for block in 0..doc.block_count() {
        let text = doc.block_text(block).unwrap();
        let first = doc.block(block).unwrap().range.start + 1;
        for row in layout.ensure_block(doc, block, &SHAPER).fragments.clone() {
            let mut drawn: Vec<(f32, usize)> = row
                .char_range
                .clone()
                .map(|c| (cell(layout, doc, first + c), c))
                .filter(|((left, right), _)| right > left)
                .map(|((left, _), c)| (left, c))
                .collect();
            drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
            let drawn: Vec<usize> = drawn.into_iter().map(|(_, c)| c).collect();
            let mut want = bidi_order(&text, direction, row.char_range.clone());
            want.retain(|c| drawn.contains(c));
            if drawn != want {
                return Err(format!(
                    "row {} of {text:?} is drawn {drawn:?}, not {want:?}",
                    row.row
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn mixed_paragraphs_keep_rows_carets_and_clicks_together_in_the_order_the_bidi_algorithm_gives() {
    let wrapping = format!("{MIXED} {} {MIXED_RTL_BASE} done.", long_hebrew(6));
    let cases: [(&str, &[usize]); 14] = [
        ("a ٠", &[]),
        ("aaaaaaa", &[]),
        ("אאא", &[]),
        ("\n", &[]),
        ("٠٠٠\t0a\ta\t0ففاااف\t\n", &[]),
        (MIXED, &[]),
        (MIXED_RTL_BASE, &[]),
        (ARABIC, &[]),
        ("מחיר 123 שקל (abc), ٤٥ def!", &[]),
        ("abc\nשלום def\n\nعالم 12", &[]),
        (&wrapping, &[]),
        ("ab\u{ad}cd של\u{ad}ום ef\u{ad}gh עו\u{ad}לם", &[]),
        (MIXED, &[0, 5, 9, 12]),
        ("של\u{ad}ום abc עולם", &[2, 2, 7, 14]),
    ];
    for (text, atoms) in cases {
        let plain = atoms.is_empty() && !text.contains('\u{ad}');
        for direction in [Auto, Ltr, Rtl] {
            for alignment in ALIGNMENTS {
                for width in [20.0, 45.0, 120.0, 310.3613, 366.3085] {
                    let doc = mixed(text, atoms, direction, alignment);
                    let mut layout = laid_in(&doc, width, typography());
                    let mut checked = geometry::rows_tile(&mut layout, &doc, &SHAPER)
                        .and_then(|()| geometry::carets_round_trip(&mut layout, &doc, &SHAPER));
                    if plain {
                        checked =
                            checked.and_then(|()| rows_in_bidi_order(&mut layout, &doc, direction));
                    }
                    checked.unwrap_or_else(|e| {
                        panic!("{text:?} {atoms:?} {direction:?} {alignment:?} at {width}: {e}")
                    });
                }
            }
        }
    }
}

#[test]
fn a_numbered_item_draws_its_number_in_the_order_its_paragraph_reads() {
    let cases = [(HEBREW, "1.", ".1"), ("plain", "2.", "2.")];
    let items: Vec<(BlockType, &str)> = cases
        .iter()
        .map(|case| (BlockType::ordered(0), case.0))
        .collect();
    let doc = document(&items);
    let shaper = Recorded::default();
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(COLUMN);
    layout.sync(&doc);
    for (block, (text, number, drawn)) in cases.into_iter().enumerate() {
        let marker = layout.ensure_block(&doc, block, &shaper).marker.clone();
        let read = marker.map(|marker| marker.text);
        assert_eq!(read.as_deref(), Some(number), "{text} is numbered");
        assert_eq!(shaper.labels.borrow().last().unwrap(), drawn, "{text}");
    }
}

#[test]
fn a_first_line_indent_sets_the_first_row_in_from_the_side_the_paragraph_starts_on() {
    let latin = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do";
    let cases = [(Ltr, latin.to_owned()), (Rtl, long_hebrew(12))];
    for (direction, text) in cases {
        let mut typography = typography();
        typography.first_line_indent = 30.0;
        let doc = directed(&[text.clone(), text], direction, Alignment::Start);
        let mut layout = laid_in(&doc, 200.0, typography);
        let start = doc.block(1).unwrap().range.start + 1;
        let caret = layout.bounds_for_caret(&doc, start, Affinity::Downstream, &SHAPER);
        let rows = layout.line_bounds_for_block(&doc, 1, &SHAPER);
        let from_start = |x: f32| if direction == Rtl { 200.0 - x } else { x };
        let row_start = |row: usize| {
            from_start(if direction == Rtl {
                rows[row].right()
            } else {
                rows[row].x
            })
        };
        assert_eq!(
            (from_start(caret.x), row_start(0), row_start(1)),
            (30.0, 30.0, 0.0),
            "{direction:?}"
        );
    }
}

const ACTS: &str = "left right up down shift-left shift-right alt-left alt-right cmd-left cmd-right \
                    home end backspace enter type:a type:ש type:م type:1";

proptest! {
    #![proptest_config(props::config(64))]

    #[test]
    fn whatever_is_pressed_or_typed_the_caret_stays_in_the_text_and_every_caret_is_found_where_it_is_drawn(
        text in "[abc שלםمر1.(\t\n]{0,24}",
        direction in prop::sample::select(&[Auto, Ltr, Rtl][..]),
        column in 60.0f32..300.0,
        acts in prop::collection::vec(prop::sample::select(ACTS.split_whitespace().collect::<Vec<_>>()), 0..12),
    ) {
        let mut host = host(&[&text], direction, column);
        for act in acts {
            match act.strip_prefix("type:") {
                Some(letter) => drop(host.type_text(letter)),
                None => drop(host.key(act)),
            }
            host.draw();
            let (anchor, head) = host.selection();
            let within = 1..=host.editor.document().len();
            prop_assert!(within.contains(&anchor) && within.contains(&head), "{act} left {anchor}..{head}");
        }
        geometry::rows_tile(&mut host.layout, host.editor.document(), &SHAPER)
            .map_err(TestCaseError::fail)?;
        geometry::carets_round_trip(&mut host.layout, host.editor.document(), &SHAPER)
            .map_err(TestCaseError::fail)?;
        rows_in_bidi_order(&mut host.layout, host.editor.document(), direction)
            .map_err(TestCaseError::fail)?;
    }

    #[test]
    fn a_selection_paints_its_letters_and_a_narrow_box_at_each_line_break_it_holds(
        texts in prop::collection::vec("[abc שלםمر1.( \n]{0,16}", 1..4),
        direction in prop::sample::select(&[Auto, Ltr, Rtl][..]),
        column in 20.0f32..400.0,
        ends in (any::<prop::sample::Index>(), any::<prop::sample::Index>()),
    ) {
        let doc = directed(&texts, direction, Alignment::Start);
        let mut layout = layout_for(&doc, column);
        layout.layout_all(&doc, &SHAPER);
        let (a, b) = (ends.0.index(doc.len() + 1), ends.1.index(doc.len() + 1));
        selection_paints_its_letters_and_its_breaks(&mut layout, &doc, a.min(b)..a.max(b))
            .map_err(TestCaseError::fail)?;
    }
}
