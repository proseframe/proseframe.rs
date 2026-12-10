use crate::support::paragraphs;
use std::cell::Cell;
use std::rc::Rc;

use proseframe::adapter::front_end::FrontEnd;
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::engine::{Command, SurfaceConfig};
use proseframe::extension::glyphs::row_glyphs_at;
use proseframe::extension::layout::{DecorationKind, DocumentLayout};
use proseframe::extension::shaper::Shaper;
use proseframe::model::{Contents, Document, Mark, Payload, builtin, testing};
use proseframe::view::MonoShaper;
use proseframe::view::clock::ManualClock;
use proseframe::view::fit::Sizing;
use proseframe::view::reflow::{
    BlockRole, Curve, Moment, Order, Page, PieceKind, Reflow, ReflowClock, ReflowTuning, Span,
    Spring,
};
use proseframe::view::test_host::{Drawn, TestHost};

const WIDTH: f32 = 300.0;
const CHAR: f32 = 10.0;
const LINE: f32 = 20.0;

struct Switch {
    on: Rc<Cell<bool>>,
    ranges: Vec<HiddenRange>,
}

impl HiddenText for Switch {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        if self.on.get() {
            self.ranges.clone()
        } else {
            Vec::new()
        }
    }
}

fn find(doc: &Document, word: &str) -> std::ops::Range<usize> {
    for block in doc.blocks() {
        let text = doc.block_text(block.index).unwrap_or_default();
        if let Some(byte) = text.find(word) {
            let start = block.range.start + 1 + text[..byte].chars().count();
            return start..start + word.chars().count();
        }
    }
    panic!("{word:?} is not in the document");
}

struct Rig {
    host: TestHost,
    clock: ManualClock,
    on: Rc<Cell<bool>>,
}

impl Rig {
    fn new(doc: Document, ranges: impl FnOnce(&Document) -> Vec<HiddenRange>) -> Rig {
        let ranges = ranges(&doc);
        let mut host = TestHost::new(doc);
        host.size = (WIDTH, 2000.0);
        let clock = ManualClock::new(0);
        host.set_clock(clock.clone());
        host.set_reduced_motion(false);
        let on = Rc::new(Cell::new(false));
        host.editor.set_hidden_text(
            "switch",
            Rc::new(Switch {
                on: on.clone(),
                ranges,
            }),
        );
        host.set_reflow(true);
        host.prepare();
        Rig { host, clock, on }
    }

    fn band(&self) -> (f32, f32) {
        let scroll = self.host.frame_state().scroll_y();
        let padding = self.host.layout.typography().padding;
        (scroll - padding, scroll - padding + self.host.size.1)
    }

    fn switch(&mut self, on: bool) -> Rc<Reflow> {
        self.on.set(on);
        self.host.editor.rehide();
        self.host.prepare();
        self.host
            .reflow()
            .current()
            .cloned()
            .expect("a motion runs")
    }

    fn switch_without_motion(&mut self, on: bool) {
        self.host.set_reflow(false);
        self.on.set(on);
        self.host.editor.rehide();
        self.host.prepare();
        self.host.set_reflow(true);
    }

    fn page(&mut self) -> Vec<Glyph> {
        let band = self.band();
        page(&mut self.host.layout, band)
    }

    fn tuning(&self) -> ReflowTuning {
        self.host.reflow().tuning().clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Glyph {
    block: usize,
    byte: usize,
    x: f32,
    y: f32,
    alpha: f32,
}

fn page(layout: &mut DocumentLayout, band: (f32, f32)) -> Vec<Glyph> {
    let mut out = Vec::new();
    for (index, place, block) in layout.laid_out_places_in(band.0..band.1) {
        for row in 0..block.rows() {
            for g in row_glyphs_at(&block, place.x, place.y, row) {
                out.push(Glyph {
                    block: index,
                    byte: g.byte_index,
                    x: g.x,
                    y: g.y,
                    alpha: 1.0,
                });
            }
        }
    }
    sorted(out)
}

fn drawn(moment: &Moment) -> Vec<Glyph> {
    let mut out = Vec::new();
    for block in moment.blocks() {
        if block.role != BlockRole::Moves {
            continue;
        }
        for row in 0..block.layout.rows() {
            for g in row_glyphs_at(&block.layout, block.origin.0, block.origin.1, row) {
                out.push(Glyph {
                    block: block.index,
                    byte: g.byte_index,
                    x: g.x,
                    y: g.y,
                    alpha: block.alpha,
                });
            }
        }
    }
    let mut draws = Vec::new();
    moment.glyphs(&mut draws);
    for d in draws {
        out.push(Glyph {
            block: d.block,
            byte: d.byte_index,
            x: d.x,
            y: d.y,
            alpha: d.opacity,
        });
    }
    sorted(out)
}

fn picture(reflow: &Rc<Reflow>, p: f32, tuning: &ReflowTuning) -> Vec<Glyph> {
    drawn(&Moment::new(reflow.clone(), p, tuning))
}

fn opaque(glyphs: &[Glyph]) -> Vec<Glyph> {
    glyphs.iter().copied().filter(|g| g.alpha > 0.999).collect()
}

fn sorted(mut glyphs: Vec<Glyph>) -> Vec<Glyph> {
    glyphs.sort_by(|a, b| {
        (a.block, a.byte)
            .cmp(&(b.block, b.byte))
            .then(a.y.total_cmp(&b.y))
            .then(a.x.total_cmp(&b.x))
    });
    glyphs
}

#[track_caller]
fn assert_same_page(drawn: &[Glyph], expected: &[Glyph], what: &str) {
    assert_eq!(
        drawn.len(),
        expected.len(),
        "{what}: {} glyphs drawn, {} on the page",
        drawn.len(),
        expected.len()
    );
    for (d, e) in drawn.iter().zip(expected) {
        assert!(
            d.block == e.block
                && d.byte == e.byte
                && (d.x - e.x).abs() < 0.01
                && (d.y - e.y).abs() < 0.01,
            "{what}: drew {d:?} where the page has {e:?}"
        );
    }
}

fn spoken() -> Document {
    paragraphs(&[
        "so um we went down to the the river on uh saturday early",
        "it was freezing and we had forgotten the flask",
        "the mist sat on the water until almost ten",
    ])
}

fn fillers(doc: &Document) -> Vec<HiddenRange> {
    ["um ", "the the", "uh "]
        .iter()
        .map(|w| {
            let mut r = find(doc, w);
            if *w == "the the" {
                r.end = r.start + 4;
            }
            HiddenRange::omitted(r)
        })
        .collect()
}

fn curves() -> Vec<Curve> {
    let mut out = Curve::NAMED.to_vec();
    out.push(Curve::Bezier(0.3, -0.4, 0.2, 1.4));
    out.push(Curve::Spring(Spring::new(300.0, 12.0, 1.0)));
    out.push(Curve::Spring(Spring::new(500.0, 60.0, 2.0)));
    out.push(Curve::custom(|t| t.sqrt()));
    out
}

#[test]
fn at_progress_zero_every_glyph_is_where_it_was_and_at_one_where_it_is() {
    for on in [true, false] {
        let mut rig = Rig::new(spoken(), fillers);
        if !on {
            rig.switch_without_motion(true);
        }
        let tuning = rig.tuning();
        let before = rig.page();
        let reflow = rig.switch(on);
        let after = rig.page();
        let what = if on { "hiding" } else { "showing" };
        assert_same_page(
            &opaque(&picture(&reflow, 0.0, &tuning)),
            &before,
            &format!("{what} at 0"),
        );
        assert_same_page(
            &opaque(&picture(&reflow, 1.0, &tuning)),
            &after,
            &format!("{what} at 1"),
        );
        for p in [0.0, 1.0] {
            assert!(
                picture(&reflow, p, &tuning).iter().all(|g| g.alpha > 0.999),
                "{what}: a glyph half faded at {p}"
            );
        }
        for curve in curves() {
            for order in Order::ALL {
                let mut t = tuning.clone();
                t.movement = curve.clone();
                t.fade = curve.clone();
                t.words.order = order;
                t.blocks.order = order;
                let what = format!("{what} under {curve:?}, {order:?}");
                assert_same_page(&opaque(&picture(&reflow, 0.0, &t)), &before, &what);
                assert_same_page(&opaque(&picture(&reflow, 1.0, &t)), &after, &what);
            }
        }
    }
}

#[test]
fn a_piece_is_a_maximal_run_that_keeps_its_rows_and_its_offsets() {
    let mut rig = Rig::new(paragraphs(&["so um we went"]), |doc| {
        vec![HiddenRange::omitted(find(doc, "um "))]
    });
    let reflow = rig.switch(true);
    let kinds: Vec<(PieceKind, usize, (f32, f32))> = reflow
        .pieces
        .iter()
        .map(|p| (p.kind, p.glyphs.len(), p.moves))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (PieceKind::Slide, 3, (0.0, 0.0)),
            (PieceKind::Slide, 7, (-3.0 * CHAR, 0.0)),
            (PieceKind::Hide, 3, (0.0, 0.0)),
        ]
    );
    assert!(reflow.pieces.iter().all(|p| p.line.is_some()));
}

