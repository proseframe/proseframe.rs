mod edits;
mod hiding;
mod presentation;

use std::cell::Cell;
use std::rc::Rc;

use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::extension::glyphs::row_glyphs_at;
use proseframe::model::{Contents, Document};
use proseframe::view::clock::ManualClock;
use proseframe::view::reflow::{
    BlockRole, Curve, Moment, Order, PieceKind, Reflow, ReflowTuning, Spring,
};
use proseframe::view::test_host::TestHost;

use crate::support::paragraphs;

const WIDTH: f32 = 300.0;
const CHAR: f32 = 10.0;
const LINE: f32 = 20.0;

fn start(doc: &Contents, index: usize) -> usize {
    doc.block(index).unwrap().range.start + 1
}

fn find(doc: &Contents, word: &str) -> std::ops::Range<usize> {
    (0..doc.block_count())
        .find_map(|i| at_in(doc, i, word))
        .unwrap_or_else(|| panic!("{word:?} is not in the document"))
}

fn at_in(doc: &Contents, index: usize, word: &str) -> Option<std::ops::Range<usize>> {
    let text = doc.block_text(index)?;
    let byte = text
        .match_indices(word)
        .map(|(b, _)| b)
        .find(|&b| b == 0 || !text[..b].ends_with(|c: char| c.is_alphanumeric()))?;
    let at = start(doc, index) + text[..byte].chars().count();
    Some(at..at + word.chars().count())
}

fn at(doc: &Contents, index: usize, word: &str) -> usize {
    at_in(doc, index, word)
        .unwrap_or_else(|| panic!("{word:?} is not in block {index}"))
        .start
}

type Ranges = Box<dyn Fn(&Contents) -> Vec<HiddenRange>>;

struct Switch {
    on: Rc<Cell<bool>>,
    ranges: Ranges,
}

