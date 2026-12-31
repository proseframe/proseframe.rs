use crate::support::schema_with_annotations;
use crate::view::view_rig::SHAPER;
use crate::view::view_rig::docs::document_of;
use crate::view::view_rig::typography;
use std::cell::RefCell;
use std::rc::Rc;

use proseframe::adapter::front_end::a11y::{document_position, text_runs};
use proseframe::document::Feature;
use proseframe::engine::hidden::{
    Hidden, HiddenKind, HiddenRange, HiddenText, HideAnnotations, Placeholder, PlaceholderBreaks,
};
use proseframe::engine::{Editor, Platform, Selection, SurfaceConfig};
use proseframe::extension::layout::{Affinity, DocumentLayout};
use proseframe::extension::shaper::LineFragment;
use proseframe::model::{
    Annotation, BlockType, Contents, Document, Range, Schema, builtin, testing,
};
use proseframe::view::test_host::{Drawn, TestHost};
use proseframe::view::typography::TextWrap;

fn schema() -> Schema {
    schema_with_annotations(&["filler"])
}

fn config() -> SurfaceConfig {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema());
    config
}

fn paragraph(text: &str) -> Document {
    document_of(schema(), &[(BlockType::Paragraph, text)])
}

struct Fixed(Vec<HiddenRange>);

impl HiddenText for Fixed {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        self.0.clone()
    }
}

struct Sections {
    folded: Rc<RefCell<Vec<String>>>,
    band: Option<Placeholder>,
}

impl HiddenText for Sections {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        let folded = self.folded.borrow();
        let all: Vec<_> = doc.blocks().collect();
        let mut out = Vec::new();
        for (i, block) in all.iter().enumerate() {
            if block.block.type_name != builtin::HEADING
                || !folded.contains(&doc.block_text(block.index).unwrap_or_default())
            {
                continue;
            }
            let end = all[i + 1..]
                .iter()
                .find(|b| b.block.type_name == builtin::HEADING)
                .map_or(doc.len(), |b| b.range.start);
            if end > block.range.end {
                let mut range = HiddenRange::folded(Range::new(block.range.end, end));
                if let Some(band) = &self.band {
                    range = range.with_placeholder(band.clone());
                }
                out.push(range);
            }
        }
        out
    }
}

fn view(doc: Document, width: f32) -> (Editor, DocumentLayout) {
    let editor = Editor::with_document(doc, config());
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(width);
    layout.set_hiding(Some(editor.hiding().clone()));
    layout.sync(editor.document());
    (editor, layout)
}

fn snapshot(layout: &mut DocumentLayout, doc: &Document) -> Vec<String> {
    layout.layout_all(doc, &SHAPER);
    (0..layout.block_count())
        .map(|i| {
            let top = layout.block_top(i);
            let l = layout.block_layout(i).expect("laid out").clone();
            let rows: Vec<_> = l
                .fragments
                .iter()
                .map(|f| (f.char_range.clone(), f.xs.clone(), f.row, f.hard_break))
                .collect();
            format!(
                "{i} top {top} height {} rows {rows:?} decorations {:?} marker {:?}",
                l.height,
                l.decorations,
                l.marker.as_ref().map(|m| m.text.clone())
            )
        })
        .collect()
}

fn visible_rows(layout: &DocumentLayout, block: usize) -> Vec<Vec<(char, f32)>> {
    let l = layout.block_layout(block).expect("laid out");
    let chars: Vec<char> = l.text.chars().collect();
    l.fragments
        .iter()
        .map(|f| {
            f.char_range
                .clone()
                .filter(|&i| !l.hiding.hides(i))
                .map(|i| (chars[i], f.xs[i - f.char_range.start]))
                .collect()
        })
        .collect()
}

#[test]
fn a_paragraph_with_hidden_text_breaks_lines_as_one_without_it() {
    let text = "uh alpha beta um gamma delta epsilon zeta eta theta iota";
    let without = text.replace("um ", "").replace("uh ", "");
    let doc = paragraph(text);
    let plain = paragraph(&without);
    let um = 1 + text.find("um ").unwrap();
    let ranges = vec![HiddenRange::omitted(1..4), HiddenRange::omitted(um..um + 3)];
    for indent in [0.0, 35.0] {
        let mut typography = typography();
        typography.first_line_indent = indent;
        for width in (40..=400).step_by(10) {
            let mut layout = DocumentLayout::new(typography.clone());
            layout.set_width(width as f32);
            layout.sync(&doc);
            layout.set_hidden(&doc, Rc::new(Hidden::resolve(&doc, ranges.clone())));
            layout.layout_all(&doc, &SHAPER);
            let mut reference = DocumentLayout::new(typography.clone());
            reference.set_width(width as f32);
            reference.sync(&plain);
            reference.layout_all(&plain, &SHAPER);
            assert_eq!(
                visible_rows(&layout, 0),
                visible_rows(&reference, 0),
                "{width} indented {indent}"
            );
            assert_eq!(layout.block_height(0), reference.block_height(0), "{width}");
        }
    }
}