#[test]
fn hiding_moves_pieces_up_a_line_off_to_the_left_and_in_from_the_right() {
    let mut rig = Rig::new(spoken(), fillers);
    let reflow = rig.switch(true);
    let tuning = rig.tuning();
    let ups: Vec<_> = reflow
        .pieces
        .iter()
        .filter(|p| p.kind == PieceKind::Up)
        .collect();
    assert!(
        !ups.is_empty(),
        "the first paragraph re-breaks: {reflow:#?}"
    );
    assert!(
        reflow.pieces.iter().all(|p| p.kind != PieceKind::Down),
        "hiding moves nothing to a later line"
    );
    for piece in ups {
        assert!(piece.rows.1 < piece.rows.0);
        check_line_change(&reflow, piece, &tuning, -1.0);
    }
}

#[test]
fn showing_moves_pieces_down_a_line_off_to_the_right_and_in_from_the_left() {
    let mut rig = Rig::new(spoken(), fillers);
    rig.switch_without_motion(true);
    let reflow = rig.switch(false);
    let tuning = rig.tuning();
    let downs: Vec<_> = reflow
        .pieces
        .iter()
        .filter(|p| p.kind == PieceKind::Down)
        .collect();
    assert!(!downs.is_empty(), "the first paragraph re-breaks");
    assert!(
        reflow.pieces.iter().all(|p| p.kind != PieceKind::Up),
        "showing moves nothing to an earlier line"
    );
    for piece in downs {
        assert!(piece.rows.1 > piece.rows.0);
        check_line_change(&reflow, piece, &tuning, 1.0);
    }
}

fn check_line_change(
    reflow: &Rc<Reflow>,
    piece: &proseframe::view::reflow::Piece,
    tuning: &ReflowTuning,
    dir: f32,
) {
    let t = reflow.timeline(tuning);
    let first = reflow.glyphs[piece.glyphs.start];
    let (old_x, new_x) = (first.x - piece.moves.0, first.x);
    let (old_y, new_y) = (first.y - piece.moves.1, first.y);
    let draws_at = |p: f32| {
        let mut draws = Vec::new();
        Moment::new(reflow.clone(), p, tuning).glyphs(&mut draws);
        draws
            .into_iter()
            .filter(|d| d.block == piece.block && d.byte_index == first.byte_index)
            .collect::<Vec<_>>()
    };
    let leaving = (t.leave.start + t.leave.end) / 2.0;
    let on_old: Vec<_> = draws_at(leaving)
        .into_iter()
        .filter(|d| (d.y - old_y).abs() <= (d.y - new_y).abs())
        .collect();
    assert_eq!(on_old.len(), 1, "one copy on the old line at {leaving}");
    assert!(
        (on_old[0].x - old_x) * dir > 1.0,
        "leaving {}: at {} from {old_x}",
        if dir > 0.0 { "right" } else { "left" },
        on_old[0].x
    );
    assert!(on_old[0].opacity < 1.0 && on_old[0].opacity > 0.0);
    let entering = (t.enter.start + t.enter.end) / 2.0;
    let on_new: Vec<_> = draws_at(entering)
        .into_iter()
        .filter(|d| (d.y - new_y).abs() < (d.y - old_y).abs())
        .collect();
    assert_eq!(on_new.len(), 1, "one copy on the new line at {entering}");
    assert!(
        (new_x - on_new[0].x) * dir > 1.0,
        "entering from the {}: at {} for {new_x}",
        if dir > 0.0 { "left" } else { "right" },
        on_new[0].x
    );
    let end = draws_at(1.0);
    assert_eq!(end.len(), 1);
    assert!((end[0].x - new_x).abs() < 0.01 && (end[0].y - new_y).abs() < 0.01);
}

