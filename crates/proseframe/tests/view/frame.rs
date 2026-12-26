use crate::view::view_rig::docs::{document, numbered, paragraphs};
use crate::view::view_rig::{SHAPER, WIDTH, host_unlaid, typography};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use proseframe::adapter::front_end::shaper::{ShapeRequest, ShapedMarker, ShapedText};
use proseframe::engine::{Command, Selection};
use proseframe::extension::frame::Prepared;
use proseframe::extension::shaper::{GlyphDetail, Shaper};
use proseframe::extension::{Extension, Frame, Host, InputOwner};
use proseframe::model::{BlockType, Contents, Document, TableId, testing};
use proseframe::view::MonoShaper;
use proseframe::view::clock::ManualClock;
use proseframe::view::test_host::TestHost;

const HEIGHT: f32 = 100.0;

struct Aging {
    inner: MonoShaper,
    generation: Rc<Cell<u64>>,
}

impl Shaper for Aging {
    fn generation(&self) -> u64 {
        self.generation.get()
    }

    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        self.inner.shape(request)
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: proseframe::view::theme::Color,
    ) -> ShapedMarker {
        self.inner.shape_label(text, family, font_size, color)
    }

    fn glyph_detail(&self) -> GlyphDetail {
        self.inner.glyph_detail()
    }
}

fn unlaid(doc: Document) -> TestHost {
    let mut host = host_unlaid(doc);
    host.size.1 = HEIGHT;
    host
}

fn exposed(host: &mut TestHost) -> Vec<usize> {
    host.prepare().blocks.iter().map(|(i, _, _)| *i).collect()
}

#[test]
fn the_exposed_window_is_the_viewport_and_a_block_touching_either_edge_is_in_it() {
    let mut host = unlaid(numbered(20));
    assert_eq!(exposed(&mut host), vec![0, 1, 2, 3]);

    host.frame_state_mut().set_scroll_y(45.0);
    assert_eq!(exposed(&mut host), vec![1, 2, 3, 4]);

    host.frame_state_mut().set_scroll_y(60.0);
    assert_eq!(exposed(&mut host), vec![2, 3, 4, 5]);
}

#[test]
fn the_overscan_widens_the_exposed_window_on_both_sides() {
    let mut host = unlaid(numbered(20));
    host.prepare();
    host.frame_state_mut().set_scroll_y(300.0);
    assert_eq!(exposed(&mut host), vec![10, 11, 12, 13]);
    host.frame_state_mut().set_overscan(30.0);
    assert_eq!(exposed(&mut host), vec![9, 10, 11, 12, 13, 14]);
}

#[test]
fn the_scroll_is_clamped_to_the_documents_new_height_every_frame() {
    let mut host = unlaid(numbered(20));
    host.prepare();
    assert_eq!(host.frame_state().max_scroll(), 500.0);
    host.frame_state_mut().set_scroll_y(500.0);

    let from = host.editor.document().block(10).unwrap().range.start;
    let to = host.editor.document().len();
    host.editor.document_mut().delete(from..to).unwrap();
    host.prepare();
    assert_eq!(host.frame_state().max_scroll(), 200.0);
    assert_eq!(host.frame_state().scroll_y(), 200.0);
}

#[test]
fn a_frame_the_clamp_scrolled_lays_out_what_it_shows_before_it_settles_the_scroll() {
    let word = "a".repeat(21);
    let text = format!("{word} {word}");
    let texts: Vec<&str> = (0..40).map(|_| text.as_str()).collect();
    let mut host = unlaid(paragraphs(&texts));
    host.prepare();
    for _ in 0..4 {
        host.frame_state_mut().set_scroll_y(f32::MAX);
        host.prepare();
    }
    let from = host.editor.document().block(30).unwrap().range.start - 1;
    let to = host.editor.document().len();
    host.editor.document_mut().delete(from..to).unwrap();
    let first = exposed(&mut host);
    let scroll = host.frame_state().scroll_y();
    assert_eq!(scroll, host.frame_state().max_scroll());

    let second = exposed(&mut host);
    assert_eq!(host.frame_state().stats().blocks_laid_out, 0);
    assert_eq!(host.frame_state().scroll_y(), scroll);
    assert_eq!(second, first);
    assert_eq!(second.last(), Some(&29));
}

