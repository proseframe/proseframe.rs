//! What one small change from a teammate costs to take into a long
//! Automerge document loaded from saved bytes, in plain `automerge` 0.12 and
//! through Proseframe's `AutomergeStore`.
//!
//! The documents are built here, shaped like a long annotated document:
//! one long `content` text with many marks, and an `objects` map holding a
//! small `side` map. Each size is varied on its own: text length, mark
//! count, the side object's size and history length. Each change is one
//! mark, one inserted letter or one map put, from an actor that sorts
//! first among the document's actors, one that sorts last, or one the
//! document already holds.
//!
//! `cargo bench -p proseframe --features automerge --bench automerge_apply`
//! (the bench profile, optimized). Set `AUTOMERGE_APPLY_SAVED` and
//! `AUTOMERGE_APPLY_CHANGE` to the paths of a saved document and a change
//! to it to measure those bytes too; `AUTOMERGE_APPLY_SIDE` names their
//! side map under `objects` (default `side`). Each figure is the median of its
//! rounds, in milliseconds, with the fastest and slowest.

use std::time::Instant;

use automerge::marks::{ExpandMark, Mark};
use automerge::transaction::Transactable;
use automerge::{
    ActorId, AutoCommit, Change, LoadOptions, ObjId, ObjType, OnPartialLoad, ROOT, ReadDoc,
    TextEncoding, Value,
};
use proseframe::adapter::store::ReplicatedStore;
use proseframe::adapter::store::Store;
use proseframe::store::automerge::AutomergeStore;

const ROUNDS: usize = 7;
const WRITER: [u8; 16] = [0x40; 16];
const MARKER: [u8; 16] = [0x80; 16];
const SIDE: [u8; 16] = [0xc0; 16];
const FIRST: [u8; 16] = [0x01; 16];
const LAST: [u8; 16] = [0xfe; 16];
const KNOWN: [u8; 16] = [0xa0; 16];

fn ms(from: Instant) -> f64 {
    from.elapsed().as_secs_f64() * 1e3
}

fn median(round: impl Fn() -> f64) -> String {
    let mut values: Vec<f64> = (0..ROUNDS).map(|_| round()).collect();
    values.sort_by(f64::total_cmp);
    format!(
        "{:7.2} ms ({:.2} to {:.2})",
        values[ROUNDS / 2],
        values[0],
        values[ROUNDS - 1]
    )
}

fn load(bytes: &[u8]) -> AutoCommit {
    AutoCommit::load_with_options(
        bytes,
        LoadOptions::new().text_encoding(TextEncoding::UnicodeCodePoint),
    )
    .unwrap()
}

fn object(doc: &AutoCommit, at: &ObjId, key: &str) -> Option<ObjId> {
    match doc.get(at, key).unwrap() {
        Some((Value::Object(_), id)) => Some(id),
        _ => None,
    }
}

fn side_object(doc: &AutoCommit) -> Option<ObjId> {
    let key = std::env::var("AUTOMERGE_APPLY_SIDE").unwrap_or_else(|_| "side".to_owned());
    object(doc, &ROOT, "objects").and_then(|objects| object(doc, &objects, &key))
}

#[derive(Clone, Copy)]
enum Edit {
    Mark,
    Letter,
    Put,
}

#[derive(Clone, Copy)]
enum Sender {
    First,
    Last,
    Known,
}

fn edit(doc: &mut AutoCommit, what: Edit, salt: usize) {
    let text = object(doc, &ROOT, "content").expect("a content text");
    let middle = doc.length(&text) / 2 + salt * 7;
    match what {
        Edit::Mark => doc
            .mark(
                &text,
                Mark::new("hide".into(), "hidden", middle, middle + 5),
                ExpandMark::None,
            )
            .unwrap(),
        Edit::Letter => doc.splice_text(&text, middle, 0, "o").unwrap(),
        Edit::Put => {
            let side = side_object(doc).unwrap_or(ROOT);
            doc.put(&side, format!("probe-{salt}"), "a fact").unwrap();
        }
    }
}

fn change_by(doc: &mut AutoCommit, actor: [u8; 16], what: Edit, salt: usize) -> Change {
    doc.set_actor(ActorId::from(actor));
    let heads = doc.get_heads();
    edit(doc, what, salt);
    doc.commit();
    doc.get_changes(&heads).pop().expect("one change")
}

