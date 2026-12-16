use proseframe::engine::Boundary;
use proseframe::engine::hidden::{HiddenKind, HiddenRange, HideMarks};
use proseframe::extension::layout::Affinity;
use proseframe::model::{BlockType, Document, Mark, MarkSpec, Range, Schema, testing};
use proseframe::view::fit::Sizing;
use proseframe::view::presentation::{Gap, GapHeight, Presentation};
use proseframe::view::reflow::{BlockRole, Moment, PieceKind, Reflow};
use std::rc::Rc;

use super::{Rig, WIDTH, at, drawn, start};
use crate::support::paragraphs;

const TURNS: [&str; 3] = [
    "alpha beta eta theta",
    "iota kappa lambda",
    "mu nu xi omicron",
];
const MOVED_DOWN: [&str; 3] = [
    "alpha beta",
    "eta theta iota kappa lambda",
    "mu nu xi omicron",
];
const LONG: [&str; 3] = [
    "alpha beta gamma delta epsilon zeta eta theta",
    "iota kappa lambda",
    "mu nu xi omicron",
];
const LONG_MOVED_DOWN: [&str; 3] = [
    "alpha beta gamma delta epsilon zeta",
    "eta theta iota kappa lambda",
    "mu nu xi omicron",
];

fn retype(doc: &mut Document, new: &[&str]) {
    let old: Vec<String> = (0..doc.block_count())
        .map(|i| doc.block_text(i).unwrap())
        .collect();
    let p = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let s = (0..old.len().min(new.len()) - p)
        .take_while(|k| old[old.len() - 1 - k] == new[new.len() - 1 - k])
        .count();
    let (om, nm) = (old.len() - p - s, new.len() - p - s);
    let a = start(doc, p);
    let last = p + om - 1;
    let b = start(doc, last) + old[last].chars().count();
    if b > a {
        doc.delete(Range::new(a, b)).unwrap();
    }
    let mut pos = a;
    for (k, text) in new[p..p + nm].iter().enumerate() {
        if k > 0 {
            doc.split_block(pos, BlockType::Paragraph).unwrap();
            pos += 1;
        }
        doc.insert(pos, text).unwrap();
        pos += text.chars().count();
    }
}

fn grouped(doc: &mut Document, edit: impl FnOnce(&mut Document)) {
    doc.begin_undo_group();
    edit(doc);
    doc.end_undo_group();
}

fn join_raw(doc: &mut Document) {
    let second = start(doc, 1);
    doc.delete(Range::new(second - 1, second)).unwrap();
    doc.insert(second - 1, " ").unwrap();
}

fn split_raw(doc: &mut Document, block: usize, word: &str) {
    let at = at(doc, block, word);
    doc.delete(Range::new(at - 1, at)).unwrap();
    doc.split_block(at - 1, BlockType::Paragraph).unwrap();
}

fn join(doc: &mut Document) {
    grouped(doc, join_raw)
}

fn split_at(doc: &mut Document, block: usize, word: &str) {
    grouped(doc, |doc| split_raw(doc, block, word))
}

fn move_words_down(doc: &mut Document) {
    grouped(doc, |doc| {
        join_raw(doc);
        split_raw(doc, 0, "eta");
    })
}

fn put_in(doc: &mut Document) {
    grouped(doc, |doc| {
        let second = start(doc, 1);
        doc.split_block(second - 1, BlockType::Paragraph).unwrap();
        doc.insert(second, "inserted words").unwrap();
    })
}

fn take_out(doc: &mut Document) {
    let (second, third) = (start(doc, 1), start(doc, 2));
    doc.delete(Range::new(second - 1, third - 1)).unwrap();
}

fn kind_of(reflow: &Reflow, texts: &[String], block: usize, word: &str) -> PieceKind {
    let byte = texts[block].find(word).unwrap();
    reflow
        .pieces
        .iter()
        .find(|p| {
            p.block == block
                && p.glyphs
                    .clone()
                    .any(|g| reflow.glyphs[g].byte_index == byte)
        })
        .unwrap_or_else(|| panic!("{word:?} is in no piece"))
        .kind
}

fn faded(reflow: &Reflow) -> usize {
    reflow
        .pieces
        .iter()
        .filter(|p| matches!(p.kind, PieceKind::Insert | PieceKind::Delete))
        .map(|p| p.glyphs.len())
        .sum()
}

fn block_of(reflow: &Reflow, index: usize) -> &proseframe::view::reflow::BlockMotion {
    reflow.blocks.iter().find(|b| b.index == index).unwrap()
}

