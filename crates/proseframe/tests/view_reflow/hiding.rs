use std::rc::Rc;

use proseframe::adapter::front_end::FrontEnd;
use proseframe::adapter::front_end::paint::Step;
use proseframe::engine::SurfaceConfig;
use proseframe::engine::hidden::HiddenRange;
use proseframe::extension::PointerInput;
use proseframe::extension::layout::DecorationKind;
use proseframe::extension::shaper::Shaper;
use proseframe::model::{Document, Mark, MarkSpec, Payload, Schema, builtin, testing};
use proseframe::view::MonoShaper;
use proseframe::view::fit::Sizing;
use proseframe::view::reflow::{
    BlockRole, Curve, MAX_SPRING_MS, Moment, Page as Side, PieceKind, ReflowClock, Spring,
};
use proseframe::view::test_host::{Drawn, TestHost};

use super::{CHAR, LINE, Rig, Switch, WIDTH, assert_same_glyphs, drawn, find, opaque};
use crate::support::paragraphs;

fn spoken() -> Document {
    paragraphs(&[
        "so um we went down to the the river on uh saturday early",
        "it was freezing and we had forgotten the flask",
        "the mist sat on the water until almost ten",
    ])
}

fn fillers(doc: &Document) -> Vec<HiddenRange> {
    let mut doubled = find(doc, "the the");
    doubled.end = doubled.start + 4;
    vec![
        HiddenRange::omitted(find(doc, "um ")),
        HiddenRange::omitted(doubled),
        HiddenRange::omitted(find(doc, "uh ")),
    ]
}

fn fold(from: usize, to: usize) -> impl Fn(&Document) -> Vec<HiddenRange> {
    move |doc| {
        let blocks: Vec<_> = doc.blocks().collect();
        vec![HiddenRange::folded(
            blocks[from].range.end..blocks[to].range.end,
        )]
    }
}

fn hiding(doc: Document) -> (Rig, Rc<std::cell::Cell<bool>>) {
    let mut rig = Rig::on(doc, (WIDTH, 2000.0));
    let on = rig.switch("switch", fillers);
    (rig, on)
}

#[test]
fn hiding_and_showing_start_on_the_old_page_and_settle_on_the_new() {
    for show in [false, true] {
        let (mut rig, on) = hiding(spoken());
        if show {
            rig.flip_without_motion(&on, true);
        }
        let before = rig.page();
        let reflow = rig.flip(&on, !show).expect("a motion runs");
        let what = if show { "showing" } else { "hiding" };
        rig.assert_ends(&reflow, &before, what);
        let (goes, never) = if show {
            (PieceKind::Down, PieceKind::Up)
        } else {
            (PieceKind::Up, PieceKind::Down)
        };
        assert!(reflow.pieces.iter().any(|p| p.kind == goes), "{what}");
        assert!(reflow.pieces.iter().all(|p| p.kind != never), "{what}");
        assert_eq!(reflow.words_growing, show);
    }

    let mut rig = Rig::new(&["so um we went"]);
    let on = rig.switch("um", |doc| vec![HiddenRange::omitted(find(doc, "um "))]);
    let reflow = rig.flip(&on, true).unwrap();
    let pieces: Vec<_> = reflow
        .pieces
        .iter()
        .map(|p| (p.kind, p.glyphs.len(), p.moves))
        .collect();
    assert_eq!(
        pieces,
        [
            (PieceKind::Slide, 3, (0.0, 0.0)),
            (PieceKind::Slide, 7, (-3.0 * CHAR, 0.0)),
            (PieceKind::Hide, 3, (0.0, 0.0)),
        ]
    );
}

#[test]
fn curves_run_from_zero_to_one_and_a_spring_settles() {
    for curve in Curve::NAMED {
        assert_eq!(curve.at(0.0), 0.0, "{curve:?}");
        assert!((curve.at(1.0) - 1.0).abs() < 1e-4, "{curve:?}");
    }
    let spring = Spring::new(300.0, 10.0, 1.0);
    assert_eq!(spring.position(0.0), 0.0);
    assert_eq!(spring.position(spring.settle_ms()), 1.0);
    assert_eq!(Spring::new(300.0, 0.0, 1.0).settle_ms(), MAX_SPRING_MS);
}