#[test]
fn hidden_words_fade_out_and_shown_words_fade_in_where_they_stand() {
    let mut rig = Rig::new(paragraphs(&["so um we went"]), |doc| {
        vec![HiddenRange::omitted(find(doc, "um "))]
    });
    let tuning = rig.tuning();
    let reflow = rig.switch(true);
    let hide = reflow
        .pieces
        .iter()
        .find(|p| p.kind == PieceKind::Hide)
        .unwrap();
    let alpha = |p: f32| {
        let mut draws = Vec::new();
        Moment::new(reflow.clone(), p, &tuning).glyphs(&mut draws);
        draws
            .iter()
            .find(|d| d.byte_index == reflow.glyphs[hide.glyphs.start].byte_index)
            .map_or(0.0, |d| d.opacity)
    };
    let t = reflow.timeline(&tuning);
    assert_eq!(alpha(0.0), 1.0);
    let middle = alpha((t.word_fade.start + t.word_fade.end) / 2.0);
    assert!(middle > 0.0 && middle < 1.0, "{middle}");
    assert_eq!(alpha(1.0), 0.0);
    assert!(t.word_fade.start < t.along.start && t.word_fade.end < 1.0);

    rig.host.reflow_mut().finish();
    let reflow = rig.switch(false);
    let show = reflow
        .pieces
        .iter()
        .find(|p| p.kind == PieceKind::Show)
        .unwrap();
    assert!(reflow.words_growing);
    let t = reflow.timeline(&tuning);
    assert!(t.along.start < t.word_fade.start && t.word_fade.end >= 1.0);
    let mut draws = Vec::new();
    Moment::new(reflow.clone(), 0.0, &tuning).glyphs(&mut draws);
    assert!(!draws.iter().any(
        |d| d.byte_index == reflow.glyphs[show.glyphs.start].byte_index
            && d.x == reflow.glyphs[show.glyphs.start].x
    ));
}

fn folding() -> Rig {
    let doc = paragraphs(&[
        "a heading line",
        "folded one that wraps over two rows",
        "folded two",
        "below the fold",
        "and further below",
    ]);
    Rig::new(doc, |doc| {
        let blocks: Vec<_> = doc.blocks().collect();
        vec![HiddenRange::folded(
            blocks[0].range.end..blocks[2].range.end,
        )]
    })
}

#[test]
fn a_fold_slides_the_blocks_below_by_exactly_the_folded_height() {
    let mut rig = folding();
    let tops: Vec<f32> = (0..5).map(|i| rig.host.layout.block_top(i)).collect();
    let folded = tops[3] - tops[1];
    let reflow = rig.switch(true);
    assert!(reflow.folds && !reflow.blocks_growing);
    let tuning = rig.tuning();
    let at = |p: f32| Moment::new(reflow.clone(), p, &tuning);
    for index in [3, 4] {
        let motion = reflow.blocks.iter().find(|b| b.index == index).unwrap();
        assert_eq!(motion.role, BlockRole::Moves);
        assert!(
            (motion.from.1 - motion.to.1 - folded).abs() < 0.01,
            "block {index} slides {} for {folded} folded",
            motion.from.1 - motion.to.1
        );
        assert!((motion.from.1 - tops[index]).abs() < 0.01);
    }
    for index in [1, 2] {
        let motion = reflow.blocks.iter().find(|b| b.index == index).unwrap();
        assert_eq!(motion.role, BlockRole::FadesOut);
        assert_eq!(motion.from, motion.to);
        let alpha = |p| at(p).block(index).unwrap().alpha;
        assert_eq!((alpha(0.0), alpha(1.0)), (1.0, 0.0));
    }
    let heading = reflow.blocks.iter().find(|b| b.index == 0).unwrap();
    assert_eq!(heading.from, heading.to);

    rig.host.reflow_mut().finish();
    let reflow = rig.switch(false);
    assert!(reflow.blocks_growing);
    let motion = reflow.blocks.iter().find(|b| b.index == 3).unwrap();
    assert!((motion.to.1 - motion.from.1 - folded).abs() < 0.01);
    for index in [1, 2] {
        let motion = reflow.blocks.iter().find(|b| b.index == index).unwrap();
        assert_eq!(motion.role, BlockRole::FadesIn);
    }
}

#[test]
fn the_fitted_height_reports_each_step_and_the_height_it_ends_at_apart() {
    let doc = paragraphs(&["one", "two that is folded", "three"]);
    let mut rig = Rig::new(doc, |doc| {
        let blocks: Vec<_> = doc.blocks().collect();
        vec![HiddenRange::folded(
            blocks[0].range.end..blocks[1].range.end,
        )]
    });
    rig.host.set_sizing(Sizing::fit_content());
    rig.host.prepare();
    let before = rig.host.fitted_height().unwrap();
    assert_eq!(rig.host.take_height_change(), Some(before));
    assert_eq!(rig.host.take_settled_height_change(), Some(before));
    let reflow = rig.switch(true);
    let after = rig.host.settled_height().unwrap();
    assert!(after < before - LINE + 0.01, "{before} -> {after}");
    let tuning = rig.tuning();
    let height = |p: f32| Moment::new(reflow.clone(), p, &tuning).height().unwrap();
    assert_eq!(height(0.0), before);
    assert_eq!(height(1.0), after);
    let t = reflow.timeline(&tuning);
    let middle = height((t.vertical.start + t.vertical.end) / 2.0);
    assert!(middle < before && middle > after, "{middle}");
    assert_eq!(rig.host.fitted_height(), Some(before));
    assert_eq!(rig.host.take_height_change(), None);
    assert_eq!(rig.host.take_settled_height_change(), Some(after));
    assert_eq!(rig.host.take_settled_height_change(), None);
    let length = rig.host.reflow().length().unwrap().as_millis() as u64 + 1;
    let mut steps = Vec::new();
    for _ in 0..10 {
        rig.clock.advance(length / 10);
        rig.host.prepare();
        if let Some(h) = rig.host.take_height_change() {
            steps.push(h);
        }
    }
    rig.clock.advance(length);
    rig.host.prepare();
    steps.extend(rig.host.take_height_change());
    assert!(steps.len() >= 8, "a height a frame: {steps:?}");
    assert!(
        steps.windows(2).all(|w| w[1] <= w[0]),
        "the box only shrinks: {steps:?}"
    );
    assert_eq!(steps.last(), Some(&after));
    assert!(steps.iter().any(|h| *h < before && *h > after), "{steps:?}");
    assert_eq!(rig.host.take_settled_height_change(), None);
}

#[test]
fn a_change_that_moves_nothing_starts_no_motion_and_reduced_motion_snaps() {
    let mut rig = Rig::new(paragraphs(&["so um we went"]), |_| Vec::new());
    rig.on.set(true);
    rig.host.editor.rehide();
    let prepared = rig.host.prepare();
    assert!(prepared.reflow.is_none());
    assert!(!rig.host.reflow().is_moving());

    let mut rig = Rig::new(paragraphs(&["so um we went"]), |doc| {
        vec![HiddenRange::omitted(find(doc, "um "))]
    });
    rig.host.set_reduced_motion(true);
    rig.on.set(true);
    rig.host.editor.rehide();
    let prepared = rig.host.prepare();
    assert!(prepared.reflow.is_none());
    assert!(!rig.host.reflow().is_moving());
}