struct Incoming {
    before: Vec<Change>,
    change: Change,
}

fn incoming(saved: &[u8], from: Sender, what: Edit) -> Incoming {
    let mut doc = load(saved);
    let (before, actor) = match from {
        Sender::First => (Vec::new(), FIRST),
        Sender::Last => (Vec::new(), LAST),
        Sender::Known => (vec![change_by(&mut doc, KNOWN, what, 1)], KNOWN),
    };
    Incoming {
        before,
        change: change_by(&mut doc, actor, what, 2),
    }
}

fn apply(saved: &[u8], incoming: &Incoming, patches: bool) -> f64 {
    let mut doc = load(saved);
    doc.apply_changes(incoming.before.clone()).unwrap();
    if patches {
        doc.update_diff_cursor();
    }
    let started = Instant::now();
    doc.apply_changes([incoming.change.clone()]).unwrap();
    if patches {
        let _ = doc.diff_incremental();
    }
    ms(started)
}

fn through_the_store(saved: &[u8], incoming: &Incoming) -> f64 {
    let mut store = AutomergeStore::load(saved).unwrap();
    for change in &incoming.before {
        store.receive(change.raw_bytes()).unwrap();
    }
    store.begin_log();
    let started = Instant::now();
    store.receive(incoming.change.raw_bytes()).unwrap();
    let _ = store.take_patches();
    ms(started)
}

fn describe(saved: &[u8]) -> String {
    let doc = load(saved);
    let stats = doc.stats();
    let text = object(&doc, &ROOT, "content").expect("a content text");
    let side = side_object(&doc).map_or(0, |side| doc.length(&side));
    format!(
        "{} KiB, {} ops, {} changes, {} actors; text {} code points, {} marks; side map {} keys",
        saved.len() / 1024,
        stats.num_ops,
        stats.num_changes,
        stats.num_actors,
        doc.length(&text),
        doc.marks(&text).unwrap().len(),
        side
    )
}

#[derive(Clone, Copy)]
struct Shape {
    letters: usize,
    marks: usize,
    side: usize,
    changes: usize,
}

fn built(shape: &Shape) -> Vec<u8> {
    const LINE: &str = "we kept the lantern by the harbor until the boats came in. ";
    let mut doc = AutoCommit::new_with_encoding(TextEncoding::UnicodeCodePoint)
        .with_actor(ActorId::from(WRITER));
    let text = doc.put_object(ROOT, "content", ObjType::Text).unwrap();
    let objects = doc.put_object(ROOT, "objects", ObjType::Map).unwrap();
    let side = doc.put_object(&objects, "side", ObjType::Map).unwrap();
    doc.commit();
    let commits = (shape.changes / 2).max(1);
    let letters: Vec<char> = LINE.chars().cycle().take(shape.letters).collect();
    for piece in letters.chunks(shape.letters.div_ceil(commits)) {
        let at = doc.length(&text);
        let piece: String = piece.iter().collect();
        doc.splice_text(&text, at, 0, &piece).unwrap();
        doc.commit();
    }
    doc.set_actor(ActorId::from(MARKER));
    let gap = (shape.letters / shape.marks.max(1)).max(5);
    let per_commit = shape.marks.div_ceil(commits).max(1);
    for i in (0..shape.marks).filter(|i| i * gap + 4 < shape.letters) {
        let name = if i % 2 == 0 { "heard" } else { "tag" };
        let start = i * gap;
        doc.mark(
            &text,
            Mark::new(name.into(), format!("w{i}"), start, start + 4),
            ExpandMark::None,
        )
        .unwrap();
        if (i + 1) % per_commit == 0 {
            doc.commit();
        }
    }
    doc.commit();
    doc.set_actor(ActorId::from(SIDE));
    for i in 0..shape.side {
        doc.put(
            &side,
            format!("paragraph-{i}"),
            "heard 12 words from 3.5 s to 7.25 s",
        )
        .unwrap();
    }
    doc.commit();
    doc.save()
}

