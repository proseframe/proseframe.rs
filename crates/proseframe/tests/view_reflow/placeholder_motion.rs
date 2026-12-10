use std::cell::Cell;
use std::rc::Rc;

use proseframe::engine::hidden::{HiddenRange, HiddenText, Placeholder};
use proseframe::extension::layout::PlaceholderBox;
use proseframe::model::{BlockType, Contents, Document, testing};
use proseframe::view::clock::ManualClock;
use proseframe::view::reflow::{Moment, PlaceholderAt, Reflow};
use proseframe::view::test_host::TestHost;

const WIDTH: f32 = 400.0;

struct Rooms {
    grow: Rc<Cell<f32>>,
    band: Rc<Cell<f32>>,
}

fn word(doc: &Document, block: usize, word: &str) -> std::ops::Range<usize> {
    let b = doc.block(block).unwrap();
    let text = doc.block_text(block).unwrap();
    let at = b.range.start + 1 + text[..text.find(word).unwrap()].chars().count();
    at..at + word.chars().count()
}

impl HiddenText for Rooms {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        let blocks: Vec<_> = doc.blocks().collect();
        vec![
            HiddenRange::folded(word(doc, 0, "XX"))
                .with_placeholder(Placeholder::inline(self.grow.get(), "x").with_key(1)),
            HiddenRange::folded(word(doc, 0, "YY"))
                .with_placeholder(Placeholder::inline(30.0, "y").with_key(2)),
            HiddenRange::folded(blocks[0].range.end..blocks[1].range.end)
                .with_placeholder(Placeholder::block(self.band.get(), "band").with_key(4)),
            HiddenRange::folded(word(doc, 2, "ZZ"))
                .with_placeholder(Placeholder::inline(30.0, "z").with_key(3)),
        ]
    }
}

struct Rig {
    host: TestHost,
    clock: ManualClock,
    grow: Rc<Cell<f32>>,
    band: Rc<Cell<f32>>,
}

fn rig() -> Rig {
    let mut doc = testing::fresh();
    for (i, text) in ["aa XX bb YY cc", "the band", "dd ZZ ee"]
        .iter()
        .enumerate()
    {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        doc.insert(doc.len(), text).unwrap();
    }
    doc.take_changes();
    let mut host = TestHost::new(doc);
    host.size = (WIDTH, 1000.0);
    let clock = ManualClock::new(0);
    host.set_clock(clock.clone());
    host.set_reduced_motion(false);
    let grow = Rc::new(Cell::new(30.0));
    let band = Rc::new(Cell::new(40.0));
    host.editor.set_hidden_text(
        "rooms",
        Rc::new(Rooms {
            grow: grow.clone(),
            band: band.clone(),
        }),
    );
    host.set_reflow(true);
    host.prepare();
    clock.advance(5_000);
    host.prepare();
    assert!(!host.reflow().is_moving(), "nothing moves before a change");
    Rig {
        host,
        clock,
        grow,
        band,
    }
}

impl Rig {
    fn boxes(&mut self) -> Vec<PlaceholderBox> {
        self.host.prepare().placeholders
    }

    fn change(&mut self) -> Rc<Reflow> {
        self.host.editor.rehide();
        self.host.prepare();
        self.host
            .reflow()
            .current()
            .cloned()
            .expect("a motion runs")
    }
}

fn rest(boxes: &[PlaceholderBox], key: u64) -> PlaceholderBox {
    boxes
        .iter()
        .find(|b| b.placeholder.key == key)
        .cloned()
        .expect("on the page")
}

fn at(moment: &Moment, key: u64) -> Vec<PlaceholderAt> {
    moment
        .placeholders()
        .into_iter()
        .filter(|p| p.key == key)
        .collect()
}

#[test]
fn room_on_a_line_rides_its_piece_from_where_it_was_to_where_it_is() {
    let mut rig = rig();
    let before = rig.boxes();
    rig.grow.set(90.0);
    let reflow = rig.change();
    let tuning = rig.host.reflow().tuning().clone();
    let after = rig.host.layout.placeholders_in(0.0..1000.0);
    let (y0, y1) = (rest(&before, 2).rect, rest(&after, 2).rect);
    assert!(
        y1.x > y0.x + 50.0,
        "the room after the grown one moved right"
    );
    let moment = |p: f32| Moment::new(reflow.clone(), p, &tuning);
    let start = at(&moment(0.0), 2);
    let end = at(&moment(1.0), 2);
    let mid = at(&moment(0.5), 2);
    assert_eq!(start.len(), 1, "{start:?}");
    assert!((start[0].rect.x - y0.x).abs() < 0.01, "{start:?} vs {y0:?}");
    assert!((end[0].rect.x - y1.x).abs() < 0.01, "{end:?} vs {y1:?}");
    assert!(mid[0].rect.x > y0.x && mid[0].rect.x < y1.x, "{mid:?}");
    assert!((mid[0].rect.y - y1.y).abs() < 0.01 && mid[0].opacity == 1.0);
    let bb = |m: &Moment| {
        let range = rig.host.editor.document().block(0).unwrap().range.start + 7;
        m.range(range..range + 2)[0].rect.x
    };
    let (m0, m5) = (moment(0.0), moment(0.5));
    assert!(
        ((at(&m5, 2)[0].rect.x - at(&m0, 2)[0].rect.x) - (bb(&m5) - bb(&m0))).abs() < 0.01,
        "the room and its neighbor move together"
    );
    assert!((at(&moment(0.5), 1)[0].rect.x - rest(&before, 1).rect.x).abs() < 0.01);
    let mut glyphs = Vec::new();
    moment(0.5).glyphs(&mut glyphs);
    let x_byte = 3;
    assert!(
        !glyphs
            .iter()
            .any(|g| g.block == 0 && (g.byte_index == x_byte || g.byte_index == 9)),
        "no glyph drawn for the rooms"
    );
}