#[test]
fn hidden_text_installed_before_the_first_frame_is_part_of_the_first_page() {
    let build = |fitted: bool| {
        let doc = paragraphs(&[
            "so um we went",
            "a paragraph folded away",
            "and then we came back",
        ]);
        let blocks: Vec<_> = doc.blocks().collect();
        let fold = blocks[0].range.end..blocks[1].range.end;
        let filler = find(&doc, "um ");
        let mut host = TestHost::new(doc);
        host.size = (WIDTH, 2000.0);
        let clock = ManualClock::new(0);
        host.set_clock(clock.clone());
        host.set_reduced_motion(false);
        if fitted {
            host.set_sizing(Sizing::fit_content());
        }
        host.set_reflow(true);
        let on = Rc::new(Cell::new(true));
        host.editor.set_hidden_text(
            "switch",
            Rc::new(Switch {
                on: on.clone(),
                ranges: vec![HiddenRange::omitted(filler), HiddenRange::folded(fold)],
            }),
        );
        (host, clock, on)
    };
    for fitted in [false, true] {
        let (mut host, clock, on) = build(fitted);
        if fitted {
            host.measure(WIDTH);
            assert!(!host.reflow().is_moving(), "measured first");
        }
        for frame in 0..3 {
            let prepared = host.prepare();
            assert_eq!(host.layout.hiding_changes(), 1);
            assert!(prepared.reflow.is_none(), "fitted {fitted}, frame {frame}");
            assert!(
                !prepared.effects.animate(),
                "fitted {fitted}, frame {frame}"
            );
            assert!(!host.reflow().is_moving());
            clock.advance(16);
        }
        on.set(false);
        host.editor.rehide();
        let prepared = host.prepare();
        assert!(host.reflow().is_moving(), "fitted {fitted}: a show moves");
        assert!(prepared.effects.animate());
        let length = host.reflow().length().unwrap().as_millis() as u64 + 1;
        clock.advance(length / 2);
        assert!(host.prepare().reflow.is_some());
        clock.advance(length);
        let prepared = host.prepare();
        assert!(prepared.reflow.is_none(), "ended");
        assert!(!prepared.effects.animate());
        assert!(!host.reflow().is_moving());
    }
}

#[test]
fn with_the_motion_off_the_layout_records_nothing() {
    let doc = paragraphs(&["so um we went"]);
    let range = find(&doc, "um ");
    let mut host = TestHost::new(doc);
    host.set_reduced_motion(false);
    host.prepare();
    host.editor.set_hidden_text(
        "um",
        Rc::new(Switch {
            on: Rc::new(Cell::new(true)),
            ranges: vec![HiddenRange::omitted(range)],
        }),
    );
    let prepared = host.prepare();
    assert_eq!(host.layout.hiding_changes(), 1);
    assert!(host.layout.take_reflow_snapshot().is_none());
    assert!(prepared.reflow.is_none());
}

#[test]
fn the_motion_runs_for_its_length_finishes_on_input_and_replays() {
    let mut rig = Rig::new(paragraphs(&["so um we went"]), |doc| {
        vec![HiddenRange::omitted(find(doc, "um "))]
    });
    rig.switch(true);
    let total = rig.host.reflow().length().unwrap().as_millis() as u64 + 1;
    rig.clock.advance(total / 2);
    let prepared = rig.host.prepare();
    assert!(prepared.reflow.is_some());
    let p = rig.host.reflow().moment().unwrap().progress();
    assert!(p > 0.4 && p < 0.6, "{p}");
    assert!(prepared.reflow.unwrap().passes.iter().all(|pass| {
        pass.steps
            .iter()
            .all(|s| !matches!(s, proseframe::adapter::front_end::paint::Step::Caret(_)))
    }));
    rig.clock.advance(total);
    assert!(rig.host.prepare().reflow.is_none(), "ended");
    assert!(!rig.host.reflow().is_moving());
    assert!(rig.host.replay_reflow());
    rig.host.prepare();
    assert_eq!(rig.host.reflow().moment().map(|m| m.progress()), Some(0.0));
    rig.host.key("right");
    assert!(!rig.host.reflow().is_moving());
    assert!(rig.host.prepare().reflow.is_none());
    assert!(rig.host.replay_reflow());
    rig.host.prepare();
    rig.host
        .pointer(proseframe::extension::PointerInput::down((50.0, 50.0)));
    assert!(!rig.host.reflow().is_moving());
    assert!(rig.host.replay_reflow());
    let length = rig
        .host
        .reflow()
        .current()
        .unwrap()
        .length_ms(&rig.tuning());
    rig.host.reflow_mut().tuning_mut().slow_motion = 6.0;
    let slow = rig
        .host
        .reflow()
        .current()
        .unwrap()
        .length_ms(&rig.tuning());
    assert!((slow - 6.0 * length).abs() < 0.01);
    rig.host.reflow_mut().tuning_mut().slow_motion = 1.0;
    assert!(rig.host.replay_reflow());
    rig.host.prepare();
    rig.host.size.0 += 40.0;
    rig.host.prepare();
    assert!(!rig.host.reflow().is_moving(), "a new width ends it");
    rig.switch_without_motion(false);
    assert!(!rig.host.replay_reflow());
}

#[test]
fn spans_mirror_for_showing_and_curves_run_from_zero_to_one() {
    for curve in Curve::NAMED {
        assert_eq!(curve.at(0.0), 0.0, "{curve:?}");
        assert!((curve.at(1.0) - 1.0).abs() < 1e-4, "{curve:?}");
        let mut last = 0.0;
        for i in 0..=100 {
            let v = curve.at(i as f32 / 100.0);
            assert!(v >= last - 1e-4, "{curve:?} is not monotonic at {i}");
            last = v;
        }
    }
    let tuning = ReflowTuning::default();
    let (fade, slide) = tuning.words.spans(false);
    let (fade_shown, slide_shown) = tuning.words.spans(true);
    assert_eq!(fade_shown, Span::new(1.0 - fade.end, 1.0 - fade.start));
    assert_eq!(slide_shown, Span::new(1.0 - slide.end, 1.0 - slide.start));
    assert_eq!(fade.start, 0.0);
    assert_eq!(slide.end, 1.0);
}