#[test]
fn a_fold_slides_what_is_below_by_the_folded_height_and_fades_what_it_folds() {
    let mut rig = Rig::new(&[
        "a heading line",
        "folded one that wraps over two rows",
        "folded two",
        "below the fold",
        "and further below",
    ]);
    let on = rig.switch("fold", fold(0, 2));
    let tops: Vec<f32> = (0..5).map(|i| rig.host.layout.block_top(i)).collect();
    let folded = tops[3] - tops[1];
    for unfold in [false, true] {
        let reflow = rig.flip(&on, !unfold).expect("a motion");
        assert_eq!(reflow.blocks_growing, unfold);
        let block = |i: usize| reflow.blocks.iter().find(|b| b.index == i).unwrap();
        for i in [3, 4] {
            assert_eq!(block(i).role, BlockRole::Moves);
            let slid = block(i).from.1 - block(i).to.1;
            assert!((slid - if unfold { -folded } else { folded }).abs() < 0.01);
        }
        let role = if unfold {
            BlockRole::FadesIn
        } else {
            BlockRole::FadesOut
        };
        assert!([1, 2].iter().all(|&i| block(i).role == role));
        assert_eq!(block(0).from, block(0).to);
        rig.settle();
    }
}

#[test]
fn a_fitted_view_reports_each_height_on_the_way_and_the_one_it_settles_at() {
    let mut rig = Rig::new(&["one", "two that is folded", "three"]);
    let on = rig.switch("fold", fold(0, 1));
    rig.host.set_sizing(Sizing::fit_content());
    rig.host.prepare();
    let before = rig.host.fitted_height().unwrap();
    assert_eq!(rig.host.take_height_change(), Some(before));
    assert_eq!(rig.host.take_settled_height_change(), Some(before));
    let reflow = rig.flip(&on, true).unwrap();
    let after = rig.host.settled_height().unwrap();
    assert!(after < before - LINE + 0.01, "{before} -> {after}");
    let height = |p: f32| Moment::new(reflow.clone(), p, &rig.tuning()).height();
    assert_eq!((height(0.0), height(1.0)), (Some(before), Some(after)));
    assert_eq!(rig.host.take_settled_height_change(), Some(after));
    let length = rig.length();
    let mut steps = Vec::new();
    for _ in 0..11 {
        rig.clock.advance(length / 10);
        rig.host.prepare();
        steps.extend(rig.host.take_height_change());
    }
    assert!(steps.windows(2).all(|w| w[1] <= w[0]), "{steps:?}");
    assert_eq!(steps.last(), Some(&after));
    assert_eq!(rig.host.take_settled_height_change(), None);
}

#[test]
fn hidden_text_installed_before_the_first_frame_is_part_of_the_first_page() {
    for fitted in [false, true] {
        let doc = paragraphs(&["so um we went", "a paragraph folded away", "back"]);
        let mut host = TestHost::new(doc);
        let clock = proseframe::view::clock::ManualClock::new(0);
        host.set_clock(clock.clone());
        host.set_reduced_motion(false);
        if fitted {
            host.set_sizing(Sizing::fit_content());
        }
        host.set_reflow(true);
        let on = Rc::new(std::cell::Cell::new(true));
        host.editor.set_hidden_text(
            "switch",
            Rc::new(Switch {
                on: on.clone(),
                ranges: Box::new(|doc| {
                    let mut out = fold(0, 1)(doc);
                    out.push(HiddenRange::omitted(find(doc, "um ")));
                    out
                }),
            }),
        );
        if fitted {
            host.measure(WIDTH);
        }
        for _ in 0..3 {
            let prepared = host.prepare();
            assert_eq!(host.layout.hiding_changes(), 1);
            assert!(prepared.reflow.is_none() && !prepared.effects.animate());
            clock.advance(16);
        }
        on.set(false);
        host.editor.rehide();
        assert!(
            host.prepare().effects.animate(),
            "fitted {fitted}: a show moves"
        );
        clock.advance(60_000);
        let prepared = host.prepare();
        assert!(prepared.reflow.is_none() && !prepared.effects.animate());
    }
}