#[test]
fn folding_blocks_removes_their_heights_and_showing_restores_the_layout() {
    let doc = document_of(
        schema(),
        &[
            (BlockType::heading(1).unwrap(), "Fold"),
            (
                BlockType::Paragraph,
                "one two three four five six seven eight",
            ),
            (BlockType::Paragraph, "nine"),
            (BlockType::heading(1).unwrap(), "Next"),
            (BlockType::Paragraph, "after"),
        ],
    );
    let (mut editor, mut layout) = view(doc, 120.0);
    let before = snapshot(&mut layout, editor.document());
    let tops: Vec<f32> = (0..5).map(|i| layout.block_top(i)).collect();
    let heights: Vec<f32> = (0..5).map(|i| layout.block_height(i)).collect();
    let total = layout.total_height();

    let folded = Rc::new(RefCell::new(vec!["Fold".to_owned()]));
    editor.set_hidden_text(
        "sections",
        Rc::new(Sections {
            folded: folded.clone(),
            band: None,
        }),
    );
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    let removed = heights[1] + heights[2];
    assert_eq!(layout.block_height(1), 0.0);
    assert_eq!(layout.block_height(2), 0.0);
    assert_eq!(layout.block_top(3), tops[3] - removed);
    assert_eq!(layout.block_top(4), tops[4] - removed);
    assert_eq!(layout.total_height(), total - removed);
    let exposed: Vec<usize> = layout
        .laid_out_blocks_in(0.0..1000.0)
        .into_iter()
        .map(|(i, _, _)| i)
        .collect();
    assert_eq!(exposed, vec![0, 3, 4]);
    let (pos, _) =
        layout.move_vertical(editor.document(), 2, Affinity::Downstream, 0.0, 1, &SHAPER);
    assert_eq!(pos, editor.document().block(3).unwrap().range.start + 1);

    folded.borrow_mut().clear();
    editor.rehide();
    layout.sync(editor.document());
    assert_eq!(snapshot(&mut layout, editor.document()), before);
}

#[test]
fn a_collapsed_list_item_hides_its_nested_items() {
    let doc = document_of(
        schema(),
        &[
            (BlockType::ordered(0), "first"),
            (BlockType::ordered(1), "nested one"),
            (BlockType::ordered(1), "nested two"),
            (BlockType::ordered(0), "second"),
        ],
    );
    let (mut editor, mut layout) = view(doc, 300.0);
    layout.layout_all(editor.document(), &SHAPER);
    let marker = |layout: &DocumentLayout, i: usize| {
        layout
            .block_layout(i)
            .unwrap()
            .marker
            .as_ref()
            .map(|m| m.text.clone())
    };
    assert_eq!(marker(&layout, 3).as_deref(), Some("2."));
    let top = layout.block_top(3);
    let removed = layout.block_height(1) + layout.block_height(2);
    let children = Range::new(
        editor.document().block(1).unwrap().range.start,
        editor.document().block(2).unwrap().range.end,
    );
    editor.set_hidden_text("fold", Rc::new(Fixed(vec![HiddenRange::folded(children)])));
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    assert_eq!(editor.hidden().hidden_blocks(), &[1, 2]);
    assert_eq!(layout.block_top(3), top - removed);
    assert_eq!(marker(&layout, 3).as_deref(), Some("2."));
    let (pos, _) =
        layout.move_vertical(editor.document(), 3, Affinity::Downstream, 0.0, 1, &SHAPER);
    assert_eq!(pos, editor.document().block(3).unwrap().range.start + 1);
}

