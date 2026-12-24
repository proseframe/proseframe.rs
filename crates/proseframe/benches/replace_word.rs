//! What replacing one word costs as the document grows.
//!
//! The document is N invented words in paragraphs of fifty, every word
//! carrying a mark of its own (a number, as a word matched to a recording
//! does), saved and opened again. Each replacement selects a word no
//! replacement touched before, spread through the document, and types a
//! letter over it. The same edit is made straight on the store's
//! `AutoCommit` too, so the two columns say which part of the cost is
//! Proseframe's.
//!
//! `cargo bench -p proseframe --features automerge --bench replace_word`
//! (the bench profile, optimized). Each figure is the median of its
//! replacements, in milliseconds.

use std::time::Instant;

use automerge::AutoCommit;
use automerge::marks::{ExpandMark, Mark as NativeMark};
use automerge::transaction::Transactable;
use proseframe::engine::{Command, Editor, Platform, Selection, SurfaceConfig};
use proseframe::model::{AttrKind, AttrSpec, Block, Document, Mark, MarkSpec, Schema, builtin};
use proseframe::store::automerge::{AutomergeStore, Inspection};

const WORDS: [usize; 3] = [1_000, 10_000, 20_000];
const ROUNDS: usize = 200;
const PER_PARAGRAPH: usize = 50;
const WORD: usize = 6;

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    let number = AttrSpec::new("n", AttrKind::Str);
    schema
        .add_mark(MarkSpec::with_attr("place", number))
        .unwrap();
    schema
}

fn written(mut doc: Document, words: usize) -> Document {
    for paragraph in 0..words / PER_PARAGRAPH {
        if paragraph > 0 {
            doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
                .unwrap();
        }
        doc.insert(doc.len(), &"round ".repeat(PER_PARAGRAPH))
            .unwrap();
    }
    for word in 0..words {
        let start = place(word);
        let mark = Mark::with_attr("place", "n", word.to_string());
        doc.set_mark(start..start + WORD - 1, &mark, true).unwrap();
    }
    doc
}

fn place(word: usize) -> usize {
    1 + word * WORD + word / PER_PARAGRAPH
}

fn replaced(words: usize) -> impl Iterator<Item = usize> {
    (0..ROUNDS).map(move |round| place((round * 7_919 + 3) % words))
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn through_the_editor(doc: Document, words: usize) -> f64 {
    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    let times = replaced(words)
        .map(|from| {
            ed.set_selection(Selection::new(from, from + WORD - 1))
                .unwrap();
            let started = Instant::now();
            ed.execute(Command::InsertText("sound".into())).unwrap();
            started.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    median(times)
}

fn on_the_store_alone(mut doc: AutoCommit, words: usize) -> f64 {
    let text = AutomergeStore::from_autocommit(doc.clone());
    let text = Inspection::new(text.as_autocommit())
        .unwrap()
        .content()
        .clone();
    let times = replaced(words)
        .map(|from| {
            doc.commit();
            let started = Instant::now();
            doc.splice_text(&text, from, WORD as isize - 1, "sound")
                .unwrap();
            let mark = NativeMark::new("place".into(), "0", from, from + WORD - 1);
            doc.mark(&text, mark, ExpandMark::None).unwrap();
            doc.commit();
            started.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    median(times)
}

fn main() {
    println!(" words    in memory   Automerge   Automerge alone   (ms a replacement)");
    for words in WORDS {
        let doc = Document::with_store(Box::new(AutomergeStore::new()), schema()).unwrap();
        let bytes = written(doc, words).save().unwrap();
        let store = AutomergeStore::load(&bytes).unwrap();
        let native = store.as_autocommit().clone();
        let opened = Document::with_store(Box::new(store), schema()).unwrap();
        let in_memory = written(Document::in_memory_with_schema(schema()), words);
        println!(
            "{words:>6}   {:>10.3}   {:>9.3}   {:>15.3}",
            through_the_editor(in_memory, words),
            through_the_editor(opened, words),
            on_the_store_alone(native, words),
        );
    }
}
