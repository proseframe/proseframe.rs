//! What a keystroke near the end of a long Automerge document costs, in a
//! document written here, one opened from saved bytes, and one that has
//! taken in a teammate's change.
//!
//! The document is 2,000 paragraphs of invented words, about 100,000
//! letters, each paragraph with a bold and an italic run. Each keystroke is
//! one `InsertText` through the editor, at the end of the last paragraph.
//!
//! `cargo bench -p proseframe --features automerge --bench saved_typing`
//! (the bench profile, optimized). Each figure is the median of its rounds,
//! in milliseconds.

use std::time::Instant;

use proseframe::engine::{Command, Editor, Platform, SurfaceConfig};
use proseframe::model::{Block, Document, Mark, Range, Schema, builtin};
use proseframe::store::automerge::AutomergeStore;

const BLOCKS: usize = 2_000;
const ROUNDS: usize = 40;
const LINE: &str = "we kept the lantern by the harbor and a bold word or an italic one";

fn written() -> Document {
    let mut doc = Document::with_store(Box::new(AutomergeStore::new()), Schema::builtin()).unwrap();
    for at in 0..BLOCKS {
        if at > 0 {
            doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
                .unwrap();
        }
        let start = doc.len();
        doc.insert(start, LINE).unwrap();
        doc.set_mark(
            Range::new(start + 7, start + 18),
            &Mark::flag(builtin::BOLD),
            true,
        )
        .unwrap();
        doc.set_mark(
            Range::new(start + 40, start + 50),
            &Mark::flag(builtin::ITALIC),
            true,
        )
        .unwrap();
    }
    doc
}

fn per_key(doc: Document) -> f64 {
    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    let end = ed.document().len();
    ed.execute(Command::MoveTo {
        pos: end,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::InsertText("s".into())).unwrap();
    let mut times: Vec<f64> = (0..ROUNDS)
        .map(|_| {
            let started = Instant::now();
            ed.execute(Command::InsertText("o".into())).unwrap();
            started.elapsed().as_secs_f64() * 1_000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[ROUNDS / 2]
}

fn main() {
    let mut here = written();
    let saved = Document::load(&here.save().unwrap()).unwrap();
    let mut received = here.fork().unwrap();
    let mut teammate = here.fork().unwrap();
    teammate.insert(3, "very ").unwrap();
    teammate
        .set_mark(Range::new(3, 7), &Mark::flag(builtin::ITALIC), true)
        .unwrap();
    received.merge(&mut teammate).unwrap();
    println!("{} letters, {ROUNDS} keystrokes at the end", here.len());
    for (opened, doc) in [
        ("written here", here),
        ("opened from saved bytes", saved),
        ("after a teammate's change", received),
    ] {
        println!("{opened}: {:.3} ms per keystroke", per_key(doc));
    }
}