#[test]
fn nothing_moves_when_nothing_moved_motion_is_reduced_or_the_front_end_cannot_paint_it() {
    let mut rig = Rig::new(&["so um we went"]);
    let on = rig.switch("none", |_| Vec::new());
    assert!(rig.flip(&on, true).is_none(), "a change that moves nothing");

    let mut rig = Rig::new(&["so um we went"]);
    rig.host.set_reduced_motion(true);
    let on = rig.switch("um", |doc| vec![HiddenRange::omitted(find(doc, "um "))]);
    assert!(rig.flip(&on, true).is_none(), "reduced motion");

    let mut host = TestHost::new(paragraphs(&["so um we went"]));
    host.set_reduced_motion(false);
    host.prepare();
    let on = Rc::new(std::cell::Cell::new(true));
    host.editor.set_hidden_text(
        "um",
        Rc::new(Switch {
            on,
            ranges: Box::new(|doc| vec![HiddenRange::omitted(find(doc, "um "))]),
        }),
    );
    assert!(host.prepare().reflow.is_none(), "the motion off");
    assert_eq!(host.layout.hiding_changes(), 1);
    assert!(host.layout.take_reflow_snapshot().is_none());

    let (mut editor, mut layout, mut core) = FrontEnd::open(
        paragraphs(&["so um we went"]),
        SurfaceConfig::rich_text(),
        TestHost::typography(),
    );
    let shaper = MonoShaper { advance: CHAR };
    assert!(!shaper.paints_glyphs());
    core.set_reduced_motion(false);
    core.bind(&mut editor, &mut layout).set_reflow(true);
    core.bind(&mut editor, &mut layout)
        .prepare(&shaper, (WIDTH, 400.0));
    let on = Rc::new(std::cell::Cell::new(true));
    editor.set_hidden_text(
        "um",
        Rc::new(Switch {
            on,
            ranges: Box::new(|doc| vec![HiddenRange::omitted(find(doc, "um "))]),
        }),
    );
    let prepared = core
        .bind(&mut editor, &mut layout)
        .prepare(&shaper, (WIDTH, 400.0));
    assert!(prepared.reflow.is_none(), "a shaper that paints no glyphs");
    assert!(!core.reflow().is_moving());
    assert!(prepared.steps.iter().any(|s| matches!(s, Step::Caret(_))));
}

#[test]
fn the_motion_ends_on_time_or_on_input_and_replays() {
    let mut rig = Rig::new(&["so um we went"]);
    let on = rig.switch("um", |doc| vec![HiddenRange::omitted(find(doc, "um "))]);
    rig.flip(&on, true).unwrap();
    let length = rig.length();
    rig.clock.advance(length / 2);
    let frame = rig.host.prepare().reflow.expect("moving");
    assert!(
        frame
            .passes
            .iter()
            .all(|pass| pass.steps.iter().all(|s| !matches!(s, Step::Caret(_)))),
        "no caret while moving"
    );
    rig.clock.advance(length);
    assert!(rig.host.prepare().reflow.is_none());
    assert!(rig.host.replay_reflow());
    let reflow = rig.host.reflow().current().cloned().unwrap();
    let length = reflow.length_ms(&rig.tuning());
    rig.host.reflow_mut().tuning_mut().slow_motion = 6.0;
    assert!((reflow.length_ms(&rig.tuning()) - 6.0 * length).abs() < 0.01);
    rig.host.reflow_mut().tuning_mut().slow_motion = 1.0;
    type End = fn(&mut Rig);
    let ends: [(&str, End); 3] = [
        ("a key", |rig| {
            rig.host.key("right");
        }),
        ("a pointer", |rig| {
            rig.host.pointer(PointerInput::down((50.0, 50.0)));
        }),
        ("a new width", |rig| {
            rig.host.size.0 += 40.0;
            rig.host.prepare();
        }),
    ];
    for (what, end) in ends {
        assert!(rig.host.replay_reflow(), "{what}");
        rig.host.prepare();
        assert_eq!(rig.host.reflow().moment().map(|m| m.progress()), Some(0.0));
        end(&mut rig);
        assert!(!rig.host.reflow().is_moving(), "{what} ends it");
    }
    rig.flip_without_motion(&on, false);
    assert!(!rig.host.replay_reflow(), "nothing to replay after a snap");
}

#[test]
fn the_hosts_clock_reaches_both_pages_and_scrubs_backwards() {
    let (mut rig, on) = hiding(spoken());
    rig.host.reflow_mut().set_clock(ReflowClock::Host);
    let before = rig.page();
    let reflow = rig.flip(&on, true).unwrap();
    let after = rig.page();
    let tuning = rig.tuning();
    let now = |rig: &mut Rig, p: f32| {
        rig.host.reflow_mut().set_progress(p);
        rig.clock.advance(60_000);
        assert!(rig.host.prepare().reflow.is_some(), "the motion holds");
        rig.moment_now(&before)
    };
    assert_same_glyphs(&now(&mut rig, 1.0), &after.glyphs, true, "host at 1");
    for p in [0.7f32, 0.3, 0.0] {
        let picture = drawn(
            &Moment::new(reflow.clone(), p, &tuning),
            &before.texts,
            &after.texts,
        );
        assert_eq!(now(&mut rig, p), picture, "scrubbed to {p}");
    }
    assert_same_glyphs(
        &opaque(&now(&mut rig, 0.0)),
        &before.glyphs,
        false,
        "back at 0",
    );
    rig.host.reflow_mut().finish();
    assert!(rig.host.prepare().reflow.is_none());
}