#[test]
fn a_reveal_runs_after_the_clamp_and_wins_over_it() {
    let mut host = unlaid(numbered(20));
    host.prepare();
    host.frame_state_mut().set_scroll_y(10_000.0);
    host.reveal_caret();
    host.prepare();
    assert_eq!(host.frame_state().scroll_y(), 0.0);
}

#[test]
fn a_reveal_that_moved_the_viewport_lays_the_new_region_out_before_it_is_exposed() {
    let mut host = unlaid(numbered(50));
    host.prepare();
    let block = host.editor.document().block(30).unwrap().range.start + 1;
    host.editor
        .execute(Command::MoveTo {
            pos: block,
            extend: false,
        })
        .unwrap();
    host.reveal_caret();
    let prepared = host.prepare();
    let exposed: Vec<usize> = prepared.blocks.iter().map(|(i, _, _)| *i).collect();
    assert!(
        exposed.contains(&30),
        "the block the reveal scrolled to is exposed and laid out: {exposed:?}"
    );
    assert!(host.frame_state().scroll_y() > 0.0);
}

#[test]
fn a_reveal_reports_the_scroll_unsettled_until_it_stops_moving() {
    let mut host = unlaid(numbered(50));
    assert!(
        host.prepare().scroll_settled,
        "a frame that asked for nothing and scrolled nowhere is settled"
    );

    let block = host.editor.document().block(40).unwrap().range.start + 1;
    host.editor
        .execute(Command::MoveTo {
            pos: block,
            extend: false,
        })
        .unwrap();
    host.reveal_caret();
    assert!(
        !host.prepare().scroll_settled,
        "the frame that first revealed the caret moved the page"
    );

    let mut passes = 1;
    loop {
        host.reveal_caret();
        if host.prepare().scroll_settled {
            break;
        }
        passes += 1;
        assert!(passes < 8, "the reveal never settled");
    }
    let settled = host.frame_state().scroll_y();
    host.reveal_caret();
    let prepared = host.prepare();
    assert!(prepared.scroll_settled);
    assert_eq!(
        host.frame_state().scroll_y(),
        settled,
        "a settled frame prepared again draws the same page"
    );
}

type Seen = (u64, f32, Option<f32>);

#[derive(Default)]
struct Spy {
    prepaints: Rc<RefCell<Vec<Seen>>>,
    focus: Rc<RefCell<Vec<bool>>>,
}

impl Extension for Spy {
    fn prepaint(&mut self, frame: &Frame, host: &mut Host<'_>) {
        self.prepaints.borrow_mut().push((
            frame.frame,
            frame.scroll_y,
            host.viewport().map(|v| v.height),
        ));
    }

    fn focus_changed(&mut self, focused: bool, _host: &mut Host<'_>) {
        self.focus.borrow_mut().push(focused);
    }
}

fn unfocused(host: &mut TestHost) {
    host.set_focused(false);
    host.prepare();
    host.set_focused(true);
}

#[test]
fn a_focus_change_reaches_the_extensions_once_and_only_when_it_changed() {
    let mut host = unlaid(numbered(10));
    let spy = Spy::default();
    let seen = spy.focus.clone();
    host.extensions_mut().push(Box::new(spy));

    unfocused(&mut host);
    assert_eq!(*seen.borrow(), Vec::<bool>::new());
    host.prepare();
    assert_eq!(*seen.borrow(), vec![true]);
    host.prepare();
    host.prepare();
    assert_eq!(*seen.borrow(), vec![true]);
    unfocused(&mut host);
    assert_eq!(*seen.borrow(), vec![true, false]);
}

#[test]
fn an_extensions_prepaint_sees_the_frame_before_the_scroll_is_settled() {
    let mut host = unlaid(numbered(20));
    let spy = Spy::default();
    let seen = spy.prepaints.clone();
    host.extensions_mut().push(Box::new(spy));

    let first = host.prepare();
    assert_eq!(*seen.borrow(), vec![(1, 0.0, None)]);
    assert_eq!(first.frame.frame, 1);
    assert_eq!(first.frame.scroll_y, 0.0);
    assert_eq!(first.viewport.height, HEIGHT);

    let bottom = host.frame_state().max_scroll();
    host.frame_state_mut().set_scroll_y(bottom);
    let raw = host.frame_state().scroll_y();
    assert!(raw > 0.0);
    host.reveal_caret();
    let second = host.prepare();
    assert_eq!(*seen.borrow(), vec![(1, 0.0, None), (2, raw, Some(HEIGHT))]);
    assert_eq!(second.frame.scroll_y, host.frame_state().scroll_y());
    assert_eq!(second.frame.scroll_y, 0.0);
}

