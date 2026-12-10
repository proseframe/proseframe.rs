//! What a change to a side object every paragraph's drawn text reads
//! costs before the next frame, and what is left to ask after it.
//!
//! The document is 500 paragraphs of invented words. A drawn-text
//! provider ([`DrawByBlock`]) reads the side object `setting` and does
//! about half a millisecond of work a paragraph, the cost of a long
//! provider's own rules. The view is 800 pixels tall with 400 pixels laid
//! out ahead on each side, as the GPUI view has it. One edit writes the
//! object; then the view draws its frames until it asks for no more.
//!
//! `cargo bench -p proseframe --bench side_object_write` (the bench
//! profile, optimized). Times in milliseconds; each line is one run.

use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;
use std::time::Instant;

use proseframe::Document;
use proseframe::adapter::front_end::Mount;
use proseframe::document::testing::Chosen;
use proseframe::document::{EditOptions, Feature, Initial, Kit, Session};
use proseframe::engine::drawn::{DrawByBlock, DrawnBlocks, DrawnRun};
use proseframe::model::{self, Fragment};
use proseframe::view::{MonoShaper, Typography};

const PARAGRAPHS: usize = 500;
const SETTING: &str = "setting";
const WORK: u64 = 400_000;
const LINE: &str = "we kept the lantern by the harbor and walked the long road home";

struct Costly {
    asked: Rc<Cell<usize>>,
}

impl DrawnBlocks for Costly {
    fn runs(&self, doc: &model::Contents, block: usize) -> Vec<DrawnRun> {
        self.asked.set(self.asked.get() + 1);
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for round in 0..WORK {
            hash = (hash ^ round).wrapping_mul(0x0100_0000_01b3);
        }
        black_box(hash);
        let setting = doc
            .object_get(&[SETTING, "on"])
            .and_then(|value| value.as_int())
            .unwrap_or(0);
        doc.block(block)
            .filter(|_| setting > 0)
            .map(|info| vec![DrawnRun::new(info.text_range().end, " ·")])
            .unwrap_or_default()
    }
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1_000.0
}

fn main() {
    let asked = Rc::new(Cell::new(0));
    let provider = DrawByBlock::new(Costly {
        asked: asked.clone(),
    })
    .reading_objects([SETTING]);
    let profile = Kit::rich_text()
        .with(Feature::new("costly").drawn(provider))
        .unwrap()
        .profile("notes");
    let content = Fragment::build(|f| {
        for i in 0..PARAGRAPHS {
            f.paragraph().text(&format!("{LINE} {i}"));
        }
    });
    let doc = Document::create(
        Chosen,
        profile,
        Session::new("p-1"),
        Initial::new().content(content),
    )
    .unwrap();
    doc.edit(EditOptions::maintenance("Start"), |w| {
        w.object(SETTING).create()
    })
    .unwrap();
    let mount = Mount::new(&doc);
    let (mut layout, mut core) = mount.open(Typography::with_family("Mono", None)).unwrap();
    core.frame_state_mut().set_overscan(400.0);
    let shaper = MonoShaper { advance: 8.0 };
    let mut frame = || {
        mount
            .bind(&mut core, &mut layout, |bound| {
                bound.prepare(&shaper, (720.0, 800.0)).effects.animate()
            })
            .unwrap()
    };
    while frame() {}
    println!("{PARAGRAPHS} paragraphs, about half a millisecond each to ask");
    for on in [1_i64, 0, 1] {
        asked.set(0);
        let started = Instant::now();
        doc.edit(EditOptions::maintenance("Switch"), |w| {
            w.object(SETTING).put(&["on"], on)
        })
        .unwrap();
        let write = ms(started);
        let by_write = asked.replace(0);
        let started = Instant::now();
        let mut more = frame();
        let first = ms(started);
        let by_frame = asked.replace(0);
        let started = Instant::now();
        let mut times: Vec<f64> = Vec::new();
        while more {
            let one = Instant::now();
            more = frame();
            times.push(ms(one));
        }
        let rest = ms(started);
        times.sort_by(f64::total_cmp);
        let frames = times.len();
        let median = times.get(frames / 2).copied().unwrap_or(0.0);
        let slowest = times.last().copied().unwrap_or(0.0);
        let after = asked.replace(0);
        let started = Instant::now();
        doc.read(|r| r.drawn()).unwrap();
        let whole = ms(started);
        println!(
            "on {on}: the write {write:.1} ({by_write} asked), first frame {first:.1} ({by_frame} asked); \
             then {frames} frames, {rest:.1} in all, \
             a frame {median:.1}, the slowest {slowest:.1} ({after} asked); \
             a whole-document read after {whole:.1} ({} asked)",
            asked.get()
        );
    }
}