struct Case {
    what: &'static str,
    texts: Vec<String>,
    edit: Box<dyn Fn(&mut Document)>,
    undoable: bool,
    check: fn(&Reflow, &[String]),
}

fn case(
    what: &'static str,
    texts: &[&str],
    undoable: bool,
    edit: impl Fn(&mut Document) + 'static,
    check: fn(&Reflow, &[String]),
) -> Case {
    Case {
        what,
        texts: texts.iter().map(|t| (*t).to_owned()).collect(),
        edit: Box::new(edit),
        undoable,
        check,
    }
}

fn words_went_down(reflow: &Reflow, texts: &[String]) {
    assert_eq!(texts, MOVED_DOWN);
    for (word, kind) in [
        ("eta", PieceKind::Down),
        ("theta", PieceKind::Down),
        ("iota", PieceKind::Slide),
        ("lambda", PieceKind::Down),
    ] {
        assert_eq!(kind_of(reflow, texts, 1, word), kind, "{word}");
    }
    assert!(faded(reflow) <= 2 && !reflow.folds);
    assert_eq!(block_of(reflow, 2).role, BlockRole::Moves);
    assert_eq!(block_of(reflow, 2).index_before, Some(2));
}

fn cases() -> Vec<Case> {
    let mut many: Vec<String> = TURNS.iter().map(|t| (*t).to_owned()).collect();
    many.extend((0..300).map(|i| format!("paragraph number {i} of the rest")));
    let mut replaced = many.clone();
    replaced[..2].clone_from_slice(&[MOVED_DOWN[0].to_owned(), MOVED_DOWN[1].to_owned()]);
    vec![
        case(
            "words moved by a marker",
            &TURNS,
            true,
            move_words_down,
            words_went_down,
        ),
        case(
            "words retyped",
            &TURNS,
            false,
            |d| retype(d, &MOVED_DOWN),
            words_went_down,
        ),
        case(
            "words moved up",
            &MOVED_DOWN,
            false,
            |d| retype(d, &TURNS),
            |r, t| {
                assert!(r.pieces.iter().any(|p| p.kind == PieceKind::Up));
                assert!(r.pieces.iter().all(|p| p.kind != PieceKind::Down));
                assert_eq!(kind_of(r, t, 1, "iota"), PieceKind::Slide);
            },
        ),
        case(
            "across wrapped rows",
            &LONG,
            false,
            |d| retype(d, &LONG_MOVED_DOWN),
            |r, _| assert!(faded(r) <= 2),
        ),
        case(
            "back across wrapped rows",
            &LONG_MOVED_DOWN,
            false,
            |d| retype(d, &LONG),
            |r, _| assert!(faded(r) <= 2),
        ),
        case(
            "a join",
            &["one two three four", "five six seven", "eight nine"],
            true,
            join,
            |r, t| {
                assert_eq!(t, ["one two three four five six seven", "eight nine"]);
                let below = block_of(r, 1);
                assert_eq!(
                    (below.role, below.index_before),
                    (BlockRole::Moves, Some(2))
                );
                assert!(below.to.1 < below.from.1);
            },
        ),
        case(
            "a split",
            &["one two three four", "eight nine"],
            true,
            |d| split_at(d, 0, "three"),
            |r, t| {
                assert_eq!(t, ["one two", "three four", "eight nine"]);
                assert!(
                    r.pieces
                        .iter()
                        .any(|p| p.kind == PieceKind::Down && p.block == 1)
                );
                let below = block_of(r, 2);
                assert_eq!(below.index_before, Some(1));
                assert!(below.to.1 > below.from.1);
            },
        ),
        case(
            "a paragraph put in",
            &["one", "two", "three"],
            true,
            put_in,
            |r, t| {
                assert_eq!(t, ["one", "inserted words", "two", "three"]);
                assert_eq!(block_of(r, 1).role, BlockRole::FadesIn);
                assert!(r.blocks_growing && r.folds);
            },
        ),
        case("a paragraph taken out", &TURNS, true, take_out, |r, _| {
            let gone = r
                .blocks
                .iter()
                .find(|b| b.role == BlockRole::FadesOut)
                .unwrap();
            assert!(gone.index >= 2, "a stand-in index past the page after");
            assert_eq!(gone.index_before, Some(1));
        }),
        case(
            "a whole new document",
            &many.iter().map(String::as_str).collect::<Vec<_>>(),
            false,
            move |d| *d = paragraphs(&replaced.iter().map(String::as_str).collect::<Vec<_>>()),
            |r, _| {
                assert!(faded(r) <= 2);
                assert!(
                    r.pieces
                        .iter()
                        .any(|p| p.kind == PieceKind::Down && p.block == 1)
                );
            },
        ),
    ]
}