impl HiddenText for Switch {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        if self.on.get() {
            (self.ranges)(doc)
        } else {
            Vec::new()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Glyph {
    ch: char,
    x: f32,
    y: f32,
    alpha: f32,
}

fn char_at(text: &str, byte: usize) -> char {
    text.get(byte..)
        .and_then(|t| t.chars().next())
        .unwrap_or('?')
}

fn sorted(mut glyphs: Vec<Glyph>) -> Vec<Glyph> {
    glyphs.sort_by(|a, b| {
        a.y.total_cmp(&b.y)
            .then(a.x.total_cmp(&b.x))
            .then(a.ch.cmp(&b.ch))
    });
    glyphs
}

struct Page {
    texts: Vec<String>,
    glyphs: Vec<Glyph>,
}

struct Rig {
    host: TestHost,
    clock: ManualClock,
}

impl Rig {
    fn new(texts: &[&str]) -> Rig {
        Rig::on(paragraphs(texts), (WIDTH, 2000.0))
    }

    fn on(doc: Document, size: (f32, f32)) -> Rig {
        let mut host = TestHost::new(doc);
        host.size = size;
        let clock = ManualClock::new(0);
        host.set_clock(clock.clone());
        host.set_reduced_motion(false);
        host.set_reflow(true);
        host.prepare();
        Rig { host, clock }
    }

    fn switch(
        &mut self,
        name: &str,
        ranges: impl Fn(&Contents) -> Vec<HiddenRange> + 'static,
    ) -> Rc<Cell<bool>> {
        let on = Rc::new(Cell::new(false));
        self.host.editor.set_hidden_text(
            name,
            Rc::new(Switch {
                on: on.clone(),
                ranges: Box::new(ranges),
            }),
        );
        self.host.prepare();
        on
    }

    fn flip(&mut self, switch: &Rc<Cell<bool>>, on: bool) -> Option<Rc<Reflow>> {
        switch.set(on);
        self.host.editor.rehide();
        self.host.prepare();
        self.host.reflow().current().cloned()
    }

    fn flip_without_motion(&mut self, switch: &Rc<Cell<bool>>, on: bool) {
        self.host.set_reflow(false);
        self.flip(switch, on);
        self.host.set_reflow(true);
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Document)) -> Option<Rc<Reflow>> {
        self.host.animate_next_edit();
        edit(self.host.editor.document_mut());
        self.host.prepare();
        self.host.reflow().current().cloned()
    }

    fn settle(&mut self) {
        self.host.prepare();
        self.clock.advance(60_000);
        self.host.prepare();
        assert!(!self.host.reflow().is_moving(), "the motion settles");
    }

    fn tuning(&self) -> ReflowTuning {
        self.host.reflow().tuning().clone()
    }

    fn length(&self) -> u64 {
        self.host.reflow().length().unwrap().as_millis() as u64 + 1
    }

    fn texts(&self) -> Vec<String> {
        let doc = self.host.editor.document();
        (0..doc.block_count())
            .map(|i| doc.block_text(i).unwrap())
            .collect()
    }

    fn page(&mut self) -> Page {
        let mut glyphs = Vec::new();
        for (_, place, block) in self.host.layout.laid_out_places_in(-1000.0..5000.0) {
            for row in 0..block.rows() {
                for g in row_glyphs_at(&block, place.x, place.y, row) {
                    glyphs.push(Glyph {
                        ch: char_at(&block.text, g.byte_index),
                        x: g.x,
                        y: g.y,
                        alpha: 1.0,
                    });
                }
            }
        }
        Page {
            texts: self.texts(),
            glyphs: sorted(glyphs),
        }
    }

    fn moment_now(&self, before: &Page) -> Vec<Glyph> {
        let texts = self.texts();
        drawn(self.host.reflow().moment().unwrap(), &before.texts, &texts)
    }

    #[track_caller]
    fn assert_ends(&mut self, reflow: &Rc<Reflow>, before: &Page, what: &str) {
        let after = self.page();
        assert_ends(reflow, &self.tuning(), before, &after, what);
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
            PieceKind::Delete | PieceKind::FoldOut | PieceKind::Hide => reflow
                .glyph_before(d.source)
                .map_or('?', |(block, byte)| char_at(&before[block], byte)),
            _ => after.get(d.block).map_or('?', |t| char_at(t, d.byte_index)),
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
fn assert_same_glyphs(drawn: &[Glyph], expected: &[Glyph], alpha: bool, what: &str) {
    let text = |g: &[Glyph]| g.iter().map(|g| g.ch).collect::<String>();
    assert_eq!(
        drawn.len(),
        expected.len(),
        "{what}\ndrawn:    {:?}\nexpected: {:?}",
        text(drawn),
        text(expected),
    );
    for (d, e) in drawn.iter().zip(expected) {
        assert!(
            d.ch == e.ch
                && (d.x - e.x).abs() < 0.01
                && (d.y - e.y).abs() < 0.01
                && (!alpha || (d.alpha - e.alpha).abs() < 1e-3),
            "{what}: drew {d:?} where {e:?} is"
        );
    }
}

fn curves() -> Vec<Curve> {
    let mut out = Curve::NAMED.to_vec();
    out.push(Curve::Bezier(0.3, -0.4, 0.2, 1.4));
    out.push(Curve::Spring(Spring::new(300.0, 12.0, 1.0)));
    out
}

#[track_caller]
fn assert_ends(
    reflow: &Rc<Reflow>,
    tuning: &ReflowTuning,
    before: &Page,
    after: &Page,
    what: &str,
) {
    for curve in curves() {
        for order in Order::ALL {
            let mut t = tuning.clone();
            t.movement = curve.clone();
            t.fade = curve.clone();
            t.words.order = order;
            t.blocks.order = order;
            for (p, page) in [(0.0, before), (1.0, after)] {
                let what = format!("{what} under {curve:?}, {order:?}, at {p}");
                let picture = drawn(
                    &Moment::new(reflow.clone(), p, &t),
                    &before.texts,
                    &after.texts,
                );
                assert!(
                    picture.iter().all(|g| g.alpha > 0.999 || g.alpha <= 0.0),
                    "{what}: a glyph half faded"
                );
                assert_same_glyphs(&opaque(&picture), &page.glyphs, false, &what);
            }
        }
    }
}