#[test]
fn a_table_cell_hides_text_inline_and_a_whole_table_hides_as_a_block() {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
    let cell = doc
        .table(&id)
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .first_block()
        .unwrap();
    let at = doc.block(cell).unwrap().range.start + 1;
    doc.insert(at, "so um we").unwrap();
    doc.take_changes();
    let cells: Vec<usize> = doc
        .table(&id)
        .unwrap()
        .grid_cells()
        .iter()
        .flat_map(|c| c.blocks.clone())
        .collect();
    let (mut editor, mut layout) = view(doc, 400.0);
    layout.layout_all(editor.document(), &SHAPER);
    let table_height = layout.tables()[0].stack_height();
    let total = layout.total_height();

    editor.set_hidden_text(
        "um",
        Rc::new(Fixed(vec![HiddenRange::omitted(at + 3..at + 6)])),
    );
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    let row: Vec<char> = visible_rows(&layout, cell)[0]
        .iter()
        .map(|(c, _)| *c)
        .collect();
    assert_eq!(row.into_iter().collect::<String>(), "so we");
    assert!(!layout.tables()[0].hidden);
    editor.set_selection(Selection::caret(at + 3)).unwrap();
    editor
        .execute(proseframe::engine::Command::MoveBy {
            unit: proseframe::engine::MoveUnit::Grapheme,
            direction: proseframe::engine::Direction::Forward,
            extend: false,
        })
        .unwrap();
    assert_eq!(editor.selection().head(), at + 7);

    let first = editor.document().block(cells[0]).unwrap().range.start;
    let last = editor
        .document()
        .block(*cells.iter().max().unwrap())
        .unwrap()
        .range
        .end;
    editor.set_hidden_text("um", Rc::new(Fixed(vec![HiddenRange::folded(first..last)])));
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    assert!(layout.tables()[0].hidden);
    assert_eq!(layout.total_height(), total - table_height);
    let exposed: Vec<usize> = layout
        .laid_out_blocks_in(0.0..1000.0)
        .into_iter()
        .map(|(i, _, _)| i)
        .collect();
    assert_eq!(exposed, vec![0, editor.document().block_count() - 1]);
}

#[test]
fn no_geometry_is_drawn_over_hidden_text() {
    let text = "aaaa bbbb um cccc";
    let um = 1 + text.find("um ").unwrap();
    let (mut editor, mut layout) = view(paragraph(text), 100.0);
    editor.set_hidden_text("um", Rc::new(Fixed(vec![HiddenRange::omitted(um..um + 3)])));
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    let doc = editor.document();
    let rects = layout.rects_for_range(doc, Range::new(1, um + 3), &SHAPER);
    assert_eq!(rects.len(), 1, "{rects:?}");
    assert!(
        layout
            .range_rows(doc, Range::new(um, um + 3), &SHAPER)
            .is_empty()
    );
    assert!(
        layout
            .glyph_rects_for_range(doc, Range::new(um, um + 3), &SHAPER)
            .is_empty()
    );
    assert!(
        rects.iter().all(|r| r.width > 0.0),
        "no zero-width piece: {rects:?}"
    );
}

#[test]
fn pointer_hits_land_on_a_visible_side() {
    let text = "so um we went home";
    let um = 1 + text.find("um ").unwrap();
    let (mut editor, mut layout) = view(paragraph(text), 1000.0);
    editor.set_hidden_text("um", Rc::new(Fixed(vec![HiddenRange::omitted(um..um + 3)])));
    layout.sync(editor.document());
    let hidden = editor.hidden();
    let mut seen = Vec::new();
    for x in 0..200 {
        let (pos, _) = layout.hit_test(editor.document(), x as f32, 5.0, &SHAPER);
        assert!(hidden.caret_allowed(editor.document(), pos), "x {x}: {pos}");
        seen.push(pos);
    }
    assert!(seen.contains(&um) || seen.contains(&(um + 3)));
}