#[test]
fn each_edit_starts_on_the_old_page_and_settles_on_the_new_and_back() {
    for case in cases() {
        let texts: Vec<&str> = case.texts.iter().map(String::as_str).collect();
        let mut rig = Rig::new(&texts);
        rig.host.set_animate_undo_redo(true);
        let first = rig.page();
        let forward = rig.edit(&*case.edit).expect(case.what);
        (case.check)(&forward, &rig.texts());
        rig.assert_ends(&forward, &first, case.what);
        if !case.undoable {
            continue;
        }
        let edited = rig.page();
        for (key, from, texts) in [
            ("cmd-z", &edited, &first.texts),
            ("cmd-shift-z", &first, &edited.texts),
        ] {
            rig.settle();
            rig.host.key(key);
            rig.host.prepare();
            assert_eq!(&rig.texts(), texts, "{}: {key}", case.what);
            let reflow = rig.host.reflow().current().cloned().expect("it moves");
            rig.assert_ends(&reflow, from, &format!("{key} of {}", case.what));
        }
    }
}

#[test]
fn nothing_moves_for_typing_reduced_motion_or_an_edit_not_asked_to_move() {
    let mut rig = Rig::new(&TURNS);
    rig.host.set_animate_undo_redo(true);
    let pos = start(rig.host.editor.document(), 1);
    rig.host.select(pos, pos);
    for key in ["x", " ", "backspace", "enter"] {
        rig.host.animate_next_edit();
        if key.len() == 1 {
            assert!(rig.host.type_text(key));
        } else {
            rig.host.key(key);
        }
        assert!(
            rig.host.prepare().reflow.is_none(),
            "{key:?} moved the page"
        );
    }

    let mut rig = Rig::new(&TURNS);
    move_words_down(rig.host.editor.document_mut());
    assert!(rig.host.prepare().reflow.is_none(), "not asked");
    rig.host.animate_next_edit();
    rig.host.prepare();
    retype(rig.host.editor.document_mut(), &TURNS);
    assert!(
        rig.host.prepare().reflow.is_none(),
        "asked before an earlier frame"
    );
    rig.host.key("cmd-z");
    assert!(
        rig.host.prepare().reflow.is_none(),
        "an undo not asked to move"
    );

    let mut rig = Rig::new(&TURNS);
    rig.host.set_reduced_motion(true);
    assert!(rig.edit(move_words_down).is_none(), "reduced motion");

    let mut rig = Rig::new(&TURNS);
    rig.host.set_reflow(false);
    assert!(rig.edit(move_words_down).is_none(), "the motion off");
}

#[test]
fn an_edit_and_a_hide_in_one_frame_are_one_motion() {
    let mut rig = Rig::new(&TURNS);
    let on = rig.switch("switch", |doc| {
        let r = super::find(doc, "kappa ");
        vec![HiddenRange::omitted(r)]
    });
    let before = rig.page();
    rig.host.animate_next_edit();
    move_words_down(rig.host.editor.document_mut());
    let reflow = rig.flip(&on, true).expect("one motion");
    assert!(reflow.edit.is_some());
    rig.assert_ends(&reflow, &before, "an edit and a hide");
}

#[test]
fn an_edit_or_a_hide_takes_a_motion_over_from_where_the_page_is_drawn() {
    for (first_edits, then_edits) in [(true, true), (true, false), (false, true)] {
        let mut rig = Rig::new(&TURNS);
        let on = rig.switch("switch", |doc| {
            vec![HiddenRange::omitted(super::find(doc, "kappa "))]
        });
        let before = rig.page();
        let mut edited = false;
        let mut step = |rig: &mut Rig, edits: bool| {
            let reflow = if edits {
                let again = edited;
                edited = true;
                rig.edit(|d| {
                    if again {
                        retype(d, &TURNS)
                    } else {
                        move_words_down(d)
                    }
                })
            } else {
                rig.flip(&on, true)
            };
            reflow.expect("a motion")
        };
        step(&mut rig, first_edits);
        rig.clock.advance(rig.length() / 3);
        rig.host.prepare();
        let middle = rig.page();
        let then = super::opaque(&rig.moment_now(&before));
        let second = step(&mut rig, then_edits);
        let now = drawn(
            &Moment::new(second, 0.0, &rig.tuning()),
            &middle.texts,
            &rig.texts(),
        );
        for g in &then {
            assert!(
                now.iter().any(|n| n.ch == g.ch
                    && (n.x - g.x).abs() < 0.5
                    && (n.y - g.y).abs() < 0.5
                    && n.alpha > 0.99),
                "edit {first_edits} then {then_edits}: {g:?} is not drawn where it was"
            );
        }
        rig.host.key("right");
        assert!(!rig.host.reflow().is_moving(), "a key finishes it");
    }
}

