//! What a key that adds a row to the first block costs as the document
//! below it grows, beside a key that adds none.
//!
//! The document is N short paragraphs of invented words in a 640 px
//! column. Each key types one letter into the first, then lays out the
//! frame after it.
//!
//! `cargo bench -p proseframe --bench row_change` (the bench profile,
//! optimized). Each figure is the median of its keys, in microseconds.

use std::time::Instant;

use proseframe::model::{Block, Document, builtin, testing};
use proseframe::view::test_host::TestHost;

const BLOCKS: [usize; 4] = [100, 1_500, 15_000, 60_000];
const KEYS: usize = 3_000;

fn document(blocks: usize) -> Document {
    let mut doc = testing::fresh();
    for i in 0..blocks {
        if i > 0 {
            doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
                .unwrap();
        }
        let end = doc.len();
        doc.insert(end, "the lantern by the harbor").unwrap();
    }
    testing::without_history(&mut doc)
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn main() {
    println!("blocks   a key adding a row   a key adding none   (µs)");
    for blocks in BLOCKS {
        let mut host = TestHost::new(document(blocks));
        host.size = (640.0 + 2.0 * TestHost::typography().padding, 900.0);
        host.prepare();
        host.select(4, 4);
        let (mut added, mut kept) = (Vec::new(), Vec::new());
        for key in 0..KEYS {
            let before = host.layout.block_height(0);
            let started = Instant::now();
            host.type_text(if key % 7 == 6 { " " } else { "x" });
            host.prepare();
            let took = started.elapsed().as_secs_f64() * 1e6;
            if host.layout.block_height(0) == before {
                kept.push(took);
            } else {
                added.push(took);
            }
            if key % 640 == 639 {
                host.select(4, 4 + 600);
                host.type_text("x");
                host.prepare();
            }
        }
        println!(
            "{blocks:>6}   {:>18.1}   {:>17.1}",
            median(added),
            median(kept)
        );
    }
}