fn glyph_x(reflow: &Rc<Reflow>, p: f32, tuning: &ReflowTuning, byte: usize) -> f32 {
    let mut draws = Vec::new();
    Moment::new(reflow.clone(), p, tuning).glyphs(&mut draws);
    draws
        .iter()
        .find(|d| d.byte_index == byte)
        .map(|d| d.x)
        .expect("drawn")
}

#[test]
fn a_spring_settles_on_the_new_page_overshooting_places_but_never_opacities() {
    let spring = Spring::new(300.0, 10.0, 1.0);
    assert!(spring.damping_ratio() < 0.5);
    let peak = (0..2000)
        .map(|ms| spring.position(ms as f32))
        .fold(0.0f32, f32::max);
    assert!(peak > 1.05, "{peak}");
    assert_eq!(spring.position(0.0), 0.0);
    assert_eq!(spring.position(spring.settle_ms()), 1.0);
    let critical = Spring::new(400.0, 40.0, 1.0);
    assert!((critical.damping_ratio() - 1.0).abs() < 1e-3);
    assert!((0..3000).all(|ms| critical.position(ms as f32) <= 1.0 + 1e-4));
    assert_eq!(
        Spring::new(300.0, 0.0, 1.0).settle_ms(),
        proseframe::view::reflow::MAX_SPRING_MS
    );

    let mut rig = Rig::new(spoken(), fillers);
    let mut tuning = rig.tuning();
    tuning.movement = Curve::Spring(spring);
    tuning.fade = Curve::Spring(spring);
    tuning.words.order = Order::During;
    rig.host.reflow_mut().set_tuning(tuning.clone());
    let before = rig.page();
    let reflow = rig.switch(true);
    let after = rig.page();
    let length = reflow.length_ms(&tuning);
    let t = reflow.timeline(&tuning);
    assert!(t.line_changes && t.words && !t.folds);
    let last = t.enter.start.max(t.vertical.start).max(t.along.start);
    let expected = spring.settle_ms() / (1.0 - last);
    assert!(
        (length - expected).abs() < 1.0,
        "{length} for a spring that settles in {} and starts at {last}",
        spring.settle_ms()
    );
    tuning.duration_ms = 10.0;
    assert_eq!(reflow.length_ms(&tuning), length, "no duration in it");
    assert_same_page(
        &opaque(&picture(&reflow, 0.0, &tuning)),
        &before,
        "spring at 0",
    );
    assert_same_page(
        &opaque(&picture(&reflow, 1.0, &tuning)),
        &after,
        "spring at 1",
    );
    let slide = reflow
        .pieces
        .iter()
        .find(|p| p.kind == PieceKind::Slide && p.moves.0 < -1.0 && p.rows.0 == p.rows.1)
        .expect("a piece slides left along its row");
    let g = reflow.glyphs[slide.glyphs.start];
    let xs: Vec<f32> = (0..=200)
        .map(|i| glyph_x(&reflow, i as f32 / 200.0, &tuning, g.byte_index))
        .collect();
    assert!(
        xs.iter().any(|x| *x < g.x - 0.5),
        "the slide overshoots its place at {}: {xs:?}",
        g.x
    );
    assert!((xs[200] - g.x).abs() < 0.01);
    for i in 0..=200 {
        let p = i as f32 / 200.0;
        let mut draws = Vec::new();
        let moment = Moment::new(reflow.clone(), p, &tuning);
        moment.glyphs(&mut draws);
        assert!(
            draws.iter().all(|d| (0.0..=1.0).contains(&d.opacity)),
            "an opacity out of 0..1 at {p}"
        );
        assert!(
            moment
                .blocks()
                .iter()
                .all(|b| (0.0..=1.0).contains(&b.alpha))
        );
    }
    rig.clock
        .advance(reflow.length(&tuning).as_millis() as u64 / 3);
    assert!(rig.host.prepare().reflow.is_some());
    rig.clock.advance(reflow.length(&tuning).as_millis() as u64);
    assert!(rig.host.prepare().reflow.is_none());
}

#[test]
fn a_custom_curve_is_honored() {
    let mut rig = Rig::new(paragraphs(&["so um we went"]), |doc| {
        vec![HiddenRange::omitted(find(doc, "um "))]
    });
    let mut tuning = rig.tuning();
    tuning.movement = Curve::custom(|t| t * t * t);
    tuning.words.order = Order::During;
    rig.host.reflow_mut().set_tuning(tuning.clone());
    let reflow = rig.switch(true);
    let w = reflow.glyphs[reflow.pieces[1].glyphs.start];
    let from = w.x - reflow.pieces[1].moves.0;
    for p in [0.1f32, 0.25, 0.5, 0.8] {
        let x = glyph_x(&reflow, p, &tuning, w.byte_index);
        let expected = from + (w.x - from) * p * p * p;
        assert!((x - expected).abs() < 0.01, "at {p}: {x} for {expected}");
    }
}

#[test]
fn the_hosts_clock_reaches_both_pages_exactly_and_scrubs_backwards() {
    let mut rig = Rig::new(spoken(), fillers);
    rig.host.reflow_mut().set_clock(ReflowClock::Host);
    let before = rig.page();
    let reflow = rig.switch(true);
    let after = rig.page();
    let tuning = rig.tuning();
    let drawn_now = |rig: &mut Rig| -> Vec<Glyph> {
        let prepared = rig.host.prepare();
        assert!(prepared.reflow.is_some(), "the motion holds");
        drawn(rig.host.reflow().moment().unwrap())
    };
    assert_same_page(&opaque(&drawn_now(&mut rig)), &before, "host at 0");
    rig.host.reflow_mut().set_progress(1.0);
    rig.clock.advance(60_000);
    let at_one = drawn_now(&mut rig);
    assert!(at_one.iter().all(|g| g.alpha > 0.999));
    assert_same_page(&at_one, &after, "host at 1");
    for p in [0.7f32, 0.3, 0.55, 0.0] {
        rig.host.reflow_mut().set_progress(p);
        let now = drawn_now(&mut rig);
        assert_eq!(now, picture(&reflow, p, &tuning), "scrubbed to {p}");
    }
    assert_same_page(&opaque(&drawn_now(&mut rig)), &before, "scrubbed back to 0");
    assert!(rig.host.reflow().is_moving());
    rig.host.reflow_mut().finish();
    assert!(rig.host.prepare().reflow.is_none());
}

fn visible(glyphs: Vec<Glyph>) -> Vec<Glyph> {
    glyphs.into_iter().filter(|g| g.alpha > 1e-4).collect()
}