#[test]
fn the_edit_map_follows_text_across_a_split_and_a_join() {
    let mut rig = Rig::new(&TURNS);
    let doc = rig.host.editor.document();
    let (eta, iota, mu) = (at(doc, 0, "eta"), at(doc, 1, "iota"), at(doc, 2, "mu"));
    let reflow = rig.edit(move_words_down).unwrap();
    let map = reflow.edit.clone().expect("an edit map");
    let doc = rig.host.editor.document();
    let eta_now = at(doc, 1, "eta");
    assert_eq!(map.map(eta), Some(eta_now));
    assert_eq!(map.map(iota), Some(at(doc, 1, "iota")));
    assert_eq!(map.map(mu), Some(at(doc, 2, "mu")));
    assert_eq!(map.map_back(eta_now), Some(eta));
    assert_eq!(map.map_range(eta..eta + 9), vec![eta_now..eta_now + 9]);
    assert_eq!(map.map(eta - 1), None);
    let boxes = Moment::new(reflow.clone(), 0.0, &rig.tuning()).range(eta_now..eta_now + 3);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(boxes[0].rect.y >= rig.host.layout.block_top(0));
}

fn gaps(at: &[(usize, f32)]) -> Presentation {
    at.iter().fold(Presentation::new(), |p, &(b, h)| {
        p.with_gap(Gap::new(Boundary::new(b, 0), GapHeight::Px(h)))
    })
}

#[test]
fn gaps_that_come_with_an_edit_start_where_they_were_and_end_where_they_are() {
    type Gaps = &'static [(usize, f32)];
    type Scene = (&'static [&'static str], Gaps, fn(&mut Document), Gaps);
    let scenes: [Scene; 3] = [
        (
            &["one two", "three four", "five six"],
            &[(1, 30.0)],
            |d| retype(d, &["one two", "three", "four five six"]),
            &[(1, 50.0), (2, 20.0)],
        ),
        (
            &["one two", "three", "four five six"],
            &[(1, 50.0), (2, 20.0)],
            |d| retype(d, &["one two", "three four", "five six"]),
            &[],
        ),
        (
            &TURNS,
            &[(0, 24.0), (1, 24.0)],
            |d| split_at(d, 0, "eta"),
            &[(0, 24.0), (1, 24.0), (2, 24.0)],
        ),
    ];
    for (texts, from, edit, to) in scenes {
        let mut rig = Rig::new(texts);
        rig.host.set_presentation(gaps(from));
        rig.settle();
        let before = rig.page();
        let frames_before = rig.host.gap_frames();
        rig.host.animate_next_edit();
        edit(rig.host.editor.document_mut());
        rig.host.set_presentation(gaps(to));
        rig.host.prepare();
        let reflow = rig.host.reflow().current().cloned().expect("one motion");
        rig.assert_ends(&reflow, &before, &format!("{texts:?}"));
        let frames_after = rig.host.gap_frames();
        let tuning = rig.tuning();
        for (p, side, frames) in [(0.0, true, &frames_before), (1.0, false, &frames_after)] {
            for gap in Moment::new(reflow.clone(), p, &tuning).gaps() {
                let index = if side { gap.before } else { gap.after };
                match index.and_then(|i| frames.iter().find(|(g, _)| *g == i)) {
                    Some((_, frame)) => assert!(
                        (gap.rect.y - frame.y).abs() < 0.01
                            && (gap.rect.height - frame.height).abs() < 0.01
                            && gap.opacity == 1.0,
                        "{gap:?} at {p} is not at {frame:?}"
                    ),
                    None => assert!(
                        gap.rect.height.abs() < 0.01 && gap.opacity <= 0.0,
                        "{gap:?} at {p}"
                    ),
                }
            }
        }
    }
}

#[test]
fn a_fitted_view_changes_height_with_the_edit() {
    let mut rig = Rig::new(&TURNS[..2]);
    rig.host.set_sizing(Sizing::fit_content());
    rig.host.prepare();
    let before = rig.host.fitted_height().unwrap();
    rig.host.take_settled_height_change();
    let reflow = rig.edit(|d| split_at(d, 0, "eta")).unwrap();
    let after = rig.host.settled_height().unwrap();
    assert!(after > before, "{before} -> {after}");
    let height = |p: f32| Moment::new(reflow.clone(), p, &rig.tuning()).height();
    assert_eq!((height(0.0), height(1.0)), (Some(before), Some(after)));
    assert_eq!(rig.host.take_settled_height_change(), Some(after));
}