#[test]
fn a_cell_selection_is_one_hull_and_no_selection_quads() {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id: TableId = doc.insert_table(doc.len(), 3, 2).unwrap();
    let mut host = unlaid(doc);
    host.prepare();

    let block_of = |doc: &Document, row: usize, col: usize| {
        doc.table(&id)
            .expect("a table")
            .cell_at(row, col)
            .expect("in the grid")
            .first_block()
            .expect("a stored cell")
    };
    let anchor = {
        let index = block_of(host.editor.document(), 0, 0);
        host.editor.document().block(index).unwrap().range.start + 1
    };
    let head = {
        let index = block_of(host.editor.document(), 1, 1);
        host.editor.document().block(index).unwrap().range.start + 1
    };
    host.editor
        .execute(Command::SelectCells { anchor, head })
        .unwrap();
    assert!(matches!(host.editor.selection(), Selection::Cells(_)));

    let prepared = host.prepare();
    let hull = prepared
        .decorations
        .cell_selection
        .expect("a cell selection covers one rectangle");
    let table = host.layout.table_box(&id).expect("a laid-out table");
    assert_eq!(hull.y, table.y);
    assert_eq!(hull.height, table.row_y[2] - table.row_y[0]);
    assert_eq!(hull.width, table.width());
    assert!(prepared.decorations.selection.is_empty());
    assert!(prepared.decorations.caret.is_none());
    assert_eq!(prepared.decorations.tables.len(), 1);
}

#[test]
fn a_table_outside_the_exposed_window_is_culled() {
    let mut doc = numbered(20);
    let _id: TableId = doc.insert_table(doc.len(), 2, 2).unwrap();
    let mut host = unlaid(doc);

    let prepared = host.prepare();
    assert!(
        prepared.decorations.tables.is_empty(),
        "a table below the window draws nothing"
    );

    let table = host.layout.tables().first().expect("a laid-out table");
    let y = table.y;
    host.frame_state_mut().set_scroll_y(y);
    let prepared = host.prepare();
    assert_eq!(prepared.decorations.tables.len(), 1);
}

#[test]
fn extensions_owning_input_draw_no_caret_no_selection_and_no_chips() {
    let mut host = unlaid(numbered(10));
    let doc_start = host.editor.document().block(0).unwrap().range.start + 1;
    host.editor
        .execute(Command::MoveTo {
            pos: doc_start,
            extend: false,
        })
        .unwrap();
    host.editor
        .execute(Command::MoveTo {
            pos: doc_start + 5,
            extend: true,
        })
        .unwrap();

    let editing = host.prepare();
    assert!(!editing.decorations.selection.is_empty());

    host.set_input_owner(InputOwner::Extensions);
    let delegated = host.prepare();
    assert!(delegated.decorations.selection.is_empty());
    assert!(delegated.decorations.caret.is_none());
    assert!(delegated.decorations.selected_atoms.is_empty());
    assert_eq!(delegated.frame.input, InputOwner::Extensions);
}

#[test]
fn the_frame_counter_the_timings_and_the_column_are_this_frames() {
    let mut host = unlaid(numbered(20));
    let clock = ManualClock::new(0);
    host.set_clock(clock.clone());
    assert_eq!(host.frame_state().viewport(), None);
    assert!(host.frame_state().first_layout_time().is_none());

    let first = host.prepare();
    assert_eq!(first.frame.frame, 1);
    assert_eq!(host.frame_state().stats().frame, 1);
    assert_eq!(
        host.frame_state().stats().blocks_painted,
        first.blocks.len()
    );
    assert_eq!(
        host.frame_state().stats().rows_painted,
        first.blocks.iter().map(|(_, _, l)| l.rows()).sum::<usize>()
    );
    assert_eq!(host.frame_state().stats().paint, std::time::Duration::ZERO);
    assert_eq!(host.frame_state().stats().a11y, None);
    assert!(host.frame_state().first_layout_time().is_some());
    let viewport = host.frame_state().viewport().expect("the column is fixed");
    assert_eq!(viewport.height, HEIGHT);
    assert_eq!(viewport.content_width, WIDTH);

    clock.advance(16);
    let second = host.prepare();
    assert_eq!(second.frame.frame, 2);
    assert_eq!(host.frame_state().stats().blocks_laid_out, 0);
    assert_eq!(first.frame.dt, std::time::Duration::ZERO);
    assert_eq!(second.frame.dt, std::time::Duration::from_millis(16));
}