#[track_caller]
fn assert_same_drawing(drawn: &[Glyph], expected: &[Glyph], what: &str) {
    assert_eq!(
        drawn.len(),
        expected.len(),
        "{what}: {} glyphs drawn, {} expected\n{drawn:?}\n{expected:?}",
        drawn.len(),
        expected.len()
    );
    for (d, e) in drawn.iter().zip(expected) {
        assert!(
            d.block == e.block
                && d.byte == e.byte
                && (d.x - e.x).abs() < 0.01
                && (d.y - e.y).abs() < 0.01
                && (d.alpha - e.alpha).abs() < 1e-3,
            "{what}: drew {d:?} where {e:?} was"
        );
    }
}

fn two_switches() -> (Rig, Rc<Cell<bool>>) {
    let mut rig = Rig::new(spoken(), fillers);
    let fold = Rc::new(Cell::new(false));
    let blocks: Vec<_> = rig.host.editor.document().blocks().collect();
    let range = blocks[1].range.end..blocks[2].range.end;
    rig.host.editor.set_hidden_text(
        "fold",
        Rc::new(Switch {
            on: fold.clone(),
            ranges: vec![HiddenRange::folded(range)],
        }),
    );
    rig.host.prepare();
    (rig, fold)
}

#[test]
fn a_change_during_a_motion_starts_the_next_from_where_everything_is_drawn() {
    for spring in [false, true] {
        let (mut rig, fold) = two_switches();
        if spring {
            let mut tuning = rig.tuning();
            tuning.movement = Curve::Spring(Spring::new(260.0, 16.0, 1.0));
            rig.host.reflow_mut().set_tuning(tuning);
        }
        let first = rig.switch(true);
        let length = first.length(&rig.tuning()).as_millis() as u64;
        rig.clock.advance(length * 2 / 5);
        rig.host.prepare();
        let was = rig.host.reflow().moment().unwrap().clone();
        let drawn_then = visible(drawn(&was));
        fold.set(true);
        rig.host.editor.rehide();
        rig.host.prepare();
        let second = rig.host.reflow().current().cloned().expect("a motion");
        assert!(!Rc::ptr_eq(&first, &second), "a new motion took over");
        let now = rig.host.reflow().moment().unwrap().clone();
        assert_eq!(now.progress(), 0.0);
        assert_same_drawing(
            &visible(drawn(&now)),
            &drawn_then,
            &format!("taking over (spring {spring})"),
        );
        let tuning = rig.tuning();
        let after = rig.page();
        assert_same_page(&opaque(&picture(&second, 1.0, &tuning)), &after, "the end");
        assert!(
            picture(&second, 1.0, &tuning)
                .iter()
                .all(|g| g.alpha > 0.999)
        );
    }
}

#[test]
fn a_spring_taken_over_keeps_its_velocity() {
    let (mut rig, fold) = two_switches();
    let mut tuning = rig.tuning();
    let spring = Spring::new(260.0, 16.0, 1.0);
    tuning.movement = Curve::Spring(spring);
    tuning.words.order = Order::During;
    rig.host.reflow_mut().set_tuning(tuning.clone());
    let first = rig.switch(true);
    let length = first.length_ms(&tuning);
    let t_ms = first.length(&tuning).as_millis() as u64 * 15 / 100;
    let t = t_ms as f32;
    rig.clock.advance(t_ms);
    rig.host.prepare();
    let piece = first
        .pieces
        .iter()
        .find(|p| p.kind == PieceKind::Slide && p.moves.0.abs() > 5.0)
        .expect("a sliding piece");
    let byte = first.glyphs[piece.glyphs.start].byte_index;
    let x1 = |p: f32| glyph_x(&first, p, &tuning, byte);
    let p = t / length;
    let dp = 1.0 / length;
    let v_then = (x1(p) - x1(p - dp)) / 1.0;
    assert!(v_then.abs() > 0.01, "it is moving: {v_then}");
    fold.set(true);
    rig.host.editor.rehide();
    rig.host.prepare();
    let second = rig.host.reflow().current().cloned().unwrap();
    let length2 = second.length_ms(&tuning);
    let x2 = |p: f32| glyph_x(&second, p, &tuning, byte);
    assert!((x2(0.0) - x1(p)).abs() < 0.01, "it starts where it was");
    let v_now = (x2(1.0 / length2) - x2(0.0)) / 1.0;
    assert!(
        (v_now - v_then).abs() < 0.15 * v_then.abs() + 0.01,
        "{v_then} px/ms before, {v_now} after"
    );
}

#[test]
fn a_block_still_fading_in_when_its_motion_is_taken_over_goes_on_fading_in() {
    let (mut rig, fold) = two_switches();
    rig.host.set_reflow(false);
    fold.set(true);
    rig.host.editor.rehide();
    rig.host.prepare();
    rig.host.set_reflow(true);
    fold.set(false);
    rig.host.editor.rehide();
    rig.host.prepare();
    let first = rig.host.reflow().current().cloned().expect("unfolding");
    assert_eq!(
        first.blocks.iter().find(|b| b.index == 2).unwrap().role,
        BlockRole::FadesIn
    );
    let tuning = rig.tuning();
    let t = first.timeline(&tuning);
    let into = (t.block_fade.start + t.block_fade.end) / 2.0;
    rig.clock
        .advance(first.length(&tuning).mul_f32(into).as_millis() as u64);
    rig.host.prepare();
    let was = rig.host.reflow().moment().unwrap().block(2).unwrap().alpha;
    assert!(was > 0.05 && was < 0.95, "halfway in: {was}");
    rig.on.set(true);
    rig.host.editor.rehide();
    rig.host.prepare();
    let second = rig.host.reflow().current().cloned().unwrap();
    let alpha = |p: f32| {
        Moment::new(second.clone(), p, &tuning)
            .block(2)
            .unwrap()
            .alpha
    };
    assert!((alpha(0.0) - was).abs() < 1e-3, "{} for {was}", alpha(0.0));
    let alphas: Vec<f32> = (0..=10).map(|i| alpha(i as f32 / 10.0)).collect();
    assert!(alphas.windows(2).all(|w| w[1] >= w[0] - 1e-4), "{alphas:?}");
    assert_eq!(alphas[10], 1.0);
    let frame = rig.host.prepare().reflow.expect("moving");
    let e = frame.blocks.iter().position(|(i, _, _)| *i == 2).unwrap();
    assert!(frame.text[e].is_some());
    assert!(
        frame
            .passes
            .iter()
            .any(|p| (p.opacity - alpha(0.0)).abs() < 1e-3)
    );
}

