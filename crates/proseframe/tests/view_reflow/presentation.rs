use std::cell::Cell;
use std::rc::Rc;

use proseframe::engine::hidden::{HiddenRange, HiddenText, Placeholder};
use proseframe::engine::{Boundary, Command, NodeRef};
use proseframe::extension::layout::PlaceholderBox;
use proseframe::model::Contents;
use proseframe::view::presentation::{Gap, GapHeight, NodeLook, Presentation};
use proseframe::view::reflow::{BlockRole, Moment, PlaceholderAt};

use super::{Rig, at};
use crate::support::paragraphs;

fn wide(texts: &[&str]) -> Rig {
    Rig::on(paragraphs(texts), (500.0, 2000.0))
}

fn node(rig: &Rig, index: usize) -> NodeRef {
    NodeRef::block(rig.host.editor.document().block(index).unwrap().range.start)
}

fn collapsed(node: NodeRef) -> Presentation {
    Presentation::new().with_node(node, NodeLook::collapsed())
}

fn drawn(rig: &Rig, index: usize) -> Option<((f32, f32), f32)> {
    let block = rig.host.reflow().moment()?.block(index)?;
    Some((block.origin, block.alpha))
}

#[test]
fn a_collapse_fades_the_node_out_and_slides_what_is_below_and_an_expand_plays_it_back() {
    let mut rig = wide(&["one", "two", "three"]);
    let from = rig.host.layout.block_top(2);
    for expand in [false, true] {
        let presentation = if expand {
            Presentation::new()
        } else {
            collapsed(node(&rig, 1))
        };
        rig.host.set_presentation(presentation);
        assert!(
            rig.host.prepare().reflow.is_some(),
            "the frame carries a motion"
        );
        let motion = rig.host.reflow().current().unwrap().clone();
        let block = |i: usize| motion.blocks.iter().find(|b| b.index == i).unwrap();
        let (role, ys) = if expand {
            (BlockRole::FadesIn, (from - 30.0, from))
        } else {
            (BlockRole::FadesOut, (from, from - 30.0))
        };
        assert_eq!(block(1).role, role);
        assert_eq!(block(2).role, BlockRole::Moves);
        assert_eq!((block(2).from.1, block(2).to.1), ys);
        rig.settle();
        assert_eq!(rig.host.layout.block_top(2), ys.1);
    }
}

#[test]
fn a_collapse_taken_over_by_an_expand_or_a_scroll_goes_on_from_where_it_was_drawn() {
    let mut rig = wide(&["one", "two", "three"]);
    rig.host.set_presentation(collapsed(node(&rig, 1)));
    rig.host.prepare();
    rig.clock.advance(rig.length() / 3);
    rig.host.prepare();
    let (was, _) = drawn(&rig, 2).unwrap();
    rig.host.set_presentation(Presentation::new());
    rig.host.prepare();
    let (now, _) = drawn(&rig, 2).unwrap();
    assert!((now.1 - was.1).abs() < 0.01, "{now:?} from {was:?}");
    rig.settle();
    assert_eq!(rig.host.layout.block_top(2), 60.0);

    let texts: Vec<String> = (0..60).map(|i| format!("paragraph {i}")).collect();
    let mut rig = Rig::on(
        paragraphs(&texts.iter().map(String::as_str).collect::<Vec<_>>()),
        (500.0, 400.0),
    );
    rig.host.set_presentation(collapsed(node(&rig, 2)));
    rig.host.prepare();
    rig.clock.advance(rig.length() / 4);
    rig.host.prepare();
    let (was, _) = drawn(&rig, 5).unwrap();
    assert!(rig.host.wheel(100.0));
    rig.host.prepare();
    assert!(rig.host.reflow().is_moving(), "a scroll takes it over");
    let (now, _) = drawn(&rig, 5).unwrap();
    assert!((now.1 - was.1).abs() < 0.01, "{now:?} from {was:?}");
    let band_bottom = rig.host.frame_state().scroll_y() + 400.0 - 40.0;
    let motion = rig.host.reflow().current().unwrap().clone();
    assert!(
        motion.blocks.iter().any(|b| b.to.1 > band_bottom - 60.0),
        "blocks scrolled into view move too"
    );
    rig.settle();

    struct Hide;
    impl HiddenText for Hide {
        fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
            vec![HiddenRange::omitted(1..4)]
        }
    }
    rig.host.editor.set_hidden_text("hide", Rc::new(Hide));
    rig.host.prepare();
    rig.host.wheel(-50.0);
    assert!(
        !rig.host.reflow().is_moving(),
        "a scroll finishes a hiding motion"
    );
}

