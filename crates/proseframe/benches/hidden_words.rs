//! What a typed key costs while some of a document's words are hidden.
//!
//! The document is N invented words in paragraphs of twenty, every tenth
//! word marked and hidden by a [`HideMarks`]. Each key types one letter
//! into the first paragraph, then lays out the frame after it; beside it,
//! the same with nothing hidden.
//!
//! `cargo bench -p proseframe --bench hidden_words` (the bench profile,
//! optimized). Each figure is the median of its keys, in microseconds.

use std::rc::Rc;
use std::time::Instant;

use proseframe::engine::hidden::{HiddenKind, HideMarks};
use proseframe::model::{Block, Document, Mark, builtin, testing};
use proseframe::view::test_host::TestHost;

const WORDS: [usize; 3] = [2_000, 20_000, 200_000];
const KEYS: usize = 400;

fn document(words: usize) -> Document {
    let mut doc = testing::fresh();
    for paragraph in 0..words / 20 {
        if paragraph > 0 {
            doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
                .unwrap();
        }
        let start = doc.len();
        doc.insert(start, "lantern ".repeat(20).trim_end()).unwrap();
        for word in [4, 14] {
            let at = start + word * 8;
            doc.set_mark(at..at + 7, &Mark::flag(builtin::BOLD), true)
                .unwrap();
        }
    }
    testing::without_history(&mut doc)
}

fn per_key(words: usize, hide: Option<HideMarks>) -> f64 {
    let mut host = TestHost::new(document(words));
    if let Some(hide) = hide {
        host.editor.set_hidden_text("words", Rc::new(hide));
    }
    host.prepare();
    host.select(4, 4);
    let mut times: Vec<f64> = (0..KEYS)
        .map(|_| {
            let started = Instant::now();
            host.type_text("x");
            host.prepare();
            started.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[KEYS / 2]
}

fn main() {
    println!("  words   nothing hidden   by a predicate   by name   (µs a key)");
    for words in WORDS {
        let bold = |marks: &std::collections::BTreeSet<Mark>| {
            marks.iter().any(|mark| mark.name == builtin::BOLD)
        };
        println!(
            "{words:>7}   {:>14.1}   {:>14.1}   {:>7.1}",
            per_key(words, None),
            per_key(words, Some(HideMarks::new(HiddenKind::Omitted, bold))),
            per_key(
                words,
                Some(HideMarks::named(HiddenKind::Omitted, [builtin::BOLD]))
            ),
        );
    }
}