#[test]
fn placeholders_hold_room_and_are_reported_and_read() {
    let text = "so um we went";
    let mut doc = document_of(
        schema(),
        &[
            (BlockType::Paragraph, text),
            (BlockType::heading(1).unwrap(), "Fold"),
            (BlockType::Paragraph, "inside"),
            (BlockType::Paragraph, "also inside"),
        ],
    );
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.editor.set_hidden_text(
        "um",
        Rc::new(Fixed(vec![
            HiddenRange::omitted(4..7)
                .with_placeholder(Placeholder::inline(40.0, "uh").with_key(7)),
        ])),
    );
    host.editor.set_hidden_text(
        "sections",
        Rc::new(Sections {
            folded: Rc::new(RefCell::new(vec!["Fold".to_owned()])),
            band: Some(Placeholder::block(30.0, "2 paragraphs").with_key(9)),
        }),
    );
    let prepared = host.prepare();
    let inline = prepared
        .placeholders
        .iter()
        .find(|p| !p.band)
        .expect("the inline placeholder");
    assert_eq!(inline.placeholder.key, 7);
    assert_eq!(inline.range, Range::new(4, 7));
    assert_eq!((inline.rect.x, inline.rect.width), (30.0, 40.0));
    let layout = host.layout.block_layout(0).unwrap().clone();
    let w = layout.text.find("we").unwrap();
    assert_eq!(layout.fragments[0].xs[w], 70.0);

    let band = prepared
        .placeholders
        .iter()
        .find(|p| p.band)
        .expect("the band");
    assert_eq!(band.placeholder.key, 9);
    assert_eq!(band.rect.height, 30.0);
    assert_eq!(band.block, 2);
    assert_eq!(host.layout.block_height(2), 30.0);
    assert_eq!(host.layout.block_height(3), 0.0);

    let runs = text_runs(&prepared.blocks);
    let values: Vec<&str> = runs.iter().map(|r| r.value.as_str()).collect();
    assert!(values.contains(&"so uh"), "{values:?}");
    assert!(values.contains(&"we went\n"), "{values:?}");
    assert!(values.contains(&"2 paragraphs"), "{values:?}");
    assert!(!values.iter().any(|v| v.contains("inside")), "{values:?}");
    let drawn = host.draw();
    assert!(
        !drawn
            .iter()
            .any(|d| matches!(d, Drawn::Text { block, .. } if *block >= 2)),
        "{drawn:?}"
    );
}

fn rows_beside_a_room(
    (text, wrap): (&str, TextWrap),
    (room, breaks): (f32, PlaceholderBreaks),
    width: f32,
) -> Vec<(String, f32)> {
    let at = text.find('_').expect("the hidden character");
    let editor_doc = paragraph(text);
    let mut editor = Editor::with_document(editor_doc, config());
    let place = Placeholder::inline(room, "gap").with_breaks(breaks);
    let hidden = HiddenRange::omitted(at + 1..at + 2).with_placeholder(place);
    editor.set_hidden_text("gap", Rc::new(Fixed(vec![hidden])));
    let mut typography = typography();
    typography.body_wrap = wrap;
    let mut layout = DocumentLayout::new(typography);
    layout.set_width(width);
    layout.set_hiding(Some(editor.hiding().clone()));
    layout.sync(editor.document());
    layout.layout_all(editor.document(), &SHAPER);
    let block = layout.block_layout(0).expect("laid out");
    let chars: Vec<char> = block.text.chars().collect();
    let row = |f: &LineFragment| {
        let text: String = chars[f.char_range.clone()].iter().collect();
        let after = f.char_range.clone().rfind(|&i| !chars[i].is_whitespace());
        let end = after.map_or(0, |i| i + 1 - f.char_range.start);
        (text.trim_end().to_owned(), f.xs[end])
    };
    block.fragments.iter().map(row).collect()
}

