use crate::support::paragraphs;
use std::cell::Cell;
use std::rc::Rc;

use proseframe::engine::Boundary;
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::extension::glyphs::row_glyphs_at;
use proseframe::model::{BlockType, Contents, Document, Mark, Range, testing};
use proseframe::view::clock::ManualClock;
use proseframe::view::presentation::{Gap, GapHeight, Presentation};
use proseframe::view::reflow::{
    BlockRole, Curve, Moment, Order, PieceKind, Reflow, ReflowTuning, Spring,
};
use proseframe::view::test_host::TestHost;

const WIDTH: f32 = 300.0;

fn start(doc: &Document, index: usize) -> usize {
    doc.block(index).unwrap().range.start + 1
}

fn at(doc: &Document, index: usize, word: &str) -> usize {
    let text = doc.block_text(index).unwrap();
    let byte = text
        .match_indices(word)
        .map(|(b, _)| b)
        .find(|&b| b == 0 || text[..b].ends_with(' '))
        .unwrap_or_else(|| panic!("{word:?} in {text:?}"));
    start(doc, index) + text[..byte].chars().count()
}

fn retype(doc: &mut Document, new: &[&str]) {
    let old: Vec<String> = (0..doc.block_count())
        .map(|i| doc.block_text(i).unwrap())
        .collect();
    let p = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let max_s = old.len().min(new.len()) - p;
    let s = (0..max_s)
        .take_while(|k| old[old.len() - 1 - k] == new[new.len() - 1 - k])
        .count();
    let (om, nm) = (old.len() - p - s, new.len() - p - s);
    assert!(om > 0 && nm > 0, "a stretch to retype");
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct Glyph {
    ch: char,
    x: f32,
    y: f32,
    alpha: f32,
}

fn sorted(mut glyphs: Vec<Glyph>) -> Vec<Glyph> {
    glyphs.sort_by(|a, b| {
        a.y.total_cmp(&b.y)
            .then(a.x.total_cmp(&b.x))
            .then(a.ch.cmp(&b.ch))
    });
    glyphs
}

fn char_at(text: &str, byte: usize) -> char {
    text[byte..].chars().next().unwrap_or('?')
}

struct Rig {
    host: TestHost,
    clock: ManualClock,
}

impl Rig {
    fn new(texts: &[&str]) -> Rig {
        let mut host = TestHost::new(paragraphs(texts));
        host.size = (WIDTH, 2000.0);
        let clock = ManualClock::new(0);
        host.set_clock(clock.clone());
        host.set_reduced_motion(false);
        host.set_reflow(true);
        host.prepare();
        Rig { host, clock }
    }

    fn texts(&self) -> Vec<String> {
        let doc = self.host.editor.document();
        (0..doc.block_count())
            .map(|i| doc.block_text(i).unwrap())
            .collect()
    }

    fn page(&mut self) -> Vec<Glyph> {
        let mut out = Vec::new();
        for (_, place, block) in self.host.layout.laid_out_places_in(-1000.0..5000.0) {
            for row in 0..block.rows() {
                for g in row_glyphs_at(&block, place.x, place.y, row) {
                    out.push(Glyph {
                        ch: char_at(&block.text, g.byte_index),
                        x: g.x,
                        y: g.y,
                        alpha: 1.0,
                    });
                }
            }
        }
        sorted(out)
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Document)) -> Option<Rc<Reflow>> {
        self.host.animate_next_edit();
        edit(self.host.editor.document_mut());
        self.host.prepare();
        self.host.reflow().current().cloned()
    }

    fn tuning(&self) -> ReflowTuning {
        self.host.reflow().tuning().clone()
    }

    fn length(&self) -> u64 {
        self.host.reflow().length().unwrap().as_millis() as u64 + 1
    }
}