#[test]
fn what_an_interrupted_motion_was_still_fading_fades_on_from_where_it_was() {
    let (mut rig, fold) = two_switches();
    let mut tuning = rig.tuning();
    tuning.words.order = Order::During;
    rig.host.reflow_mut().set_tuning(tuning.clone());
    let first = rig.switch(true);
    let length = first.length(&tuning).as_millis() as u64;
    rig.clock.advance(length / 3);
    rig.host.prepare();
    fold.set(true);
    rig.host.editor.rehide();
    rig.host.prepare();
    let second = rig.host.reflow().current().cloned().unwrap();
    let leftovers: Vec<_> = second
        .pieces
        .iter()
        .filter(|p| p.kind == PieceKind::Leftover)
        .collect();
    assert!(
        !leftovers.is_empty(),
        "the fillers still fading are left over"
    );
    assert!(leftovers.iter().all(|p| p.opacity > 0.0 && p.opacity < 1.0));
    let byte = second.glyphs[leftovers[0].glyphs.start].byte_index;
    let block = leftovers[0].block;
    let alpha = |p: f32| {
        let mut draws = Vec::new();
        Moment::new(second.clone(), p, &tuning).glyphs(&mut draws);
        draws
            .iter()
            .filter(|d| d.block == block && d.byte_index == byte)
            .map(|d| d.opacity)
            .fold(0.0f32, f32::max)
    };
    let alphas: Vec<f32> = (0..=10).map(|i| alpha(i as f32 / 10.0)).collect();
    assert!(alphas.windows(2).all(|w| w[1] <= w[0] + 1e-4), "{alphas:?}");
    assert_eq!(alphas[10], 0.0);
}

#[test]
fn a_moment_answers_where_a_range_a_row_and_a_point_are_drawn() {
    let (mut rig, fold) = two_switches();
    fold.set(true);
    rig.on.set(true);
    rig.host.editor.rehide();
    rig.host.prepare();
    let reflow = rig.host.reflow().current().cloned().unwrap();
    let tuning = rig.tuning();
    let went = find(rig.host.editor.document(), "went");
    let early = find(rig.host.editor.document(), "early");
    for p in [0.0f32, 0.3, 0.6, 1.0] {
        let moment = Moment::new(reflow.clone(), p, &tuning);
        let mut draws = Vec::new();
        moment.glyphs(&mut draws);
        let boxes = moment.range(went.clone());
        assert_eq!(boxes.len(), 1, "{boxes:?}");
        let w = draws
            .iter()
            .filter(|d| d.block == 0 && d.byte_index == 9)
            .max_by(|a, b| a.opacity.total_cmp(&b.opacity))
            .unwrap();
        assert!((boxes[0].rect.x - w.x).abs() < 0.01, "at {p}");
        assert!((boxes[0].rect.width - 4.0 * CHAR).abs() < 0.01);
        let below = moment.block(2).or_else(|| moment.block(1)).unwrap();
        let motion = reflow
            .blocks
            .iter()
            .find(|b| b.index == below.index)
            .unwrap();
        let moved = (
            below.origin.0 - motion.from.0,
            below.origin.1 - motion.from.1,
        );
        let row = moment.row(Page::Before, below.index, 0).unwrap();
        assert!((row.y - (below.origin.1 + below.layout.text_y)).abs() < 0.01);
        let (x, y) = (motion.from.0 + 5.0, motion.from.1 + 3.0);
        let now = moment.point(Page::Before, x, y);
        assert!((now.0 - (x + moved.0)).abs() < 0.01 && (now.1 - (y + moved.1)).abs() < 0.01);
        for b in moment.range(early.clone()) {
            assert!(
                draws.iter().any(|d| d.block == 0
                    && (d.x - b.rect.x).abs() < 0.01
                    && d.y >= b.rect.y
                    && d.y <= b.rect.bottom()),
                "a box with no glyph at its start at {p}: {b:?}"
            );
        }
    }
}

#[test]
fn inline_code_atoms_and_rules_move_with_their_pieces() {
    let mut schema = proseframe::model::Schema::builtin();
    schema
        .add_mark(proseframe::model::MarkSpec::flag("date").atomic())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "so um we went down there").unwrap();
    let went = find(&doc, "went");
    doc.set_mark(went.clone(), &Mark::flag(builtin::CODE), true)
        .unwrap();
    let down = find(&doc, "down");
    doc.set_mark(down, &Mark::flag(builtin::UNDERLINE), true)
        .unwrap();
    let there = find(&doc, "there");
    doc.insert_atom(there.start, "date", &Payload::new().with("text", "Tue"))
        .unwrap();
    doc.take_changes();
    let mut rig = Rig::new(doc, |doc| vec![HiddenRange::omitted(find(doc, "um "))]);
    let tuning = rig.tuning();
    let reflow = rig.switch(true);
    let moment = |p: f32| Moment::new(reflow.clone(), p, &tuning);
    let block = rig.host.layout.block_layout(0).unwrap().clone();
    let top = rig.host.layout.block_top(0);
    assert!(MonoShaper { advance: 10.0 }.draws_decorations());
    let code = block
        .decorations
        .iter()
        .find(|d| d.kind == DecorationKind::Code)
        .expect("a code background");
    let offset = |p: f32, kind: DecorationKind, byte: usize| -> (f32, f32) {
        let m = moment(p);
        let mut draws = Vec::new();
        m.glyphs(&mut draws);
        let g = draws
            .iter()
            .find(|d| d.block == 0 && d.byte_index == byte)
            .unwrap();
        let d = m
            .decorations()
            .into_iter()
            .find(|d| d.kind == kind)
            .unwrap_or_else(|| panic!("no {kind:?} at {p}"));
        (d.rect.x - g.x, d.rect.y - g.y)
    };
    let code_rest = offset(1.0, DecorationKind::Code, 9);
    let rule_rest = offset(1.0, DecorationKind::Underline, 14);
    for p in [0.0f32, 0.25, 0.5, 0.75] {
        for (kind, byte, rest) in [
            (DecorationKind::Code, 9, code_rest),
            (DecorationKind::Underline, 14, rule_rest),
        ] {
            let now = offset(p, kind, byte);
            assert!(
                (now.0 - rest.0).abs() < 0.01 && (now.1 - rest.1).abs() < 0.01,
                "{kind:?} at {p}: {now:?} from its glyph, {rest:?} at rest"
            );
        }
    }
    let at_rest = moment(1.0)
        .decorations()
        .into_iter()
        .find(|d| d.kind == DecorationKind::Code)
        .unwrap();
    assert!((at_rest.rect.x - code.rect.x).abs() < 0.01);
    assert!((at_rest.rect.y - (top + code.rect.y)).abs() < 0.01);
    let t_byte = block.text.find("there").unwrap();
    for p in [0.0f32, 0.3, 0.6, 1.0] {
        let m = moment(p);
        let atoms = m.atoms();
        assert_eq!(atoms.len(), 1);
        let mut draws = Vec::new();
        m.glyphs(&mut draws);
        let t = draws
            .iter()
            .find(|d| d.block == 0 && d.byte_index == t_byte)
            .unwrap();
        let cell =
            proseframe::adapter::front_end::paint::atom_cell(&block, atoms[0].offset, 0.0, top)
                .unwrap();
        let rest_t = reflow
            .glyphs
            .iter()
            .find(|g| g.byte_index == t_byte)
            .unwrap();
        assert!(
            (atoms[0].bounds.x - (cell.x + t.x - rest_t.x)).abs() < 0.01,
            "the atom at {p}"
        );
    }
    rig.clock
        .advance(reflow.length(&tuning).as_millis() as u64 / 2);
    let frame = rig.host.prepare().reflow.expect("moving");
    let atom_steps = frame
        .passes
        .iter()
        .flat_map(|p| &p.steps)
        .filter(|s| matches!(s, proseframe::adapter::front_end::paint::Step::Atom { .. }))
        .count();
    assert_eq!(atom_steps, 1);
    let piece_block = reflow.blocks.iter().find(|b| b.index == 0).unwrap();
    assert_eq!(piece_block.role, BlockRole::Pieces);
    assert!(piece_block.paint.decorations.is_empty());
}