type DrawnRow = (&'static str, f32);

#[test]
fn a_line_breaks_beside_an_inline_placeholders_room_only_where_it_says() {
    use PlaceholderBreaks::{After, Before, Both, Neither};
    let short = "the hoses._Okay then";
    let cases: [(&str, f32, PlaceholderBreaks, f32, &[DrawnRow]); 8] = [
        (
            short,
            40.0,
            Neither,
            150.0,
            &[("the", 30.0), ("hoses._Okay", 140.0), ("then", 40.0)],
        ),
        (
            short,
            40.0,
            Before,
            150.0,
            &[("the hoses.", 100.0), ("_Okay then", 130.0)],
        ),
        (
            short,
            40.0,
            After,
            150.0,
            &[("the hoses._", 140.0), ("Okay then", 90.0)],
        ),
        (
            short,
            40.0,
            After,
            130.0,
            &[("the", 30.0), ("hoses._", 100.0), ("Okay then", 90.0)],
        ),
        (
            short,
            40.0,
            Both,
            130.0,
            &[("the hoses.", 100.0), ("_Okay then", 130.0)],
        ),
        (short, 40.0, Both, 300.0, &[("the hoses._Okay then", 230.0)]),
        (
            "hoses._Okay then",
            40.0,
            Before,
            90.0,
            &[("hoses.", 60.0), ("_Okay", 80.0), ("then", 40.0)],
        ),
        (
            "hoses._Okay then",
            0.0,
            Before,
            90.0,
            &[("hoses.", 60.0), ("_Okay then", 90.0)],
        ),
    ];
    for (text, room, breaks, width, rows) in cases {
        let rows: Vec<(String, f32)> = rows.iter().map(|(t, w)| ((*t).to_owned(), *w)).collect();
        let case = format!("{text:?} {room} {breaks:?} at {width}");
        assert_eq!(
            rows_beside_a_room((text, TextWrap::Auto), (room, breaks), width),
            rows,
            "{case}"
        );
    }
    for wrap in [TextWrap::Balance, TextWrap::Pretty] {
        for (breaks, together) in [
            (Neither, "hoses._Okay"),
            (Before, "_Okay"),
            (After, "hoses._"),
        ] {
            let text = "one two hoses._Okay then ten";
            for width in (150..=300).step_by(10) {
                let rows = rows_beside_a_room((text, wrap), (40.0, breaks), width as f32);
                let case = format!("{wrap:?} {breaks:?} at {width}: {rows:?}");
                assert!(rows.iter().any(|(row, _)| row.contains(together)), "{case}");
                assert!(rows.iter().all(|(_, wide)| *wide <= width as f32), "{case}");
            }
        }
    }
}

#[test]
fn a_rooms_lead_is_dropped_where_the_room_starts_a_line() {
    use PlaceholderBreaks::{Before, Neither};
    let said = "the hoses._Okay then";
    let cases = [
        (said, Before, 300.0, (0, 100.0, 40.0, 20.0)),
        (said, Before, 150.0, (1, 0.0, 20.0, 0.0)),
        ("_Okay then", Before, 300.0, (0, 0.0, 20.0, 0.0)),
        (said, Neither, 300.0, (0, 100.0, 40.0, 0.0)),
    ];
    for (text, breaks, width, room) in cases {
        for wrap in [TextWrap::Auto, TextWrap::Balance, TextWrap::Pretty] {
            let at = text.find('_').expect("the hidden character");
            let mut editor = Editor::with_document(paragraph(text), config());
            let place = Placeholder::inline(40.0, "gap")
                .with_breaks(breaks)
                .with_lead(20.0);
            let hidden = HiddenRange::omitted(at + 1..at + 2).with_placeholder(place);
            editor.set_hidden_text("gap", Rc::new(Fixed(vec![hidden])));
            let mut typography = typography();
            typography.body_wrap = wrap;
            let mut layout = DocumentLayout::new(typography);
            layout.set_width(width);
            layout.set_hiding(Some(editor.hiding().clone()));
            layout.sync(editor.document());
            layout.layout_all(editor.document(), &SHAPER);
            let block = layout.block_layout(0).expect("laid out");
            let (on, x0, x1) = block.atom_box(at).expect("the room");
            let boxes = layout.placeholders_in(0.0..1000.0);
            let laid = (on, x0, x1 - x0, boxes[0].lead);
            assert_eq!(laid, room, "{text:?} {breaks:?} at {width}, {wrap:?}");
        }
    }
}

#[test]
fn a_paragraph_all_hidden_keeps_a_line_for_its_inline_placeholder() {
    let doc = document_of(
        schema(),
        &[
            (BlockType::Paragraph, "so we"),
            (BlockType::Paragraph, "um uh"),
        ],
    );
    let mut host = TestHost::new(doc);
    host.editor.set_hidden_text(
        "um",
        Rc::new(Fixed(vec![
            HiddenRange::omitted(7..12)
                .with_placeholder(Placeholder::inline(20.0, "uh").with_key(3)),
        ])),
    );
    let prepared = host.prepare();
    let inline = prepared
        .placeholders
        .iter()
        .find(|p| !p.band)
        .expect("the placeholder");
    assert_eq!(
        (inline.placeholder.key, inline.range),
        (3, Range::new(7, 12))
    );
    assert_eq!((inline.rect.x, inline.rect.width), (0.0, 20.0));
    assert_eq!(
        host.layout.block_height(1),
        host.layout.block_height(0),
        "one line, as the paragraph before"
    );
    assert!(!host.editor.hidden().hides_block(1));
    host.editor
        .set_hidden_text("um", Rc::new(Fixed(vec![HiddenRange::omitted(7..12)])));
    host.prepare();
    assert_eq!(host.layout.block_height(1), 0.0);
    assert!(host.editor.hidden().hides_block(1));
}

#[test]
fn accessibility_reads_around_hidden_text_with_stable_keys() {
    let text = "so um we went";
    let mut host = TestHost::new(paragraph(text));
    let before = text_runs(&host.prepare().blocks);
    assert_eq!(before.len(), 1);
    let key = before[0].block_key;
    host.editor
        .set_hidden_text("um", Rc::new(Fixed(vec![HiddenRange::omitted(4..7)])));
    let prepared = host.prepare();
    let runs = text_runs(&prepared.blocks);
    let values: Vec<(&str, usize, usize)> = runs
        .iter()
        .map(|r| (r.value.as_str(), r.char_start, r.chunk))
        .collect();
    assert_eq!(values, vec![("so ", 0, 0), ("we went", 6, 1)]);
    assert!(
        runs.iter()
            .all(|r| r.block_key == key && r.chunks_in_row == 2)
    );
    assert_eq!(document_position(&runs, 1, 0, &host.layout), Some(7));
    host.editor.remove_hidden_text("um");
    let after = text_runs(&host.prepare().blocks);
    assert_eq!(after, before);
}

#[test]
fn a_line_delete_through_the_view_leaves_hidden_text() {
    let mut doc = paragraph("so um we went");
    doc.annotate(4..7, &Annotation::of_kind("filler")).unwrap();
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.editor.set_hidden_text(
        "fillers",
        Rc::new(HideAnnotations::new(HiddenKind::Omitted, ["filler"])),
    );
    host.prepare();
    host.select(14, 14);
    host.key("cmd-backspace");
    let doc = host.editor.document();
    assert_eq!(doc.block_text(0).unwrap(), "um ");
    assert_eq!(host.editor.hidden().spans(), &[Range::new(1, 4)]);
}

#[test]
fn a_change_to_what_is_hidden_reaches_the_layout_as_one_change() {
    let mut doc = paragraph("so um we went");
    doc.annotate(4..7, &Annotation::of_kind("filler")).unwrap();
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.prepare();
    assert_eq!(host.layout.hiding_changes(), 0);
    host.editor.set_hidden_text(
        "fillers",
        Rc::new(HideAnnotations::new(HiddenKind::Omitted, ["filler"])),
    );
    host.prepare();
    assert_eq!(host.layout.hiding_changes(), 1);
    let change = host.layout.last_hiding_change().unwrap();
    assert!(change.before.is_empty());
    assert_eq!(change.after.spans(), &[Range::new(4, 7)]);
    assert_eq!(change.replaced.len(), 1);
    assert_eq!(change.replaced[0].2.text, "so um we went");
    host.select(1, 1);
    host.type_text("A");
    host.prepare();
    assert_eq!(
        host.layout.hiding_changes(),
        1,
        "an edit is not a hiding change"
    );
    assert_eq!(host.layout.hidden().spans(), &[Range::new(5, 8)]);
}

struct Unfold {
    folded: Rc<RefCell<Vec<String>>>,
}

impl proseframe::extension::Extension for Unfold {
    fn mouse_down(
        &mut self,
        event: &proseframe::extension::PointerEvent,
        host: &mut proseframe::extension::Host<'_>,
    ) -> proseframe::extension::Handled {
        let Some(viewport) = host.viewport() else {
            return proseframe::extension::Handled::Pass;
        };
        let (x, y) = event.point;
        let hit = host.placeholders(viewport).into_iter().any(|band| {
            band.band
                && x >= band.rect.x
                && x < band.rect.right()
                && y >= band.rect.y
                && y < band.rect.bottom()
        });
        if !hit {
            return proseframe::extension::Handled::Pass;
        }
        self.folded.borrow_mut().clear();
        host.rehide();
        proseframe::extension::Handled::Consumed
    }
}

#[test]
fn an_extension_unfolds_a_band_it_is_clicked_on() {
    let doc = document_of(
        schema(),
        &[
            (BlockType::heading(1).unwrap(), "Fold"),
            (BlockType::Paragraph, "inside"),
            (BlockType::Paragraph, "after"),
        ],
    );
    let mut host = TestHost::new(doc);
    let folded = Rc::new(RefCell::new(vec!["Fold".to_owned()]));
    host.editor.set_hidden_text(
        "sections",
        Rc::new(Sections {
            folded: folded.clone(),
            band: Some(Placeholder::block(30.0, "1 paragraph")),
        }),
    );
    host.add_feature(Feature::new("probe").extension(move || Unfold {
        folded: folded.clone(),
    }))
    .unwrap();
    let band = host.prepare().placeholders[0].rect;
    host.pointer(proseframe::extension::PointerInput::down((
        band.x + 5.0,
        band.y + 5.0,
    )));
    assert!(host.editor.hidden().is_empty());
    assert!(host.layout.hidden().is_empty(), "taken in at once");
    assert!(host.prepare().placeholders.is_empty());
}