#[test]
fn room_below_a_growing_band_rides_its_block_and_the_band_is_reported() {
    let mut rig = rig();
    let before = rig.boxes();
    rig.band.set(100.0);
    let reflow = rig.change();
    let tuning = rig.host.reflow().tuning().clone();
    let after = rig.host.layout.placeholders_in(0.0..1000.0);
    let (z0, z1) = (rest(&before, 3).rect, rest(&after, 3).rect);
    assert!((z1.y - z0.y - 60.0).abs() < 0.01, "{z0:?} -> {z1:?}");
    let moment = |p: f32| Moment::new(reflow.clone(), p, &tuning);
    let start = at(&moment(0.0), 3);
    let mid = at(&moment(0.5), 3);
    let end = at(&moment(1.0), 3);
    assert!((start[0].rect.y - z0.y).abs() < 0.01, "{start:?} {z0:?}");
    assert!((end[0].rect.y - z1.y).abs() < 0.01, "{end:?}");
    assert!(mid[0].rect.y > z0.y && mid[0].rect.y < z1.y, "{mid:?}");
    assert!((mid[0].rect.x - z1.x).abs() < 0.01, "on its line");
    let band = at(&moment(0.5), 4);
    assert_eq!(band.len(), 1);
    assert!(band[0].band);
    let b1 = rest(&after, 4).rect;
    assert!((band[0].rect.y - b1.y).abs() < 0.01 && (band[0].rect.height - b1.height).abs() < 0.01);
    rig.clock.advance(5_000);
    rig.host.prepare();
    assert!(!rig.host.reflow().is_moving());
}

struct Cover(Rc<Cell<bool>>);

impl HiddenText for Cover {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        if !self.0.get() {
            return Vec::new();
        }
        vec![
            HiddenRange::folded(word(doc, 0, "bb"))
                .with_placeholder(Placeholder::inline(30.0, "b").with_key(9)),
        ]
    }
}

#[test]
fn text_covered_by_new_room_fades_out_where_it_was() {
    let mut rig = rig();
    let on = Rc::new(Cell::new(false));
    rig.host
        .editor
        .set_hidden_text("cover", Rc::new(Cover(on.clone())));
    rig.host.prepare();
    rig.clock.advance(5_000);
    rig.host.prepare();
    on.set(true);
    let reflow = rig.change();
    let tuning = rig.host.reflow().tuning().clone();
    let mut glyphs = Vec::new();
    Moment::new(reflow.clone(), 0.0, &tuning).glyphs(&mut glyphs);
    let first_b = |glyphs: &[proseframe::view::reflow::GlyphDraw]| {
        glyphs
            .iter()
            .find(|g| g.block == 0 && g.byte_index == 6)
            .map(|g| g.opacity)
    };
    assert_eq!(first_b(&glyphs), Some(1.0));
    let mid = Moment::new(reflow.clone(), 0.5, &tuning);
    assert_eq!(at(&mid, 9).len(), 1);
    mid.glyphs(&mut glyphs);
    let opacity = first_b(&glyphs);
    assert!(opacity.is_none_or(|o| o < 1.0), "{opacity:?}");
}

#[test]
fn a_change_asked_to_snap_snaps_and_the_next_one_moves_again() {
    let mut rig = rig();
    let before = rig.boxes();
    rig.grow.set(90.0);
    rig.host.layout.snap_next_change();
    rig.host.editor.rehide();
    let frame = rig.host.prepare();
    assert!(!rig.host.reflow().is_moving(), "asked to snap");
    assert!(frame.reflow.is_none(), "the frame draws the page at rest");
    let after = rest(&frame.placeholders, 2).rect;
    assert!(
        after.x > rest(&before, 2).rect.x + 50.0,
        "already where it goes"
    );
    rig.band.set(100.0);
    let _ = rig.change();
    assert!(rig.host.reflow().is_moving());
    rig.grow.set(30.0);
    rig.host.layout.snap_next_change();
    rig.host.editor.rehide();
    rig.host.prepare();
    assert!(
        !rig.host.reflow().is_moving(),
        "the running motion ended too"
    );
}