#[test]
fn a_change_during_a_motion_takes_over_from_where_everything_is_drawn() {
    for spring in [false, true] {
        let (mut rig, fillers_on) = hiding(spoken());
        let folded = rig.switch("fold", fold(1, 2));
        if spring {
            let mut tuning = rig.tuning();
            tuning.movement = Curve::Spring(Spring::new(260.0, 16.0, 1.0));
            rig.host.reflow_mut().set_tuning(tuning);
        }
        let before = rig.page();
        let first = rig.flip(&fillers_on, true).unwrap();
        rig.clock.advance(rig.length() * 2 / 5);
        rig.host.prepare();
        let visible =
            |g: Vec<super::Glyph>| g.into_iter().filter(|g| g.alpha > 1e-4).collect::<Vec<_>>();
        let then = visible(rig.moment_now(&before));
        let second = rig.flip(&folded, true).unwrap();
        assert!(!Rc::ptr_eq(&first, &second));
        assert_eq!(rig.host.reflow().moment().unwrap().progress(), 0.0);
        let what = format!("taken over (spring {spring})");
        assert_same_glyphs(&visible(rig.moment_now(&before)), &then, true, &what);
        let leftovers: Vec<_> = second
            .pieces
            .iter()
            .filter(|p| p.kind == PieceKind::Leftover)
            .collect();
        assert!(!leftovers.is_empty(), "{what}: the fillers still fading");
        let end = drawn(
            &Moment::new(second.clone(), 1.0, &rig.tuning()),
            &before.texts,
            &rig.texts(),
        );
        assert!(
            end.iter().all(|g| g.alpha > 0.999 || g.alpha <= 0.0),
            "{what}"
        );
        assert_same_glyphs(&opaque(&end), &rig.page().glyphs, false, &what);
    }

    let mut rig = Rig::on(spoken(), (WIDTH, 2000.0));
    let folded = rig.switch("fold", fold(1, 2));
    let fillers_on = rig.switch("fillers", fillers);
    rig.flip_without_motion(&folded, true);
    let first = rig.flip(&folded, false).expect("unfolding");
    let t = first.timeline(&rig.tuning());
    let into = (t.block_fade.start + t.block_fade.end) / 2.0;
    rig.clock
        .advance(first.length(&rig.tuning()).mul_f32(into).as_millis() as u64);
    rig.host.prepare();
    let was = rig.host.reflow().moment().unwrap().block(2).unwrap().alpha;
    assert!(was > 0.05 && was < 0.95, "{was}");
    let second = rig.flip(&fillers_on, true).unwrap();
    let alpha = |p: f32| {
        Moment::new(second.clone(), p, &rig.tuning())
            .block(2)
            .unwrap()
            .alpha
    };
    assert!(
        (alpha(0.0) - was).abs() < 1e-3,
        "a fade in goes on from {was}"
    );
    assert_eq!(alpha(1.0), 1.0);
}

#[test]
fn a_moment_answers_where_a_range_a_row_and_a_point_are_drawn() {
    let (mut rig, on) = hiding(spoken());
    let folded = rig.switch("fold", fold(1, 2));
    folded.set(true);
    let reflow = rig.flip(&on, true).unwrap();
    let tuning = rig.tuning();
    let went = find(rig.host.editor.document(), "went");
    for p in [0.0f32, 0.6, 1.0] {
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
        let rest = reflow
            .blocks
            .iter()
            .find(|b| b.index == below.index)
            .unwrap();
        let row = moment.row(Side::Before, below.index, 0).unwrap();
        assert!((row.y - (below.origin.1 + below.layout.text_y)).abs() < 0.01);
        let (x, y) = (rest.from.0 + 5.0, rest.from.1 + 3.0);
        let now = moment.point(Side::Before, x, y);
        assert!((now.0 - (below.origin.0 + 5.0)).abs() < 0.01);
        assert!((now.1 - (below.origin.1 + 3.0)).abs() < 0.01);
    }
}

