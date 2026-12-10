//! What a typed key costs in one long paragraph whose every word is shown
//! in place of its stored letters, by a provider that tidies each word.
//!
//! The document is one paragraph of N invented words, every other word
//! bold. A drawn-text provider ([`DrawByBlock`]) shows each word with its
//! first letter in capitals ([`DrawnRun::in_place_of`]). Each key is one
//! `InsertText` at the end of the paragraph, then a read of what is drawn.
//!
//! `cargo bench -p proseframe --bench shown_runs` (the bench profile,
//! optimized). Each figure is the median of its keys, in milliseconds,
//! with the fastest and slowest beside it.

use std::time::Instant;

use proseframe::Document;
use proseframe::document::testing::Chosen;
use proseframe::document::{EditOptions, Feature, Initial, Kit, Session};
use proseframe::engine::drawn::{DrawByBlock, DrawnBlocks, DrawnRun};
use proseframe::engine::{Command, Selection};
use proseframe::model::{Contents, Fragment, Range};

const WORDS: [usize; 3] = [500, 2_000, 13_500];
const KEYS: usize = 40;
const VOCABULARY: [&str; 12] = [
    "we", "kept", "the", "lantern", "by", "harbor", "and", "walked", "long", "road", "home", "so",
];

struct Tidied;

impl DrawnBlocks for Tidied {
    fn runs(&self, doc: &Contents, block: usize) -> Vec<DrawnRun> {
        let Some(info) = doc.block(block) else {
            return Vec::new();
        };
        let start = info.text_range().start;
        let text = doc.block_text(block).unwrap_or_default();
        let mut runs = Vec::new();
        let mut at = start;
        for word in text.split(' ') {
            let letters = word.chars().count();
            if letters > 0 {
                let mut chars = word.chars();
                let shown: String = chars
                    .next()
                    .into_iter()
                    .flat_map(char::to_uppercase)
                    .chain(chars)
                    .collect();
                runs.push(DrawnRun::in_place_of(Range::new(at, at + letters), shown));
            }
            at += letters + 1;
        }
        runs
    }
}

fn paragraph(words: usize) -> Fragment {
    Fragment::build(|f| {
        let p = f.paragraph();
        for i in 0..words {
            let word = VOCABULARY[i % VOCABULARY.len()];
            if i % 2 == 1 {
                p.bold(word);
            } else {
                p.text(word);
            }
            if i + 1 < words {
                p.text(" ");
            }
        }
    })
}

fn per_key(words: usize) -> (f64, f64, f64) {
    let profile = Kit::rich_text()
        .with(Feature::new("tidied").drawn(DrawByBlock::new(Tidied)))
        .unwrap()
        .profile("notes");
    let doc = Document::create(
        Chosen,
        profile,
        Session::new("p-1"),
        Initial::new().content(paragraph(words)),
    )
    .unwrap();
    let end = doc.read(|r| Contents::len(&r)).unwrap() - 1;
    doc.edit(EditOptions::maintenance("Caret"), |w| {
        w.select(Selection::caret(end))
    })
    .unwrap();
    doc.execute(Command::InsertText(" s".into())).unwrap();
    doc.read(|r| r.drawn()).unwrap();
    let mut times: Vec<f64> = (0..KEYS)
        .map(|_| {
            let started = Instant::now();
            doc.execute(Command::InsertText("o".into())).unwrap();
            doc.read(|r| r.drawn()).unwrap();
            started.elapsed().as_secs_f64() * 1_000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    (times[0], times[KEYS / 2], times[KEYS - 1])
}

fn main() {
    println!("one paragraph, every word shown in place, {KEYS} keys at its end");
    for words in WORDS {
        let (fastest, median, slowest) = per_key(words);
        println!(
            "{words} words: {median:.3} ms per key (fastest {fastest:.3}, slowest {slowest:.3})"
        );
    }
}