const HIDDEN_MARK: &str = "hidden-word";
const PARAGRAPH: usize = 3;

fn off_screen_rig() -> Rig {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag(HIDDEN_MARK)).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    for i in 0..60 {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        let text = format!("paragraph {i} says the ferry left the pier before the tide");
        doc.insert(doc.len(), &text).unwrap();
    }
    doc.take_changes();
    let mut rig = Rig::on(doc, (WIDTH, 400.0));
    rig.host.set_animate_undo_redo(true);
    rig.host.editor.set_hidden_text(
        "marks",
        Rc::new(HideMarks::named(HiddenKind::Omitted, [HIDDEN_MARK])),
    );
    rig.host.prepare();
    rig
}

fn view_top(rig: &Rig) -> f32 {
    rig.host.frame_state().scroll_y() - rig.host.layout.typography().padding
}

fn drawn_y(rig: &Rig, reflow: &Rc<Reflow>, pos: usize, p: f32) -> Option<(f32, f32)> {
    let boxes = Moment::new(reflow.clone(), p, &rig.tuning()).range(pos..pos + 1);
    let weight: f32 = boxes.iter().map(|b| b.opacity).sum();
    (weight > 0.0).then(|| {
        let y = boxes.iter().map(|b| b.rect.y * b.opacity).sum::<f32>() / weight;
        (y - view_top(rig), weight)
    })
}

fn rest_y(rig: &mut Rig, pos: usize) -> f32 {
    let (block, offset) = rig.host.layout.locate_position(pos);
    let layout = rig.host.layout.block_layout(block).cloned().unwrap();
    let row = layout.row_of_offset(offset, Affinity::Downstream);
    rig.host.layout.block_top(block) + layout.row_top(row) - view_top(rig)
}

fn undo_off_screen(
    laid_out: bool,
    change: fn(&mut Document, usize),
) -> (Rig, Rc<Reflow>, usize, f32) {
    let mut rig = off_screen_rig();
    let ferry = at(rig.host.editor.document(), PARAGRAPH, "ferry");
    let pier = at(rig.host.editor.document(), PARAGRAPH, "left the pier");
    rig.host.select(ferry, ferry);
    rig.edit(|doc| change(doc, ferry))
        .expect("the change moves");
    rig.settle();
    rig.host.wheel(3500.0);
    rig.settle();
    let was = rest_y(&mut rig, pier);
    assert!(was < -400.0, "far above the view: {was}");
    if !laid_out {
        let end = rig.host.editor.document().len() - 1;
        rig.host.select(end, end);
        rig.host.size.0 = WIDTH + 20.0;
        rig.settle();
        rig.host.size.0 = WIDTH;
        rig.settle();
        assert!(rig.host.layout.block_layout(PARAGRAPH).is_none());
    }
    rig.host.key("cmd-z");
    rig.host.prepare();
    let reflow = rig
        .host
        .reflow()
        .current()
        .cloned()
        .expect("the undo moves");
    (rig, reflow, pier, was)
}

#[test]
fn an_undo_off_screen_slides_a_paragraph_in_unless_its_letters_changed() {
    for laid_out in [true, false] {
        let (mut rig, reflow, pier, was) = undo_off_screen(laid_out, |doc, ferry| {
            doc.set_mark(ferry..ferry + 6, &Mark::flag(HIDDEN_MARK), true)
                .unwrap();
        });
        assert_ne!(block_of(&reflow, PARAGRAPH).role, BlockRole::FadesIn);
        let (first, weight) = drawn_y(&rig, &reflow, pier, 0.0).expect("drawn on frame 0");
        assert!((weight - 1.0).abs() < 1e-3, "at full opacity: {weight}");
        assert!(first < -400.0, "frame 0 has it far above the view: {first}");
        if laid_out {
            assert!((first - was).abs() < 0.5, "{first}, {was}");
        }
        let (last, weight) = drawn_y(&rig, &reflow, pier, 1.0).unwrap();
        assert!((weight - 1.0).abs() < 1e-3);
        let now = rest_y(&mut rig, pier);
        assert!(
            (0.0..400.0).contains(&now) && (last - now).abs() < 0.5,
            "{last}, {now}"
        );
    }

    let (rig, reflow, pier, _) = undo_off_screen(true, |doc, ferry| {
        doc.delete(Range::new(ferry, ferry + 6)).unwrap();
    });
    assert_eq!(block_of(&reflow, PARAGRAPH).role, BlockRole::FadesIn);
    assert!(
        drawn_y(&rig, &reflow, pier - 6, 0.0).is_none(),
        "not drawn on frame 0"
    );
}