#[test]
fn decorations_atoms_and_tables_move_with_their_text() {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("date").atomic()).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "so um we went down there").unwrap();
    doc.set_mark(find(&doc, "went"), &Mark::flag(builtin::CODE), true)
        .unwrap();
    doc.set_mark(find(&doc, "down"), &Mark::flag(builtin::UNDERLINE), true)
        .unwrap();
    let there = find(&doc, "there").start;
    doc.insert_atom(there, "date", &Payload::new().with("text", "Tue"))
        .unwrap();
    doc.split_block(doc.len(), proseframe::model::BlockType::Paragraph)
        .unwrap();
    doc.insert(doc.len(), "folded away").unwrap();
    doc.insert_table(doc.len(), 2, 2).unwrap();
    doc.take_changes();
    let mut rig = Rig::on(doc, (WIDTH, 2000.0));
    let on = rig.switch("both", |doc| {
        let mut out = fold(0, 1)(doc);
        out.push(HiddenRange::omitted(find(doc, "um ")));
        out
    });
    let table_before = rig.host.layout.tables()[0].painting();
    let reflow = rig.flip(&on, true).unwrap();
    let table_after = rig.host.layout.tables()[0].painting();
    let tuning = rig.tuning();
    let there_byte = rig
        .host
        .layout
        .block_layout(0)
        .unwrap()
        .text
        .find("there")
        .unwrap();
    let doc = rig.host.editor.document();
    let cell = doc
        .table(&doc.tables()[0])
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .first_block()
        .unwrap();
    let glyph_at = |m: &Moment, byte: usize| {
        let mut draws = Vec::new();
        m.glyphs(&mut draws);
        let g = draws
            .iter()
            .find(|d| d.block == 0 && d.byte_index == byte)
            .unwrap();
        (g.x, g.y)
    };
    let offsets = |p: f32| {
        let m = Moment::new(reflow.clone(), p, &tuning);
        let decoration = |kind: DecorationKind, byte: usize| {
            let d = m
                .decorations()
                .into_iter()
                .find(|d| d.kind == kind)
                .unwrap();
            let g = glyph_at(&m, byte);
            (d.rect.x - g.0, d.rect.y - g.1)
        };
        let atom = m.atoms()[0].bounds.x - glyph_at(&m, there_byte).0;
        let table = m.tables()[0].painting.frame.y - m.block(cell).unwrap().origin.1;
        (
            decoration(DecorationKind::Code, 9),
            decoration(DecorationKind::Underline, 14),
            atom,
            table,
        )
    };
    let rest = offsets(1.0);
    for p in [0.0f32, 0.5] {
        let now = offsets(p);
        assert!(
            (now.0.0 - rest.0.0).abs() < 0.01 && (now.0.1 - rest.0.1).abs() < 0.01,
            "code at {p}"
        );
        assert!(
            (now.1.0 - rest.1.0).abs() < 0.01 && (now.1.1 - rest.1.1).abs() < 0.01,
            "rule at {p}"
        );
        assert!((now.2 - rest.2).abs() < 0.01, "atom at {p}");
        assert!((now.3 - rest.3).abs() < 0.01, "table at {p}");
    }
    assert_eq!(
        Moment::new(reflow.clone(), 0.0, &tuning).tables()[0].painting,
        table_before
    );
    assert_eq!(
        Moment::new(reflow.clone(), 1.0, &tuning).tables()[0].painting,
        table_after
    );
    assert_eq!(
        reflow.blocks.iter().find(|b| b.index == 0).unwrap().role,
        BlockRole::Pieces
    );
    rig.clock.advance(rig.length() / 2);
    let frame = rig.host.prepare().reflow.expect("moving");
    let atoms = frame.passes.iter().flat_map(|p| &p.steps);
    assert_eq!(atoms.filter(|s| matches!(s, Step::Atom { .. })).count(), 1);

    rig.settle();
    let table = rig.switch("table", |doc| {
        let blocks: Vec<_> = doc.blocks().collect();
        vec![HiddenRange::folded(blocks[1].range.end..doc.len())]
    });
    let reflow = rig.flip(&table, true).unwrap();
    assert!(rig.host.layout.tables()[0].hidden);
    let opacity = |p: f32| Moment::new(reflow.clone(), p, &tuning).tables()[0].opacity;
    assert_eq!(
        (opacity(0.0), opacity(1.0)),
        (1.0, 0.0),
        "a folded table fades"
    );
}

#[test]
fn the_host_paints_the_motion_glyph_by_glyph() {
    let (mut rig, on) = hiding(spoken());
    rig.flip(&on, true).unwrap();
    let length = rig.length();
    rig.clock.advance(length / 2);
    let drawn = rig.host.draw();
    let glyphs = drawn.iter().filter(|d| matches!(d, Drawn::Glyph { .. }));
    assert!(glyphs.count() > 20);
    assert!(
        drawn
            .iter()
            .any(|d| matches!(d, Drawn::Text { block: 1, .. }))
    );
    rig.clock.advance(length);
    assert!(
        rig.host
            .draw()
            .iter()
            .all(|d| !matches!(d, Drawn::Glyph { .. }))
    );
}