#[test]
fn a_table_below_a_fold_moves_with_its_cells_and_a_folded_table_fades() {
    let mut doc = paragraphs(&["above", "folded away"]);
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    doc.take_changes();
    let first_cell = doc
        .table(&id)
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .first_block()
        .unwrap();
    let mut rig = Rig::new(doc, |doc| {
        let blocks: Vec<_> = doc.blocks().collect();
        vec![HiddenRange::folded(
            blocks[0].range.end..blocks[1].range.end,
        )]
    });
    let before = rig.host.layout.tables()[0].painting();
    let tuning = rig.tuning();
    let reflow = rig.switch(true);
    let after = rig.host.layout.tables()[0].painting();
    assert!(after.frame.y < before.frame.y - LINE + 0.01);
    for p in [0.0f32, 0.3, 0.7, 1.0] {
        let m = Moment::new(reflow.clone(), p, &tuning);
        let tables = m.tables();
        assert_eq!(tables.len(), 1);
        let cell = m.block(first_cell).unwrap();
        let rest = reflow
            .blocks
            .iter()
            .find(|b| b.index == first_cell)
            .unwrap();
        let moved = cell.origin.1 - rest.from.1;
        assert!(
            (tables[0].painting.frame.y - (before.frame.y + moved)).abs() < 0.01,
            "the frame moves with its cells at {p}"
        );
        assert_eq!(tables[0].opacity, 1.0);
        for (rule, was) in tables[0].painting.rules.iter().zip(&before.rules) {
            assert!((rule.y - (was.y + moved)).abs() < 0.01);
        }
    }
    let end = Moment::new(reflow.clone(), 1.0, &tuning).tables();
    assert_eq!(end[0].painting, after);

    rig.host.reflow_mut().finish();
    rig.switch_without_motion(false);
    let blocks: Vec<_> = rig.host.editor.document().blocks().collect();
    let range = blocks[1].range.end..rig.host.editor.document().len();
    let fold = Rc::new(Cell::new(false));
    rig.host.editor.set_hidden_text(
        "table",
        Rc::new(Switch {
            on: fold.clone(),
            ranges: vec![HiddenRange::folded(range.start..range.end)],
        }),
    );
    rig.host.prepare();
    let shown = rig.host.layout.tables()[0].painting();
    fold.set(true);
    rig.host.editor.rehide();
    rig.host.prepare();
    let reflow = rig.host.reflow().current().cloned().expect("a motion");
    assert!(rig.host.layout.tables()[0].hidden);
    let tables = |p: f32| Moment::new(reflow.clone(), p, &tuning).tables();
    assert_eq!(tables(0.0)[0].painting, shown);
    assert_eq!(tables(0.0)[0].opacity, 1.0);
    let t = reflow.timeline(&tuning);
    let middle = tables((t.block_fade.start + t.block_fade.end) / 2.0);
    assert!(middle[0].opacity > 0.0 && middle[0].opacity < 1.0);
    assert_eq!(tables(1.0)[0].opacity, 0.0);
}

#[test]
fn the_host_paints_the_motion_glyph_by_glyph() {
    let mut rig = Rig::new(spoken(), fillers);
    rig.switch(true);
    let length = rig.host.reflow().length().unwrap().as_millis() as u64;
    rig.clock.advance(length / 2);
    let drawn = rig.host.draw();
    let glyphs = drawn
        .iter()
        .filter(|d| matches!(d, Drawn::Glyph { .. }))
        .count();
    assert!(glyphs > 20, "{glyphs} glyphs painted one by one");
    assert!(
        drawn
            .iter()
            .any(|d| matches!(d, Drawn::Text { block: 1, .. }))
    );
    rig.clock.advance(length);
    let at_rest = rig.host.draw();
    assert!(at_rest.iter().all(|d| !matches!(d, Drawn::Glyph { .. })));
}

struct Plain {
    editor: proseframe::engine::Editor,
    layout: DocumentLayout,
    core: FrontEnd,
}

#[test]
fn a_front_end_that_implements_nothing_new_snaps() {
    let doc = paragraphs(&["so um we went"]);
    let range = find(&doc, "um ");
    let (editor, layout, core) =
        FrontEnd::open(doc, SurfaceConfig::rich_text(), TestHost::typography());
    let mut plain = Plain {
        editor,
        layout,
        core,
    };
    let shaper = MonoShaper { advance: 10.0 };
    assert!(!shaper.paints_glyphs(), "the default cannot");
    plain.core.set_reduced_motion(false);
    plain
        .core
        .bind(&mut plain.editor, &mut plain.layout)
        .set_reflow(true);
    plain
        .core
        .bind(&mut plain.editor, &mut plain.layout)
        .prepare(&shaper, (WIDTH, 400.0));
    plain.editor.set_hidden_text(
        "um",
        Rc::new(Switch {
            on: Rc::new(Cell::new(true)),
            ranges: vec![HiddenRange::omitted(range)],
        }),
    );
    let prepared = plain
        .core
        .bind(&mut plain.editor, &mut plain.layout)
        .prepare(&shaper, (WIDTH, 400.0));
    assert!(prepared.reflow.is_none(), "it snaps");
    assert!(!plain.core.reflow().is_moving());
    assert_eq!(plain.layout.block_layout(0).unwrap().paint.len(), 1);
    assert!(
        prepared
            .steps
            .iter()
            .any(|s| matches!(s, proseframe::adapter::front_end::paint::Step::Caret(_)))
    );
    plain.editor.execute(Command::SelectAll).unwrap();
}