#[test]
fn a_requested_layout_all_runs_in_the_next_frame_and_reports_what_it_shaped() {
    let mut host = unlaid(numbered(20));
    host.prepare();
    assert_eq!(host.frame_state().layout_all_result(), None);
    host.frame_state_mut().request_layout_all();
    host.prepare();
    let (_, blocks) = host.frame_state().layout_all_result().expect("it ran");
    assert_eq!(blocks, 20);
    host.prepare();
    assert_eq!(
        host.frame_state().layout_all_result().map(|(_, n)| n),
        Some(20)
    );
}

#[test]
fn every_decoration_the_frame_reports_is_in_the_list_it_drew() {
    let mut host = unlaid(numbered(10));
    let doc_start = host.editor.document().block(0).unwrap().range.start + 1;
    host.editor
        .execute(Command::MoveTo {
            pos: doc_start,
            extend: false,
        })
        .unwrap();
    host.editor
        .execute(Command::MoveTo {
            pos: doc_start + 4,
            extend: true,
        })
        .unwrap();
    let prepared = host.prepare();
    let quads: Vec<_> = prepared
        .steps
        .iter()
        .filter_map(|s| match s {
            proseframe::adapter::front_end::paint::Step::Quad(q) => Some(q.rect),
            _ => None,
        })
        .collect();
    assert!(!prepared.decorations.selection.is_empty());
    for rect in &prepared.decorations.selection {
        assert!(
            quads.contains(rect),
            "the selection rectangle {rect:?} is one of the list's quads"
        );
    }
}

#[test]
fn a_change_of_device_scale_drops_every_layout() {
    let mut host = unlaid(numbered(6));
    host.prepare();
    let invalidations = host.layout.invalidations();
    assert_eq!(host.layout.scale(), 1.0);

    host.prepare();
    assert_eq!(
        host.layout.invalidations(),
        invalidations,
        "the same scale is not a change"
    );

    host.set_scale(2.0);
    host.prepare();
    assert_eq!(host.layout.scale(), 2.0);
    assert!(
        host.layout.invalidations() > invalidations,
        "a different scale is"
    );
    assert!(
        host.frame_state().stats().blocks_painted > 0,
        "and the page is shaped again rather than left empty"
    );
}

#[test]
fn a_shaper_that_changes_its_generation_has_every_line_shaped_again() {
    let generation = Rc::new(Cell::new(0));
    let mut typography = typography();
    typography.max_width = WIDTH;
    let aging = Aging {
        inner: SHAPER,
        generation: generation.clone(),
    };
    let mut host = TestHost::with(numbered(6), typography, aging);
    host.size = (WIDTH, HEIGHT);
    host.prepare();
    let invalidations = host.layout.invalidations();
    let painted = host.frame_state().stats().blocks_painted;
    assert!(painted > 0);

    host.prepare();
    assert_eq!(
        host.layout.invalidations(),
        invalidations,
        "the same generation is not a change"
    );

    generation.set(1);
    host.prepare();
    assert!(
        host.layout.invalidations() > invalidations,
        "a different one drops every layout"
    );
    assert_eq!(
        host.frame_state().stats().blocks_painted,
        painted,
        "and the same page comes back, shaped again"
    );
}