fn drawn(moment: &Moment, before: &[String], after: &[String]) -> Vec<Glyph> {
    let reflow = moment.reflow();
    let mut out = Vec::new();
    for block in moment.blocks() {
        if block.role != BlockRole::Moves {
            continue;
        }
        for row in 0..block.layout.rows() {
            for g in row_glyphs_at(&block.layout, block.origin.0, block.origin.1, row) {
                out.push(Glyph {
                    ch: char_at(&block.layout.text, g.byte_index),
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
        let piece = &reflow.pieces[reflow.piece_of_glyph(d.source).unwrap()];
        let ch = match piece.kind {
            PieceKind::Delete | PieceKind::FoldOut | PieceKind::Hide => {
                let (block, byte) = reflow.glyph_before(d.source).expect("on the page before");
                char_at(&before[block], byte)
            }
            _ => char_at(&after[d.block], d.byte_index),
        };
        out.push(Glyph {
            ch,
            x: d.x,
            y: d.y,
            alpha: d.opacity,
        });
    }
    sorted(out)
}

fn opaque(glyphs: &[Glyph]) -> Vec<Glyph> {
    glyphs.iter().copied().filter(|g| g.alpha > 0.999).collect()
}

#[track_caller]
fn assert_same_page(drawn: &[Glyph], expected: &[Glyph], what: &str) {
    let text = |g: &[Glyph]| g.iter().map(|g| g.ch).collect::<String>();
    assert_eq!(
        drawn.len(),
        expected.len(),
        "{what}: {} glyphs drawn, {} on the page\ndrawn:    {:?}\nexpected: {:?}",
        drawn.len(),
        expected.len(),
        text(drawn),
        text(expected),
    );
    for (d, e) in drawn.iter().zip(expected) {
        assert!(
            d.ch == e.ch && (d.x - e.x).abs() < 0.01 && (d.y - e.y).abs() < 0.01,
            "{what}: drew {d:?} where the page has {e:?}"
        );
    }
}

fn curves() -> Vec<Curve> {
    let mut out = Curve::NAMED.to_vec();
    out.push(Curve::Bezier(0.3, -0.4, 0.2, 1.4));
    out.push(Curve::Spring(Spring::new(300.0, 12.0, 1.0)));
    out.push(Curve::custom(|t| t.sqrt()));
    out
}

#[track_caller]
fn check_ends(
    reflow: &Rc<Reflow>,
    tuning: &ReflowTuning,
    (texts_before, texts_after): (&[String], &[String]),
    (before, after): (&[Glyph], &[Glyph]),
    what: &str,
) {
    for curve in curves() {
        for order in Order::ALL {
            let mut t = tuning.clone();
            t.movement = curve.clone();
            t.fade = curve.clone();
            t.words.order = order;
            t.blocks.order = order;
            let what = format!("{what} under {curve:?}, {order:?}");
            for (p, page) in [(0.0, before), (1.0, after)] {
                let picture = drawn(
                    &Moment::new(reflow.clone(), p, &t),
                    texts_before,
                    texts_after,
                );
                assert!(
                    picture.iter().all(|g| g.alpha > 0.999 || g.alpha <= 0.0),
                    "{what}: a glyph half faded at {p}"
                );
                assert_same_page(&opaque(&picture), page, &format!("{what} at {p}"));
            }
        }
    }
}

fn turns() -> Vec<&'static str> {
    vec![
        "alpha beta eta theta",
        "iota kappa lambda",
        "mu nu xi omicron",
    ]
}

fn move_words_down(doc: &mut Document) {
    doc.begin_undo_group();
    let second = start(doc, 1);
    doc.delete(Range::new(second - 1, second)).unwrap();
    doc.insert(second - 1, " ").unwrap();
    let eta = at(doc, 0, "eta theta");
    doc.delete(Range::new(eta - 1, eta)).unwrap();
    doc.split_block(eta - 1, BlockType::Paragraph).unwrap();
    doc.end_undo_group();
}

const MOVED_DOWN: [&str; 3] = [
    "alpha beta",
    "eta theta iota kappa lambda",
    "mu nu xi omicron",
];

fn long_turns() -> Vec<&'static str> {
    vec![
        "alpha beta gamma delta epsilon zeta eta theta",
        "iota kappa lambda",
        "mu nu xi omicron",
    ]
}

const LONG_MOVED_DOWN: [&str; 3] = [
    "alpha beta gamma delta epsilon zeta",
    "eta theta iota kappa lambda",
    "mu nu xi omicron",
];

#[test]
fn words_moved_to_the_next_paragraph_leave_right_and_enter_from_the_left() {
    for retyped in [false, true] {
        let mut rig = Rig::new(&turns());
        let tuning = rig.tuning();
        let (texts_before, before) = (rig.texts(), rig.page());
        let reflow = rig
            .edit(|doc| {
                if retyped {
                    retype(doc, &MOVED_DOWN);
                } else {
                    move_words_down(doc);
                }
            })
            .expect("a motion runs");
        let texts_after = rig.texts();
        assert_eq!(texts_after, MOVED_DOWN);
        let after = rig.page();
        let what = if retyped { "retyped" } else { "a marker moved" };
        check_ends(
            &reflow,
            &tuning,
            (&texts_before, &texts_after),
            (&before, &after),
            what,
        );
        let kind_of = |word: &str| {
            let byte = texts_after[1].find(word).unwrap();
            let g = reflow
                .glyphs
                .iter()
                .enumerate()
                .position(|(g, glyph)| {
                    glyph.byte_index == byte
                        && reflow.pieces[reflow.piece_of_glyph(g).unwrap()].block == 1
                        && reflow.glyph_before(g).is_some()
                })
                .unwrap_or_else(|| panic!("{what}: {word:?} is not a moving glyph"));
            reflow.pieces[reflow.piece_of_glyph(g).unwrap()].kind
        };
        assert_eq!(kind_of("eta"), PieceKind::Down, "{what}");
        assert_eq!(kind_of("theta"), PieceKind::Down, "{what}");
        assert_eq!(kind_of("iota"), PieceKind::Slide, "{what}");
        assert_eq!(kind_of("lambda"), PieceKind::Down, "{what}");
        let faded: usize = reflow
            .pieces
            .iter()
            .filter(|p| matches!(p.kind, PieceKind::Insert | PieceKind::Delete))
            .map(|p| p.glyphs.len())
            .sum();
        assert!(faded <= 2, "{what}: {faded} glyphs fade");
        assert!(!reflow.folds, "{what}");
        let third = reflow.blocks.iter().find(|b| b.index == 2).unwrap();
        assert_eq!(third.role, BlockRole::Moves, "{what}");
        assert_eq!(third.index_before, Some(2), "{what}");
    }
}

#[test]
fn moving_words_across_wrapped_rows_starts_and_ends_on_the_pages() {
    for (from, to) in [
        (long_turns(), LONG_MOVED_DOWN.to_vec()),
        (LONG_MOVED_DOWN.to_vec(), long_turns()),
    ] {
        let mut rig = Rig::new(&from);
        let tuning = rig.tuning();
        let (texts_before, before) = (rig.texts(), rig.page());
        let reflow = rig.edit(|doc| retype(doc, &to)).expect("a motion runs");
        let texts_after = rig.texts();
        let after = rig.page();
        check_ends(
            &reflow,
            &tuning,
            (&texts_before, &texts_after),
            (&before, &after),
            &format!("{from:?} to {to:?}"),
        );
        let faded: usize = reflow
            .pieces
            .iter()
            .filter(|p| matches!(p.kind, PieceKind::Insert | PieceKind::Delete))
            .map(|p| p.glyphs.len())
            .sum();
        assert!(faded <= 2, "{faded} glyphs fade");
    }
}

#[test]
fn words_moved_to_the_previous_paragraph_leave_left_and_enter_from_the_right() {
    let mut rig = Rig::new(&MOVED_DOWN);
    let tuning = rig.tuning();
    let (texts_before, before) = (rig.texts(), rig.page());
    let new = turns();
    let reflow = rig.edit(|doc| retype(doc, &new)).expect("a motion runs");
    let texts_after = rig.texts();
    let after = rig.page();
    check_ends(
        &reflow,
        &tuning,
        (&texts_before, &texts_after),
        (&before, &after),
        "back up",
    );
    let ups: Vec<_> = reflow
        .pieces
        .iter()
        .filter(|p| p.kind == PieceKind::Up)
        .collect();
    assert!(!ups.is_empty(), "eta theta go up: {:#?}", reflow.pieces);
    for piece in &ups {
        let text: String = piece
            .glyphs
            .clone()
            .map(|g| char_at(&texts_after[piece.block], reflow.glyphs[g].byte_index))
            .collect();
        assert!(
            ["eta theta", "lambda", " "].contains(&text.trim_end()) || text.trim().is_empty(),
            "only the moved words and the wrapped word go up: {text:?}"
        );
    }
    assert!(
        reflow.pieces.iter().all(|p| p.kind != PieceKind::Down),
        "nothing goes down"
    );
    let iota = texts_after[1].find("iota").unwrap();
    let piece = reflow
        .pieces
        .iter()
        .find(|p| {
            p.block == 1
                && p.glyphs
                    .clone()
                    .any(|g| reflow.glyphs[g].byte_index == iota)
        })
        .unwrap();
    assert_eq!(piece.kind, PieceKind::Slide);
}

#[test]
fn a_join_and_a_split_move_the_text_and_slide_what_is_below() {
    let mut rig = Rig::new(&["one two three four", "five six seven", "eight nine"]);
    let tuning = rig.tuning();
    let (texts_before, before) = (rig.texts(), rig.page());
    let below_before = rig.host.layout.block_top(2);
    let reflow = rig
        .edit(|doc| {
            let second = start(doc, 1);
            doc.delete(Range::new(second - 1, second)).unwrap();
            doc.insert(second - 1, " ").unwrap();
        })
        .expect("a join moves");
    let texts_after = rig.texts();
    assert_eq!(
        texts_after,
        ["one two three four five six seven", "eight nine"]
    );
    let after = rig.page();
    check_ends(
        &reflow,
        &tuning,
        (&texts_before, &texts_after),
        (&before, &after),
        "a join",
    );
    let below = reflow.blocks.iter().find(|b| b.index == 1).unwrap();
    assert_eq!(below.index_before, Some(2));
    assert_eq!(below.role, BlockRole::Moves);
    assert!((below.from.1 - below_before).abs() < 0.01);
    assert!(below.to.1 < below.from.1);

    let mut rig = Rig::new(&["one two three four", "eight nine"]);
    let (texts_before, before) = (rig.texts(), rig.page());
    let reflow = rig
        .edit(|doc| {
            let three = at(doc, 0, "three");
            doc.delete(Range::new(three - 1, three)).unwrap();
            doc.split_block(three - 1, BlockType::Paragraph).unwrap();
        })
        .expect("a split moves");
    let texts_after = rig.texts();
    assert_eq!(texts_after, ["one two", "three four", "eight nine"]);
    let after = rig.page();
    check_ends(
        &reflow,
        &tuning,
        (&texts_before, &texts_after),
        (&before, &after),
        "a split",
    );
    assert!(
        reflow
            .pieces
            .iter()
            .any(|p| p.kind == PieceKind::Down && p.block == 1),
        "\"three four\" goes down into the new paragraph"
    );
    let moved = reflow.blocks.iter().find(|b| b.index == 2).unwrap();
    assert_eq!(moved.index_before, Some(1));
    assert!(moved.to.1 > moved.from.1, "what is below slides down");
}

fn gap_rig() -> Rig {
    let mut rig = Rig::new(&["one two", "three four", "five six"]);
    rig.host.set_presentation(
        Presentation::new().with_gap(Gap::new(Boundary::new(1, 0), GapHeight::Px(30.0))),
    );
    rig.host.prepare();
    rig.clock.advance(10_000);
    rig.host.prepare();
    assert!(!rig.host.reflow().is_moving());
    rig
}

#[test]
fn a_gap_that_comes_with_the_edit_grows_opens_and_closes_smoothly() {
    let mut rig = gap_rig();
    let tuning = rig.tuning();
    let (texts_before, before) = (rig.texts(), rig.page());
    let frames_before = rig.host.gap_frames();
    assert_eq!(frames_before.len(), 1);
    rig.host.animate_next_edit();
    retype(
        rig.host.editor.document_mut(),
        &["one two", "three", "four five six"],
    );
    rig.host.set_presentation(
        Presentation::new()
            .with_gap(Gap::new(Boundary::new(1, 0), GapHeight::Px(50.0)))
            .with_gap(Gap::new(Boundary::new(2, 0), GapHeight::Px(20.0))),
    );
    rig.host.prepare();
    let reflow = rig.host.reflow().current().cloned().expect("one motion");
    let texts_after = rig.texts();
    let after = rig.page();
    check_ends(
        &reflow,
        &tuning,
        (&texts_before, &texts_after),
        (&before, &after),
        "an edit with its gaps",
    );
    let frames_after = rig.host.gap_frames();
    assert_eq!(reflow.gaps.len(), 2, "{:#?}", reflow.gaps);
    let at = |p: f32| Moment::new(reflow.clone(), p, &tuning).gaps();
    let start = at(0.0);
    let grown = start.iter().find(|g| g.before.is_some()).unwrap();
    assert_eq!(grown.after, Some(0));
    assert!(
        (grown.rect.y - frames_before[0].1.y).abs() < 0.01,
        "{grown:?}"
    );
    assert!((grown.rect.height - 30.0).abs() < 0.01);
    assert_eq!(grown.opacity, 1.0);
    let opened = start.iter().find(|g| g.before.is_none()).unwrap();
    assert_eq!(opened.after, Some(1));
    assert!(opened.rect.height.abs() < 0.01 && opened.opacity <= 0.0);
    let end = at(1.0);
    for gap in &end {
        let frame = frames_after
            .iter()
            .find(|(i, _)| Some(*i) == gap.after)
            .unwrap()
            .1;
        assert!(
            (gap.rect.y - frame.y).abs() < 0.01 && (gap.rect.height - frame.height).abs() < 0.01,
            "{gap:?} ends at {frame:?}"
        );
        assert_eq!(gap.opacity, 1.0);
    }
    let middle = at(0.5);
    let grown = middle.iter().find(|g| g.before.is_some()).unwrap();
    assert!(
        grown.rect.height > 30.0 && grown.rect.height < 50.0,
        "{grown:?}"
    );
    let block = Moment::new(reflow.clone(), 0.5, &tuning).block(1).unwrap();
    let rest = reflow.blocks.iter().find(|b| b.index == 1).unwrap();
    let gap_to_block = rest.to.1 - frames_after[0].1.bottom();
    assert!(
        (block.origin.1 - grown.rect.bottom() - gap_to_block).abs() < 0.01,
        "the gap rides on its block: {grown:?}, block at {:?}",
        block.origin
    );

    rig.clock.advance(10_000);
    rig.host.prepare();
    rig.host.animate_next_edit();
    retype(
        rig.host.editor.document_mut(),
        &["one two", "three four", "five six"],
    );
    rig.host.set_presentation(Presentation::new());
    rig.host.prepare();
    let reflow = rig.host.reflow().current().cloned().expect("one motion");
    let start = Moment::new(reflow.clone(), 0.0, &tuning).gaps();
    assert_eq!(start.len(), 2);
    assert!(start.iter().all(|g| g.after.is_none() && g.opacity == 1.0));
    let end = Moment::new(reflow.clone(), 1.0, &tuning).gaps();
    assert!(
        end.iter()
            .all(|g| g.rect.height.abs() < 0.01 && g.opacity <= 0.0)
    );
}

struct Switch {
    on: Rc<Cell<bool>>,
    word: &'static str,
}

impl HiddenText for Switch {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        if !self.on.get() {
            return Vec::new();
        }
        (0..doc.block_count())
            .filter_map(|i| {
                let text = doc.block_text(i)?;
                let byte = text.find(self.word)?;
                let start = start(doc, i) + text[..byte].chars().count();
                Some(HiddenRange::omitted(
                    start..start + self.word.chars().count(),
                ))
            })
            .collect()
    }
}

#[test]
fn an_edit_and_a_change_of_what_is_hidden_in_one_frame_are_one_motion() {
    let mut rig = Rig::new(&turns());
    let on = Rc::new(Cell::new(false));
    rig.host.editor.set_hidden_text(
        "switch",
        Rc::new(Switch {
            on: on.clone(),
            word: "gamma ",
        }),
    );
    rig.host.prepare();
    let tuning = rig.tuning();
    let (texts_before, before) = (rig.texts(), rig.page());
    rig.host.animate_next_edit();
    move_words_down(rig.host.editor.document_mut());
    on.set(true);
    rig.host.editor.rehide();
    rig.host.prepare();
    let reflow = rig.host.reflow().current().cloned().expect("one motion");
    let texts_after = rig.texts();
    let after = rig.page();
    check_ends(
        &reflow,
        &tuning,
        (&texts_before, &texts_after),
        (&before, &after),
        "an edit and a hide",
    );
    assert!(after.iter().all(|g| g.ch != 'g' || g.y > 1000.0));
    assert!(reflow.edit.is_some());
}

#[test]
fn undo_of_an_edit_animates_back_when_asked() {
    let mut rig = Rig::new(&turns());
    rig.host.set_animate_undo_redo(true);
    let tuning = rig.tuning();
    let (texts_first, first) = (rig.texts(), rig.page());
    rig.edit(move_words_down).expect("the edit moves");
    rig.clock.advance(10_000);
    rig.host.prepare();
    let (texts_moved, moved) = (rig.texts(), rig.page());
    rig.host.key("cmd-z");
    rig.host.prepare();
    let reflow = rig.host.reflow().current().cloned().expect("undo moves");
    assert_eq!(rig.texts(), texts_first);
    check_ends(
        &reflow,
        &tuning,
        (&texts_moved, &texts_first),
        (&moved, &first),
        "undo",
    );
    assert!(reflow.pieces.iter().any(|p| p.kind == PieceKind::Up));
    rig.clock.advance(10_000);
    rig.host.prepare();
    rig.host.key("cmd-shift-z");
    rig.host.prepare();
    let reflow = rig.host.reflow().current().cloned().expect("redo moves");
    assert_eq!(rig.texts(), texts_moved);
    check_ends(
        &reflow,
        &tuning,
        (&texts_first, &texts_moved),
        (&first, &moved),
        "redo",
    );

    rig.clock.advance(10_000);
    rig.host.prepare();
    rig.host.set_animate_undo_redo(false);
    rig.host.key("cmd-z");
    let frame = rig.host.prepare();
    assert!(frame.reflow.is_none() && !rig.host.reflow().is_moving());
}

#[test]
fn an_edit_during_a_motion_takes_it_over_and_a_key_finishes_it() {
    let mut rig = Rig::new(&turns());
    let tuning = rig.tuning();
    let texts_before = rig.texts();
    let first = rig.edit(move_words_down).expect("the first edit moves");
    rig.clock.advance(rig.length() / 3);
    rig.host.prepare();
    let texts_middle = rig.texts();
    let drawn_then = opaque(&drawn(
        rig.host.reflow().moment().unwrap(),
        &texts_before,
        &texts_middle,
    ));
    assert!(!drawn_then.is_empty());
    let _ = first;
    let new = turns();
    let second = rig.edit(|doc| retype(doc, &new)).expect("the second moves");
    let texts_after = rig.texts();
    let now = drawn(
        &Moment::new(second.clone(), 0.0, &tuning),
        &texts_middle,
        &texts_after,
    );
    for g in &drawn_then {
        assert!(
            now.iter().any(|n| n.ch == g.ch
                && (n.x - g.x).abs() < 0.5
                && (n.y - g.y).abs() < 0.5
                && n.alpha > 0.99),
            "{g:?} is not drawn where it was"
        );
    }
    assert!(rig.host.reflow().is_moving());
    rig.host.key("right");
    assert!(!rig.host.reflow().is_moving());
}

#[test]
fn reduced_motion_snaps_and_a_host_that_did_not_ask_sees_no_motion() {
    let mut rig = Rig::new(&turns());
    move_words_down(rig.host.editor.document_mut());
    let frame = rig.host.prepare();
    assert!(frame.reflow.is_none() && !rig.host.reflow().is_moving());
    rig.host.animate_next_edit();
    rig.host.prepare();
    let new = turns();
    retype(rig.host.editor.document_mut(), &new);
    assert!(rig.host.prepare().reflow.is_none());
    let mut rig = Rig::new(&turns());
    rig.host.set_reduced_motion(true);
    assert!(rig.edit(move_words_down).is_none());
    let mut rig = Rig::new(&turns());
    rig.host.set_reflow(false);
    assert!(rig.edit(move_words_down).is_none());
}

#[test]
fn typing_never_animates() {
    let mut rig = Rig::new(&turns());
    rig.host.set_animate_undo_redo(true);
    let pos = start(rig.host.editor.document(), 1);
    rig.host.select(pos, pos);
    rig.host.animate_next_edit();
    for text in ["x", "y", " ", "z"] {
        assert!(rig.host.type_text(text));
        let frame = rig.host.prepare();
        assert!(frame.reflow.is_none(), "typing {text:?} moved the page");
    }
    rig.host.animate_next_edit();
    rig.host.key("backspace");
    assert!(
        rig.host.prepare().reflow.is_none(),
        "a deletion moved the page"
    );
    rig.host.key("enter");
    assert!(
        rig.host.prepare().reflow.is_none(),
        "a new paragraph moved the page"
    );
    assert!(!rig.host.reflow().is_moving());
}

#[test]
fn the_edit_map_follows_text_across_a_split_and_a_join() {
    let mut rig = Rig::new(&turns());
    let doc = rig.host.editor.document();
    let eta = at(doc, 0, "eta");
    let iota = at(doc, 1, "iota");
    let mu = at(doc, 2, "mu");
    let reflow = rig.edit(move_words_down).expect("a motion");
    let map = reflow.edit.clone().expect("an edit map");
    let doc = rig.host.editor.document();
    assert_eq!(map.map(eta), Some(at(doc, 1, "eta")));
    assert_eq!(map.map(iota), Some(at(doc, 1, "iota")));
    assert_eq!(map.map(mu), Some(at(doc, 2, "mu")));
    assert_eq!(map.map_back(at(doc, 1, "eta")), Some(eta));
    let after = map.map_range(eta..eta + "eta theta".len());
    assert_eq!(after, vec![at(doc, 1, "eta")..at(doc, 1, "eta") + 9]);
    assert_eq!(map.map(eta - 1), None);
    let tuning = rig.tuning();
    let moment = Moment::new(reflow.clone(), 0.0, &tuning);
    let eta_now = at(doc, 1, "eta");
    let boxes = moment.range(eta_now..eta_now + 3);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    let first_rows = rig.host.layout.block_top(0);
    assert!(boxes[0].rect.y >= first_rows, "{boxes:?}");
}

#[test]
fn a_whole_paragraph_put_in_or_taken_out_fades_and_what_is_below_slides() {
    let mut rig = Rig::new(&["one", "two", "three"]);
    let tuning = rig.tuning();
    let (texts_before, before) = (rig.texts(), rig.page());
    let reflow = rig
        .edit(|doc| {
            let second = start(doc, 1);
            doc.split_block(second - 1, BlockType::Paragraph).unwrap();
            doc.insert(second, "inserted words").unwrap();
        })
        .expect("a motion");
    let texts_after = rig.texts();
    assert_eq!(texts_after, ["one", "inserted words", "two", "three"]);
    let after = rig.page();
    check_ends(
        &reflow,
        &tuning,
        (&texts_before, &texts_after),
        (&before, &after),
        "a paragraph put in",
    );
    let new = reflow.blocks.iter().find(|b| b.index == 1).unwrap();
    assert_eq!(new.role, BlockRole::FadesIn, "{:#?}", reflow.blocks);
    assert!(reflow.blocks_growing && reflow.folds);
    rig.clock.advance(10_000);
    rig.host.prepare();
    let (texts_before, before) = (rig.texts(), rig.page());
    let reflow = rig
        .edit(|doc| {
            let second = start(doc, 1);
            doc.delete(Range::new(second - 1, second + "inserted words".len()))
                .unwrap();
        })
        .expect("a motion");
    let texts_after = rig.texts();
    assert_eq!(texts_after, ["one", "two", "three"]);
    let after = rig.page();
    check_ends(
        &reflow,
        &tuning,
        (&texts_before, &texts_after),
        (&before, &after),
        "a paragraph taken out",
    );
    let gone = reflow
        .blocks
        .iter()
        .find(|b| b.role == BlockRole::FadesOut)
        .expect("the paragraph fades out");
    assert!(gone.index >= 3, "a stand-in index past the page after");
    assert_eq!(gone.index_before, Some(1));
}

type Edit = (&'static str, Vec<&'static str>, fn(&mut Document));

fn each_edit() -> Vec<Edit> {
    fn join(doc: &mut Document) {
        doc.begin_undo_group();
        let second = start(doc, 1);
        doc.delete(Range::new(second - 1, second)).unwrap();
        doc.insert(second - 1, " ").unwrap();
        doc.end_undo_group();
    }
    fn split(doc: &mut Document) {
        doc.begin_undo_group();
        let kappa = at(doc, 1, "kappa");
        doc.delete(Range::new(kappa - 1, kappa)).unwrap();
        doc.split_block(kappa - 1, BlockType::Paragraph).unwrap();
        doc.end_undo_group();
    }
    fn put_in(doc: &mut Document) {
        doc.begin_undo_group();
        let second = start(doc, 1);
        doc.split_block(second - 1, BlockType::Paragraph).unwrap();
        doc.insert(second, "a new turn").unwrap();
        doc.end_undo_group();
    }
    fn take_out(doc: &mut Document) {
        let second = start(doc, 1);
        let third = start(doc, 2);
        doc.delete(Range::new(second - 1, third - 1)).unwrap();
    }
    vec![
        ("words moved", turns(), move_words_down),
        ("a join", turns(), join),
        ("a split", turns(), split),
        ("a paragraph put in", turns(), put_in),
        ("a paragraph taken out", turns(), take_out),
    ]
}

#[test]
fn the_views_undo_and_redo_of_each_edit_animate_back_and_forth() {
    for (what, texts, edit) in each_edit() {
        let mut rig = Rig::new(&texts);
        rig.host.set_animate_undo_redo(true);
        let tuning = rig.tuning();
        let (texts_first, first) = (rig.texts(), rig.page());
        let forward = rig.edit(edit).expect("the edit moves");
        let (texts_edited, edited) = (rig.texts(), rig.page());
        check_ends(
            &forward,
            &tuning,
            (&texts_first, &texts_edited),
            (&first, &edited),
            what,
        );
        rig.clock.advance(10_000);
        rig.host.prepare();
        rig.host.key("cmd-z");
        rig.host.prepare();
        assert_eq!(rig.texts(), texts_first, "{what}: undone");
        let back = rig.host.reflow().current().cloned().expect("undo moves");
        check_ends(
            &back,
            &tuning,
            (&texts_edited, &texts_first),
            (&edited, &first),
            &format!("undo of {what}"),
        );
        rig.clock.advance(10_000);
        rig.host.prepare();
        rig.host.key("cmd-shift-z");
        rig.host.prepare();
        assert_eq!(rig.texts(), texts_edited, "{what}: redone");
        let again = rig.host.reflow().current().cloned().expect("redo moves");
        check_ends(
            &again,
            &tuning,
            (&texts_first, &texts_edited),
            (&first, &edited),
            &format!("redo of {what}"),
        );
    }
}

fn kappa_switch(rig: &mut Rig) -> Rc<Cell<bool>> {
    let on = Rc::new(Cell::new(false));
    rig.host.editor.set_hidden_text(
        "switch",
        Rc::new(Switch {
            on: on.clone(),
            word: "kappa ",
        }),
    );
    rig.host.prepare();
    on
}

#[test]
fn a_hide_takes_over_an_edit_motion_and_an_edit_takes_over_a_hide() {
    for edit_first in [true, false] {
        let mut rig = Rig::new(&turns());
        let on = kappa_switch(&mut rig);
        let texts_before = rig.texts();
        if edit_first {
            rig.edit(move_words_down).expect("the edit moves");
        } else {
            on.set(true);
            rig.host.editor.rehide();
            rig.host.prepare();
            assert!(rig.host.reflow().is_moving(), "the hide moves");
        }
        rig.clock.advance(rig.length() / 3);
        rig.host.prepare();
        let texts_middle = rig.texts();
        let then = opaque(&drawn(
            rig.host.reflow().moment().unwrap(),
            &texts_before,
            &texts_middle,
        ));
        if edit_first {
            on.set(true);
            rig.host.editor.rehide();
            rig.host.prepare();
        } else {
            rig.edit(move_words_down).expect("the edit moves");
        }
        let second = rig.host.reflow().current().cloned().expect("taken over");
        let texts_after = rig.texts();
        let now = drawn(
            &Moment::new(second.clone(), 0.0, &rig.tuning()),
            &texts_middle,
            &texts_after,
        );
        let what = if edit_first {
            "a hide over an edit"
        } else {
            "an edit over a hide"
        };
        for g in &then {
            assert!(
                now.iter().any(|n| n.ch == g.ch
                    && (n.x - g.x).abs() < 0.5
                    && (n.y - g.y).abs() < 0.5
                    && n.alpha > 0.99),
                "{what}: {g:?} is not drawn where it was"
            );
        }
        rig.clock.advance(10_000);
        rig.host.prepare();
        assert!(!rig.host.reflow().is_moving(), "{what}: ended");
    }
}

#[test]
fn a_new_turn_opens_with_its_header_between_two_turns() {
    let mut rig = Rig::new(&turns());
    let headers = |blocks: &[usize]| {
        blocks.iter().fold(Presentation::new(), |p, &b| {
            p.with_gap(Gap::new(Boundary::new(b, 0), GapHeight::Px(24.0)))
        })
    };
    rig.host.set_presentation(headers(&[0, 1]));
    rig.host.prepare();
    rig.clock.advance(10_000);
    rig.host.prepare();
    let tuning = rig.tuning();
    let (texts_before, before) = (rig.texts(), rig.page());
    let frames_before = rig.host.gap_frames();
    rig.host.animate_next_edit();
    {
        let doc = rig.host.editor.document_mut();
        let eta = at(doc, 0, "eta");
        doc.delete(Range::new(eta - 1, eta)).unwrap();
        doc.split_block(eta - 1, BlockType::Paragraph).unwrap();
    }
    rig.host.set_presentation(headers(&[0, 1, 2]));
    rig.host.prepare();
    let reflow = rig.host.reflow().current().cloned().expect("one motion");
    let texts_after = rig.texts();
    assert_eq!(
        texts_after,
        [
            "alpha beta",
            "eta theta",
            "iota kappa lambda",
            "mu nu xi omicron"
        ]
    );
    let after = rig.page();
    check_ends(
        &reflow,
        &tuning,
        (&texts_before, &texts_after),
        (&before, &after),
        "a new turn",
    );
    let frames_after = rig.host.gap_frames();
    let gaps = Moment::new(reflow.clone(), 0.0, &tuning).gaps();
    assert_eq!(gaps.len(), 3, "{gaps:?}");
    for gap in &gaps {
        match gap.before {
            Some(i) => {
                let was = frames_before.iter().find(|(g, _)| *g == i).unwrap().1;
                assert!(
                    (gap.rect.y - was.y).abs() < 0.01
                        && (gap.rect.height - was.height).abs() < 0.01,
                    "{gap:?} starts where it was, {was:?}"
                );
            }
            None => {
                assert!(
                    gap.rect.height.abs() < 0.01 && gap.opacity <= 0.0,
                    "{gap:?}"
                );
                assert_eq!(gap.after, Some(1), "the new turn's header");
            }
        }
    }
    let iota = gaps.iter().find(|g| g.before == Some(1)).unwrap();
    assert_eq!(iota.after, Some(2));
    for gap in Moment::new(reflow.clone(), 1.0, &tuning).gaps() {
        let is = frames_after
            .iter()
            .find(|(g, _)| Some(*g) == gap.after)
            .unwrap()
            .1;
        assert!(
            (gap.rect.y - is.y).abs() < 0.01 && (gap.rect.height - is.height).abs() < 0.01,
            "{gap:?} ends where it is, {is:?}"
        );
    }
    assert!(
        reflow
            .pieces
            .iter()
            .any(|p| p.kind == PieceKind::Down && p.block == 1)
    );
    for p in [0.25, 0.5, 0.75] {
        let moment = Moment::new(reflow.clone(), p, &tuning);
        let new = moment
            .gaps()
            .into_iter()
            .find(|g| g.before.is_none())
            .unwrap();
        let below = moment
            .gaps()
            .into_iter()
            .find(|g| g.before == Some(1))
            .unwrap();
        assert!(
            new.rect.bottom() <= below.rect.y + 0.01,
            "{new:?} above {below:?} at {p}"
        );
        assert!(new.opacity >= 0.0 && new.opacity <= 1.0);
    }
}

#[test]
fn a_view_fitted_to_its_content_changes_height_with_the_edit() {
    use proseframe::view::fit::Sizing;
    let mut rig = Rig::new(&["alpha beta eta theta", "iota kappa lambda"]);
    rig.host.set_sizing(Sizing::fit_content());
    rig.host.prepare();
    let before = rig.host.fitted_height().unwrap();
    rig.host.take_height_change();
    rig.host.take_settled_height_change();
    let reflow = rig
        .edit(|doc| {
            let eta = at(doc, 0, "eta");
            doc.delete(Range::new(eta - 1, eta)).unwrap();
            doc.split_block(eta - 1, BlockType::Paragraph).unwrap();
        })
        .expect("a motion");
    let after = rig.host.settled_height().unwrap();
    assert!(after > before, "{before} -> {after}");
    let tuning = rig.tuning();
    let height = |p: f32| Moment::new(reflow.clone(), p, &tuning).height().unwrap();
    assert_eq!(height(0.0), before);
    assert_eq!(height(1.0), after);
    assert_eq!(rig.host.take_settled_height_change(), Some(after));
    let t = reflow.timeline(&tuning);
    let middle = height((t.vertical.start + t.vertical.end) / 2.0);
    assert!(middle > before && middle < after, "{middle}");
}

#[test]
fn a_host_that_replaces_the_whole_document_still_moves_what_is_on_screen() {
    let mut texts: Vec<String> = turns().iter().map(|t| (*t).to_owned()).collect();
    texts.extend((0..300).map(|i| format!("paragraph number {i} of the rest")));
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let mut rig = Rig::new(&refs);
    let tuning = rig.tuning();
    let (texts_before, before) = (rig.texts(), rig.page());
    let mut moved = texts.clone();
    moved[0] = "alpha beta".to_owned();
    moved[1] = "eta theta iota kappa lambda".to_owned();
    let moved_refs: Vec<&str> = moved.iter().map(String::as_str).collect();
    rig.host.animate_next_edit();
    *rig.host.editor.document_mut() = paragraphs(&moved_refs);
    rig.host.prepare();
    let reflow = rig.host.reflow().current().cloned().expect("a motion");
    let texts_after = rig.texts();
    assert_eq!(texts_after, moved);
    let after = rig.page();
    check_ends(
        &reflow,
        &tuning,
        (&texts_before, &texts_after),
        (&before, &after),
        "a new document",
    );
    let faded: usize = reflow
        .pieces
        .iter()
        .filter(|p| matches!(p.kind, PieceKind::Insert | PieceKind::Delete))
        .map(|p| p.glyphs.len())
        .sum();
    assert!(faded <= 2, "{faded} glyphs fade");
    assert!(
        reflow
            .pieces
            .iter()
            .any(|p| p.kind == PieceKind::Down && p.block == 1),
        "eta theta go down"
    );
}

const HIDDEN_MARK: &str = "hidden-word";

fn off_screen_rig() -> Rig {
    let mut schema = proseframe::model::Schema::builtin();
    schema
        .add_mark(proseframe::model::MarkSpec::flag(HIDDEN_MARK))
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    for i in 0..60 {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        doc.insert(
            doc.len(),
            &format!("paragraph {i} says the ferry left the pier before the tide"),
        )
        .unwrap();
    }
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.size = (WIDTH, 400.0);
    let clock = ManualClock::new(0);
    host.set_clock(clock.clone());
    host.set_reduced_motion(false);
    host.set_reflow(true);
    host.set_animate_undo_redo(true);
    host.editor.set_hidden_text(
        "marks",
        Rc::new(proseframe::engine::hidden::HideMarks::named(
            proseframe::engine::hidden::HiddenKind::Omitted,
            [HIDDEN_MARK],
        )),
    );
    host.prepare();
    Rig { host, clock }
}

const PARAGRAPH: usize = 3;

fn rest(rig: &mut Rig) {
    rig.clock.advance(10_000);
    rig.host.prepare();
}

fn view_top(rig: &Rig) -> f32 {
    rig.host.frame_state().scroll_y() - rig.host.layout.typography().padding
}

fn on_screen_y(rig: &mut Rig, pos: usize, progress: Option<f32>) -> Option<(f32, f32)> {
    let scroll = view_top(rig);
    let boxes = match progress {
        Some(p) => {
            let reflow = rig.host.reflow().current().cloned()?;
            Moment::new(reflow, p, &rig.tuning()).range(pos..pos + 1)
        }
        None => rig.host.reflow().moment()?.range(pos..pos + 1),
    };
    let weight: f32 = boxes.iter().map(|b| b.opacity).sum();
    (weight > 0.0).then(|| {
        let y = boxes.iter().map(|b| b.rect.y * b.opacity).sum::<f32>() / weight - scroll;
        (y, weight)
    })
}

fn at_rest_y(rig: &mut Rig, pos: usize) -> f32 {
    let (block, offset) = rig.host.layout.locate_position(pos);
    let place = rig.host.layout.block_top(block);
    let layout = rig
        .host
        .layout
        .block_layout(block)
        .cloned()
        .expect("laid out");
    let row = layout.row_of_offset(offset, proseframe::extension::layout::Affinity::Downstream);
    place + layout.row_top(row) - view_top(rig)
}

fn undo_off_screen(
    rig: &mut Rig,
    laid_out: bool,
    change: impl FnOnce(&mut Document, usize),
) -> (usize, Option<f32>) {
    let ferry = at(rig.host.editor.document(), PARAGRAPH, "ferry");
    let the = at(rig.host.editor.document(), PARAGRAPH, "left the pier");
    rig.host.select(ferry, ferry);
    rig.edit(|doc| change(doc, ferry))
        .expect("the change moves");
    rest(rig);
    rig.host.wheel(3500.0);
    rest(rig);
    let was = at_rest_y(rig, the);
    assert!(was < -400.0, "the paragraph is far above the view: {was}");
    if !laid_out {
        let end = rig.host.editor.document().len() - 1;
        rig.host.select(end, end);
        rig.host.size.0 = WIDTH + 20.0;
        rest(rig);
        rig.host.size.0 = WIDTH;
        rest(rig);
        assert!(rig.host.layout.block_layout(PARAGRAPH).is_none());
    }
    rig.host.key("cmd-z");
    rig.host.prepare();
    (the, laid_out.then_some(was))
}

#[test]
fn a_paragraph_off_screen_whose_hidden_range_an_undo_removes_slides_in_at_full_opacity() {
    for laid_out in [true, false] {
        a_hidden_range_removed_by_undo_off_screen(laid_out);
    }
}

fn a_hidden_range_removed_by_undo_off_screen(laid_out: bool) {
    let mut rig = off_screen_rig();
    let (the, was) = undo_off_screen(&mut rig, laid_out, |doc, ferry| {
        doc.set_mark(ferry..ferry + 6, &Mark::flag(HIDDEN_MARK), true)
            .unwrap();
    });
    let ferry = at(rig.host.editor.document(), PARAGRAPH, "ferry");
    assert!(
        !rig.host.layout.hidden().hides(ferry),
        "the hidden range is gone"
    );
    let reflow = rig
        .host
        .reflow()
        .current()
        .cloned()
        .expect("the undo moves");
    let block = reflow
        .blocks
        .iter()
        .find(|b| b.index == PARAGRAPH)
        .expect("the paragraph is in the motion");
    assert_ne!(block.role, BlockRole::FadesIn, "{block:#?}");
    let (first, weight) = on_screen_y(&mut rig, the, Some(0.0)).expect("drawn on frame 0");
    assert!(
        (weight - 1.0).abs() < 1e-3,
        "at full opacity on frame 0: {weight}"
    );
    if let Some(was) = was {
        assert!(
            (first - was).abs() < 0.5,
            "frame 0 has it where it was: {first}, {was}"
        );
    }
    assert!(first < -400.0, "frame 0 has it far above the view: {first}");
    let now = at_rest_y(&mut rig, the);
    assert!((0.0..400.0).contains(&now), "it lands in view: {now}");
    let mut last = first;
    for step in 1..=10 {
        let p = step as f32 / 10.0;
        let (y, weight) = on_screen_y(&mut rig, the, Some(p)).expect("drawn");
        assert!(
            (weight - 1.0).abs() < 1e-3,
            "at full opacity at {p}: {weight}"
        );
        assert!(y >= last - 0.5, "slides down at {p}: {last} to {y}");
        last = y;
    }
    assert!((last - now).abs() < 0.5, "ends where it is: {last}, {now}");
}

#[test]
fn a_paragraph_off_screen_whose_letters_an_undo_changes_fades_in() {
    let mut rig = off_screen_rig();
    let (the, _) = undo_off_screen(&mut rig, true, |doc, ferry| {
        doc.delete(Range::new(ferry, ferry + 6)).unwrap();
    });
    let the = the - 6;
    let reflow = rig
        .host
        .reflow()
        .current()
        .cloned()
        .expect("the undo moves");
    let block = reflow
        .blocks
        .iter()
        .find(|b| b.index == PARAGRAPH)
        .expect("the paragraph is in the motion");
    assert_eq!(block.role, BlockRole::FadesIn, "{block:#?}");
    assert!(
        on_screen_y(&mut rig, the, Some(0.0)).is_none(),
        "not drawn on frame 0"
    );
}