fn loads(saved: &[u8]) {
    let timed = |label: &str, load: &dyn Fn()| {
        println!(
            "  {label:40} {}",
            median(|| {
                let started = Instant::now();
                load();
                ms(started)
            })
        );
    };
    timed("load, default options", &|| {
        AutoCommit::load(saved).unwrap();
    });
    timed("load, code points (AutomergeStore::load)", &|| {
        load(saved);
    });
    timed("load, code points, partial loads refused", &|| {
        let options = LoadOptions::new()
            .text_encoding(TextEncoding::UnicodeCodePoint)
            .on_partial_load(OnPartialLoad::Error);
        AutoCommit::load_with_options(saved, options).unwrap();
    });
    timed("load_incremental into an empty document", &|| {
        let mut doc = AutoCommit::new_with_encoding(TextEncoding::UnicodeCodePoint);
        doc.load_incremental(saved).unwrap();
    });
}

fn matrix(saved: &[u8]) {
    for (what, label) in [
        (Edit::Mark, "a mark"),
        (Edit::Letter, "a letter"),
        (Edit::Put, "a map put"),
    ] {
        for (from, who) in [
            (Sender::First, "a new actor sorting first"),
            (Sender::Last, "a new actor sorting last"),
            (Sender::Known, "an actor already held"),
        ] {
            let incoming = incoming(saved, from, what);
            println!(
                "  {label:9} from {who:25}  {}",
                median(|| apply(saved, &incoming, false))
            );
        }
    }
    let incoming = incoming(saved, Sender::First, Edit::Mark);
    println!(
        "  a mark from a new actor, patch log on     {}",
        median(|| apply(saved, &incoming, true))
    );
    println!(
        "  the same through AutomergeStore::receive  {}",
        median(|| through_the_store(saved, &incoming))
    );
}

fn scaled(label: &str, shape: &Shape) {
    let saved = built(shape);
    println!("{label}: {}", describe(&saved));
    for (from, what, row) in [
        (Sender::First, Edit::Mark, "a mark, new actor first"),
        (Sender::Known, Edit::Mark, "a mark, actor held"),
        (Sender::Known, Edit::Letter, "a letter, actor held"),
        (Sender::Known, Edit::Put, "a map put, actor held"),
    ] {
        let incoming = incoming(&saved, from, what);
        println!("  {row:24} {}", median(|| apply(&saved, &incoming, false)));
    }
}

fn real(saved: &[u8], change: &[u8]) {
    println!("the saved bytes: {}", describe(saved));
    loads(saved);
    let change = Change::try_from(change).expect("one change chunk");
    let ops = change.decode().operations;
    println!(
        "  the change: {} bytes, seq {}, {} ops ({})",
        change.raw_bytes().len(),
        change.seq(),
        ops.len(),
        ops.iter()
            .map(|op| format!("{:?}", op.action))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let given = Incoming {
        before: Vec::new(),
        change,
    };
    println!(
        "  apply_changes, no patch log               {}",
        median(|| apply(saved, &given, false))
    );
    println!(
        "  apply_changes, patch log on               {}",
        median(|| apply(saved, &given, true))
    );
    println!(
        "  AutomergeStore::receive, patch log on     {}",
        median(|| through_the_store(saved, &given))
    );
    matrix(saved);
}

fn main() {
    if let (Ok(saved), Ok(change)) = (
        std::env::var("AUTOMERGE_APPLY_SAVED"),
        std::env::var("AUTOMERGE_APPLY_CHANGE"),
    ) {
        real(
            &std::fs::read(saved).unwrap(),
            &std::fs::read(change).unwrap(),
        );
        println!();
    }
    let long = Shape {
        letters: 77_000,
        marks: 14_800,
        side: 6,
        changes: 15_400,
    };
    let saved = built(&long);
    println!("built like a long annotated document: {}", describe(&saved));
    loads(&saved);
    matrix(&saved);
    println!();
    for letters in [20_000, 40_000, 80_000] {
        scaled(
            &format!("{letters} letters, no marks"),
            &Shape {
                letters,
                marks: 0,
                side: 6,
                changes: 2,
            },
        );
    }
    for marks in [3_700, 7_400, 14_800] {
        scaled(
            &format!("77,000 letters, {marks} marks"),
            &Shape {
                marks,
                changes: 2,
                ..long
            },
        );
    }
    scaled(
        "the long shape, 20,000 side keys",
        &Shape {
            side: 20_000,
            changes: 2,
            ..long
        },
    );
    scaled(
        "the long shape, 2 changes of history",
        &Shape { changes: 2, ..long },
    );
}