#[test]
fn a_gap_opens_as_the_blocks_after_it_slide_down_and_rides_with_them() {
    let mut rig = wide(&["one", "two", "three"]);
    let from = rig.host.layout.block_top(1);
    rig.host.set_presentation(
        Presentation::new().with_gap(Gap::new(Boundary::new(1, 0), GapHeight::Px(40.0))),
    );
    rig.host.prepare();
    let motion = rig.host.reflow().current().unwrap().clone();
    let moving = motion.blocks.iter().find(|b| b.index == 1).unwrap();
    assert_eq!(moving.role, BlockRole::Moves);
    assert_eq!((moving.from.1, moving.to.1), (from, from + 40.0));
    rig.clock.advance(rig.length() / 2);
    let gaps = rig.host.prepare().reflow.unwrap().gaps;
    let (_, gap) = gaps[0];
    assert_eq!(gap.y, 30.0, "its top stays under the block above");
    let ((_, y), _) = drawn(&rig, 1).unwrap();
    assert_eq!(gap.bottom(), y, "its bottom rides with the block below");
}

#[test]
fn a_presentation_change_taken_in_with_a_document_change_snaps() {
    let mut rig = wide(&["one", "two", "three", "four"]);
    let node1 = node(&rig, 1);
    rig.host.set_reflow(false);
    rig.host.set_presentation(
        collapsed(node1).with_gap(Gap::new(Boundary::new(3, 0), GapHeight::Node(node1))),
    );
    rig.host.prepare();
    rig.host.set_reflow(true);
    rig.host
        .editor
        .execute(Command::MoveNode {
            node: node1,
            to: Boundary::new(3, 0),
        })
        .unwrap();
    rig.host.set_presentation(Presentation::new());
    assert!(rig.host.prepare().reflow.is_none());
    assert!(!rig.host.reflow().is_moving());

    let node0 = node(&rig, 0);
    rig.host.editor.document_mut().insert(1, "x").unwrap();
    rig.host.set_presentation(collapsed(node0));
    assert!(rig.host.prepare().reflow.is_none());
}

struct Rooms {
    grow: Rc<Cell<f32>>,
    band: Rc<Cell<f32>>,
    cover: Rc<Cell<bool>>,
}

impl HiddenText for Rooms {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        let blocks: Vec<_> = doc.blocks().collect();
        let word = |block: usize, word: &str| {
            let start = at(doc, block, word);
            start..start + word.chars().count()
        };
        let mut out = vec![
            HiddenRange::folded(word(0, "XX"))
                .with_placeholder(Placeholder::inline(self.grow.get(), "x").with_key(1)),
            HiddenRange::folded(word(0, "YY"))
                .with_placeholder(Placeholder::inline(30.0, "y").with_key(2)),
            HiddenRange::folded(blocks[0].range.end..blocks[1].range.end)
                .with_placeholder(Placeholder::block(self.band.get(), "band").with_key(4)),
            HiddenRange::folded(word(2, "ZZ"))
                .with_placeholder(Placeholder::inline(30.0, "z").with_key(3)),
        ];
        if self.cover.get() {
            out.push(
                HiddenRange::folded(word(0, "bb"))
                    .with_placeholder(Placeholder::inline(30.0, "b").with_key(9)),
            );
        }
        out
    }
}

struct Room {
    rig: Rig,
    grow: Rc<Cell<f32>>,
    band: Rc<Cell<f32>>,
    cover: Rc<Cell<bool>>,
}

fn rooms() -> Room {
    let mut rig = Rig::on(
        paragraphs(&["aa XX bb YY cc", "the band", "dd ZZ ee"]),
        (400.0, 1000.0),
    );
    let (grow, band, cover) = (
        Rc::new(Cell::new(30.0)),
        Rc::new(Cell::new(40.0)),
        Rc::new(Cell::new(false)),
    );
    rig.host.editor.set_hidden_text(
        "rooms",
        Rc::new(Rooms {
            grow: grow.clone(),
            band: band.clone(),
            cover: cover.clone(),
        }),
    );
    rig.host.prepare();
    rig.settle();
    Room {
        rig,
        grow,
        band,
        cover,
    }
}