fn commented(n: usize) -> Document {
    let mut schema = proseframe::model::Schema::builtin();
    schema
        .add_mark(proseframe::model::MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    for i in 0..n {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        let start = doc.len();
        doc.insert(start, &format!("block {i}")).unwrap();
        doc.annotate(
            start..start + 5,
            &proseframe::model::Annotation::new("comment", proseframe::model::Payload::new()),
        )
        .unwrap();
    }
    doc
}

#[test]
fn a_drawn_kind_is_measured_into_rows_on_screen_and_an_undrawn_one_is_not_read() {
    let mut host = unlaid(commented(20));
    assert!(
        host.prepare().annotations.is_empty(),
        "no extension draws comments, so none is measured"
    );
    host.layout.draw_annotations("suggestion");
    assert!(
        host.prepare().annotations.is_empty(),
        "another kind drawn is not this one"
    );

    host.layout.draw_annotations("comment");
    let prepared = host.prepare();
    assert_eq!(prepared.annotations.len(), 4);
    for (i, annotation) in prepared.annotations.iter().enumerate() {
        assert_eq!(annotation.kind, "comment");
        let [row] = annotation.rows.as_slice() else {
            panic!("one row each: {:?}", annotation.rows);
        };
        assert_eq!(row.row.block, i);
        assert_eq!(row.line.width, 50.0, "\"block\" is five characters");
        let block = host.layout.ensure_block(host.editor.document(), i, &SHAPER);
        let top = host.layout.block_top(i);
        assert_eq!(row.baseline, block.baseline_y(top, 0));
    }

    assert!(host.layout.stop_drawing_annotations("comment"));
    assert!(host.prepare().annotations.is_empty());
}

#[test]
fn a_drawn_kind_over_a_long_document_lays_out_only_what_is_exposed() {
    let mut host = unlaid(commented(2_000));
    host.prepare();
    let laid_out = host.layout.layouts_performed();
    host.layout.draw_annotations("comment");
    let prepared = host.prepare();
    assert_eq!(host.layout.layouts_performed(), laid_out);
    assert_eq!(prepared.annotations.len(), prepared.blocks.len());
}

#[test]
fn a_wrapped_annotation_has_a_row_each_and_a_dangling_one_none() {
    let mut schema = proseframe::model::Schema::builtin();
    schema
        .add_mark(proseframe::model::MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    let text = "a long run of words ".repeat(5);
    doc.insert(1, &text).unwrap();
    let end = doc.len() - 1;
    let id = doc
        .annotate(
            1..end,
            &proseframe::model::Annotation::new("comment", proseframe::model::Payload::new()),
        )
        .unwrap();
    let mut host = unlaid(doc);
    host.layout.draw_annotations("comment");
    let prepared = host.prepare();
    let rows = &prepared.annotations[0].rows;
    assert!(rows.len() >= 2, "the text wraps: {rows:?}");
    assert!(
        rows.windows(2).all(|w| w[0].line.y < w[1].line.y),
        "one per row, in document order: {rows:?}"
    );

    host.editor.document_mut().delete(1..end).unwrap();
    assert!(
        host.editor
            .document()
            .annotation(&id)
            .unwrap()
            .is_dangling()
    );
    assert!(host.prepare().annotations.is_empty());
}

fn long_host() -> TestHost {
    let text = "abcd ".repeat(24);
    let mut doc = testing::fresh();
    for i in 0..400 {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        doc.insert(doc.len(), &text).unwrap();
    }
    doc.take_changes();
    TestHost::new(doc)
}

fn first_on_screen(p: &Prepared) -> Option<(usize, f32)> {
    let scroll = p.frame.scroll_y;
    p.blocks
        .iter()
        .map(|(i, o, _)| (*i, o.1 - scroll))
        .find(|(_, y)| *y >= -40.0)
}

fn scrolled_with_a_selection_from_the_top() -> (TestHost, usize) {
    let mut host = long_host();
    host.prepare();
    host.frame_state_mut().set_scroll_y(10_000.0);
    let before = host.prepare();
    let head_block = before.blocks[before.blocks.len() / 2].0;
    let start = host.block_start(head_block).unwrap();
    host.select(1, start + 3);
    (host, head_block)
}

#[test]
fn a_selection_reaching_unmeasured_blocks_is_drawn_on_its_text() {
    let (mut host, head_block) = scrolled_with_a_selection_from_the_top();
    let frame = host.prepare();
    let text_top = frame
        .blocks
        .iter()
        .find(|(i, _, _)| *i == head_block)
        .map(|(_, o, l)| o.1 + l.text_y)
        .expect("the head's block is exposed");
    assert!(
        frame
            .decorations
            .selection
            .iter()
            .any(|r| (r.y - text_top).abs() < 0.01),
        "a selection row lines up with the head block's first row at y = {text_top}"
    );
}

#[test]
fn a_selection_reaching_unmeasured_blocks_keeps_the_page_still() {
    let (mut host, _) = scrolled_with_a_selection_from_the_top();
    let a = host.prepare();
    let b = host.prepare();
    assert_eq!(first_on_screen(&a), first_on_screen(&b));
}

#[test]
fn a_resize_keeps_the_page_still_with_a_selection_or_a_caret_above() {
    for caret_above in [false, true] {
        let mut host = long_host();
        if caret_above {
            host.select(3, 3);
        }
        host.prepare();
        for k in 1..=17 {
            host.frame_state_mut().set_scroll_y(600.0 * k as f32);
            host.prepare();
        }
        if !caret_above {
            let frame = host.prepare();
            let head_block = frame.blocks[frame.blocks.len() / 2].0;
            let start = host.block_start(head_block).unwrap();
            host.select(1, start + 3);
            host.prepare();
        }
        host.size.0 = 300.0;
        let resized = host.prepare();
        let after = host.prepare();
        assert_eq!(
            first_on_screen(&resized),
            first_on_screen(&after),
            "caret above: {caret_above}"
        );
    }
}

#[test]
fn a_selection_over_the_whole_document_costs_what_the_viewport_shows() {
    let mut host = long_host();
    host.prepare();
    let end = host.editor.document().len();
    host.select(1, end);
    host.prepare();
    for width in [490.0, 480.0, 470.0] {
        host.size.0 = width;
        let before = host.layout.layouts_performed();
        host.prepare();
        let shaped = host.layout.layouts_performed() - before;
        assert!(shaped < 40, "a resize frame shaped {shaped} of 400 blocks");
    }
    let frame = host.prepare();
    let exposed_rows: usize = frame.blocks.iter().map(|(_, _, l)| l.rows()).sum();
    let selection = host.theme().selection;
    let quads = frame
        .steps
        .iter()
        .filter(|s| matches!(s, proseframe::adapter::front_end::paint::Step::Quad(q) if q.fill == selection))
        .count();
    assert!(
        quads <= exposed_rows + 2,
        "{quads} selection quads for {exposed_rows} exposed rows"
    );
}

#[test]
fn a_nan_or_negative_size_is_an_empty_viewport() {
    for size in [
        (f32::NAN, f32::NAN),
        (500.0, f32::NAN),
        (f32::NAN, 600.0),
        (-5.0, -5.0),
    ] {
        let mut host = TestHost::new(numbered(400));
        host.size = size;
        let before = host.layout.layouts_performed();
        let prepared = host.prepare();
        let laid = host.layout.layouts_performed() - before;
        assert!(laid < 100, "{size:?}: laid out {laid} of 400");
        assert!(prepared.blocks.len() < 100, "{size:?}");
        assert!(prepared.viewport.content_width.is_finite(), "{size:?}");
        assert!(prepared.viewport.height == 0.0 || size.1 == 600.0);
        assert!(host.frame_state().scroll_y().is_finite());
    }
}

struct Band {
    own_selection: bool,
}

impl proseframe::engine::hidden::HiddenText for Band {
    fn hidden(&self, doc: &Contents) -> Vec<proseframe::engine::hidden::HiddenRange> {
        use proseframe::engine::hidden::{HiddenRange, Placeholder};
        let (Some(before), Some(block)) = (doc.block(0), doc.block(1)) else {
            return Vec::new();
        };
        let mut band = Placeholder::block(40.0, "band");
        if self.own_selection {
            band = band.drawing_own_selection();
        }
        vec![
            HiddenRange::folded(proseframe::model::Range::new(
                before.range.end,
                block.range.end,
            ))
            .with_placeholder(band),
        ]
    }
}

#[test]
fn a_band_that_draws_its_own_selection_gets_no_fill() {
    for own_selection in [false, true] {
        let mut host = unlaid(numbered(3));
        host.editor
            .set_hidden_text("band", Rc::new(Band { own_selection }));
        let (from, to) = {
            let doc = host.editor.document();
            (
                doc.block(0).unwrap().range.end,
                doc.block(1).unwrap().range.end,
            )
        };
        host.editor.set_selection(Selection::new(from, to)).unwrap();
        let prepared = host.prepare();
        let band = prepared
            .decorations
            .selection
            .iter()
            .any(|rect| (rect.height - 40.0).abs() < 0.5);
        assert_eq!(band, !own_selection, "own_selection: {own_selection}");
        let placeholders = host.layout.placeholders_in(0.0..HEIGHT);
        assert!(
            placeholders
                .iter()
                .any(|p| p.band && p.placeholder.draws_own_selection == own_selection),
            "{placeholders:?}"
        );
    }
}

fn mixed_heights(blocks: usize) -> Document {
    let wide = "a".repeat(21);
    let rows: Vec<String> = (0..blocks)
        .map(|i| vec![wide.as_str(); 1 + i * 7 % 5].join(" "))
        .collect();
    let blocks: Vec<(BlockType, &str)> = rows
        .iter()
        .enumerate()
        .map(|(i, text)| match i % 4 {
            0 => (BlockType::Heading { level: 1 }, text.as_str()),
            _ => (BlockType::Paragraph, text.as_str()),
        })
        .collect();
    document(&blocks)
}

type Placed = (f32, f32, Vec<(usize, (f32, f32))>);

fn placed(host: &mut TestHost) -> Placed {
    let prepared = host.prepare();
    let state = host.frame_state();
    (
        state.scroll_y(),
        state.max_scroll(),
        prepared.blocks.iter().map(|(i, at, _)| (*i, *at)).collect(),
    )
}

#[test]
fn an_offset_set_before_the_first_frame_is_where_that_frame_opens() {
    enum Lands {
        WhereDrawingThenScrollingDoes,
        AtTheEnd,
        AtTheTop,
    }
    use Lands::*;
    let cases = [
        (200, 0.0, None, 45.0, WhereDrawingThenScrollingDoes),
        (200, 0.0, None, 3000.0, WhereDrawingThenScrollingDoes),
        (200, 400.0, None, 3000.0, WhereDrawingThenScrollingDoes),
        (200, 400.0, Some(20), 3000.0, WhereDrawingThenScrollingDoes),
        (200, 0.0, Some(150), 3000.0, WhereDrawingThenScrollingDoes),
        (200, 0.0, None, 1_000_000.0, AtTheEnd),
        (200, 400.0, None, f32::MAX, AtTheEnd),
        (200, 0.0, None, -50.0, AtTheTop),
        (1, 0.0, None, 300.0, AtTheTop),
    ];
    for (blocks, overscan, caret, y, lands) in cases {
        let case = format!("{blocks} blocks, overscan {overscan}, caret in {caret:?}, at {y}");
        let open = || {
            let mut host = unlaid(mixed_heights(blocks));
            host.frame_state_mut().set_overscan(overscan);
            if let Some(block) = caret {
                let at = host.block_start(block).unwrap();
                host.select(at, at);
            }
            host
        };
        let mut host = open();
        host.frame_state_mut().set_scroll_y(y);
        assert_eq!(host.frame_state().scroll_y(), y.max(0.0), "{case}");
        let first = placed(&mut host);
        match lands {
            WhereDrawingThenScrollingDoes => {
                let mut scrolled = open();
                scrolled.prepare();
                scrolled.frame_state_mut().set_scroll_y(y);
                assert_eq!(first, placed(&mut scrolled), "{case}");
            }
            AtTheEnd => {
                assert_eq!(first.0, first.1, "{case}");
                assert_eq!(first.2.last().unwrap().0, blocks - 1, "{case}");
            }
            AtTheTop => assert_eq!(first.0, 0.0, "{case}"),
        }
        assert_eq!(placed(&mut host), first, "{case}: a later frame moves it");
    }
}

#[test]
fn scrolling_before_the_first_frame_adds_up_and_a_frame_with_no_room_keeps_it() {
    let mut host = unlaid(numbered(50));
    host.frame_state_mut().set_scroll_y(400.0);
    host.frame_state_mut().scroll_by(50.0);
    for size in [(0.0, 0.0), (WIDTH, 0.0), (0.0, HEIGHT)] {
        host.size = size;
        assert!(host.prepare().scroll_settled, "{size:?}");
        assert_eq!(host.frame_state().scroll_y(), 450.0, "{size:?}");
    }
    host.size = (WIDTH, HEIGHT);
    assert_eq!(exposed(&mut host), vec![15, 16, 17, 18]);
    assert_eq!(host.frame_state().scroll_y(), 450.0);
    host.frame_state_mut().scroll_by(10_000.0);
    assert_eq!(host.frame_state().scroll_y(), 1400.0);
}

#[test]
fn a_reveal_asked_for_before_the_first_frame_wins_over_the_offset_it_opens_at() {
    for size in [(WIDTH, HEIGHT), (WIDTH, 0.0)] {
        let mut host = unlaid(numbered(50));
        host.size = size;
        host.frame_state_mut().set_scroll_y(900.0);
        host.reveal_caret();
        host.prepare();
        host.size = (WIDTH, HEIGHT);
        assert_eq!(exposed(&mut host).first(), Some(&0), "{size:?}");
    }
}
