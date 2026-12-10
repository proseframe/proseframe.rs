//! What opening a long Automerge document as a handle costs when its
//! `AutoCommit` is already in memory: opened as it is
//! (`Opening::from(doc)`), against saved to bytes and opened from them
//! (`Opening::Saved`), which is what a caller holding an `AutoCommit`
//! pays without the first.
//!
//! The document is shaped like 90 minutes of transcribed speech: 13,500 invented
//! words in paragraphs of 57, each word linked to an address of its own
//! (a mark per word), written through the handle a paragraph a change and
//! then each paragraph's marks a change, as
//! a bench or a test outside Proseframe builds a document. The writing is
//! timed too, per write.
//!
//! `cargo bench -p proseframe --features automerge --bench open_in_memory`
//! (the bench profile, optimized). Each figure is the median of its rounds, in milliseconds, with the
//! fastest and slowest.

use std::time::Instant;

use automerge::ReadDoc;
use proseframe::Document;
use proseframe::document::{Automerge, EditOptions, Initial, Opening, Profile, Session};
use proseframe::engine::SurfaceConfig;
use proseframe::model::{Block, Mark, Schema, builtin};

const WORDS: usize = 13_500;
const PER_PARAGRAPH: usize = 57;
const ROUNDS: usize = 5;
const SYLLABLES: [&str; 16] = [
    "ka", "lo", "mi", "ren", "sa", "tu", "ve", "dor", "fi", "gan", "hu", "ji", "nel", "po", "ri",
    "sun",
];

fn ms(from: Instant) -> f64 {
    from.elapsed().as_secs_f64() * 1e3
}

fn median(mut values: Vec<f64>) -> String {
    values.sort_by(f64::total_cmp);
    format!(
        "{:8.2} ms ({:.2} to {:.2})",
        values[values.len() / 2],
        values[0],
        values[values.len() - 1]
    )
}

fn profile() -> Profile {
    Profile::new("bench-notes", Schema::builtin(), SurfaceConfig::rich_text())
}

fn word(n: usize) -> String {
    let mut seed = (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let count = 1 + (seed % 3) as usize;
    (0..count)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            SYLLABLES[(seed % 16) as usize]
        })
        .collect()
}

fn written(words: usize) -> (Document<Automerge>, f64, f64, usize) {
    let doc = Document::create(Automerge, profile(), Session::new("bench"), Initial::new())
        .expect("a fresh document");
    let paragraphs: Vec<Vec<String>> = (0..words)
        .map(word)
        .collect::<Vec<_>>()
        .chunks(PER_PARAGRAPH)
        .map(<[String]>::to_vec)
        .collect();
    let started = Instant::now();
    for (i, paragraph) in paragraphs.iter().enumerate() {
        doc.edit(EditOptions::maintenance("Write"), |edit| {
            let mut end = edit.read().end();
            if i > 0 {
                let id = edit.split(&end, Block::new(builtin::PARAGRAPH))?;
                end = edit.read().block(&id).expect("the new paragraph").start();
            }
            edit.insert(&end, &paragraph.join(" "))?;
            Ok::<_, proseframe::document::Error>(())
        })
        .expect("a paragraph written");
    }
    let text = ms(started);
    let started = Instant::now();
    let mut n = 0;
    for (i, paragraph) in paragraphs.iter().enumerate() {
        doc.edit(EditOptions::maintenance("Link"), |edit| {
            let mut offset = 0;
            for spoken in paragraph {
                let len = spoken.chars().count();
                let word = {
                    let read = edit.read();
                    let block = read.nth_block(i).expect("the paragraph");
                    read.range(&block.at(offset)?, &block.at(offset + len)?)?
                };
                let link = Mark::with_attr(builtin::LINK, "href", format!("w{n}"));
                edit.format(&word, &link, true)?;
                offset += len + 1;
                n += 1;
            }
            Ok::<_, proseframe::document::Error>(())
        })
        .expect("a paragraph linked");
    }
    let marks = ms(started);
    (doc, text, marks, paragraphs.len())
}

fn main() {
    println!(
        "profile: {}",
        if cfg!(debug_assertions) {
            "dev"
        } else {
            "bench"
        }
    );
    let words = std::env::args()
        .skip(1)
        .find_map(|a| a.parse().ok())
        .unwrap_or(WORDS);
    let (doc, text, marks, paragraphs) = written(words);
    let native = doc
        .with_native(automerge::AutoCommit::clone)
        .expect("an Automerge document");
    let stats = native.stats();
    let blocks = doc.read(|r| r.block_count()).expect("a read");
    let saved = native.clone().save();
    println!(
        "{words} words, {blocks} blocks, {} ops, {} changes, saved {:.1} KiB",
        stats.num_ops,
        stats.num_changes,
        saved.len() as f64 / 1024.0
    );
    println!(
        "written through the handle: the text {text:.0} ms, {:.3} ms a write; the marks {marks:.0} ms, {:.3} ms a write",
        text / paragraphs as f64,
        marks / paragraphs as f64
    );
    let mut saving = Vec::new();
    let mut loading = Vec::new();
    let mut whole = Vec::new();
    let mut in_memory = Vec::new();
    for _ in 0..ROUNDS {
        let mut copy = native.clone();
        let started = Instant::now();
        let bytes = copy.save();
        let saved_in = ms(started);
        let started = Instant::now();
        let opened = Document::open(
            Automerge,
            profile(),
            Session::new("bench"),
            Opening::Saved(&bytes),
        )
        .expect("opened from bytes");
        let loaded_in = ms(started);
        assert_eq!(opened.read(|r| r.block_count()).expect("a read"), blocks);
        saving.push(saved_in);
        loading.push(loaded_in);
        whole.push(saved_in + loaded_in);
        drop(opened);
        let copy = native.clone();
        let started = Instant::now();
        let opened = Document::open(Automerge, profile(), Session::new("bench"), copy)
            .expect("opened in memory");
        in_memory.push(ms(started));
        assert_eq!(opened.read(|r| r.block_count()).expect("a read"), blocks);
    }
    println!("save:                  {}", median(saving));
    println!("open the saved bytes:  {}", median(loading));
    println!("save and open:         {}", median(whole));
    println!("open in memory:        {}", median(in_memory));
}