fn rest(boxes: &[PlaceholderBox], key: u64) -> PlaceholderBox {
    boxes
        .iter()
        .find(|b| b.placeholder.key == key)
        .cloned()
        .expect("on the page")
}

fn placed(moment: &Moment, key: u64) -> Vec<PlaceholderAt> {
    moment
        .placeholders()
        .into_iter()
        .filter(|p| p.key == key)
        .collect()
}

#[test]
fn rooms_ride_their_line_or_their_block_from_where_they_were_to_where_they_are() {
    type Change = fn(&Room);
    let changes: [(&str, Change, u64); 2] = [
        ("a room on the line grows", |r| r.grow.set(90.0), 2),
        ("a band above grows", |r| r.band.set(100.0), 3),
    ];
    for (what, change, key) in changes {
        let mut room = rooms();
        let before = room.rig.host.prepare().placeholders;
        change(&room);
        room.rig.host.editor.rehide();
        room.rig.host.prepare();
        let reflow = room.rig.host.reflow().current().cloned().expect(what);
        let after = room.rig.host.layout.placeholders_in(0.0..1000.0);
        let tuning = room.rig.tuning();
        for (p, page) in [(0.0, &before), (1.0, &after)] {
            let now = placed(&Moment::new(reflow.clone(), p, &tuning), key);
            assert_eq!(now.len(), 1, "{what} at {p}");
            let rect = rest(page, key).rect;
            assert!(
                (now[0].rect.x - rect.x).abs() < 0.01 && (now[0].rect.y - rect.y).abs() < 0.01,
                "{what} at {p}: {now:?} for {rect:?}"
            );
        }
        let mut glyphs = Vec::new();
        Moment::new(reflow.clone(), 0.5, &tuning).glyphs(&mut glyphs);
        assert!(
            !glyphs
                .iter()
                .any(|g| g.block == 0 && [3, 9].contains(&g.byte_index)),
            "{what}: no glyph drawn for the rooms"
        );
        let band = placed(&Moment::new(reflow, 0.5, &tuning), 4);
        assert!(
            band.len() == 1 && band[0].band,
            "{what}: the band is reported"
        );
    }
}

#[test]
fn text_covered_by_a_new_room_fades_out_where_it_was() {
    let mut room = rooms();
    room.cover.set(true);
    room.rig.host.editor.rehide();
    room.rig.host.prepare();
    let reflow = room.rig.host.reflow().current().cloned().unwrap();
    let tuning = room.rig.tuning();
    let b = |p: f32| {
        let mut glyphs = Vec::new();
        let moment = Moment::new(reflow.clone(), p, &tuning);
        moment.glyphs(&mut glyphs);
        let opacity = glyphs
            .iter()
            .find(|g| g.block == 0 && g.byte_index == 6)
            .map_or(0.0, |g| g.opacity);
        (opacity, placed(&moment, 9).len())
    };
    assert_eq!(b(0.0).0, 1.0);
    assert_eq!(b(1.0), (0.0, 1));
}

#[test]
fn a_change_asked_to_snap_snaps_and_ends_what_runs_and_the_next_one_moves_again() {
    let mut room = rooms();
    let before = room.rig.host.prepare().placeholders;
    room.grow.set(90.0);
    room.rig.host.layout.snap_next_change();
    room.rig.host.editor.rehide();
    let frame = room.rig.host.prepare();
    assert!(frame.reflow.is_none() && !room.rig.host.reflow().is_moving());
    assert!(rest(&frame.placeholders, 2).rect.x > rest(&before, 2).rect.x + 50.0);
    room.band.set(100.0);
    room.rig.host.editor.rehide();
    room.rig.host.prepare();
    assert!(room.rig.host.reflow().is_moving(), "the next one moves");
    room.grow.set(30.0);
    room.rig.host.layout.snap_next_change();
    room.rig.host.editor.rehide();
    room.rig.host.prepare();
    assert!(
        !room.rig.host.reflow().is_moving(),
        "the running motion ended too"
    );
}
