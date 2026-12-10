//! A scripted editing session: the phase 1 exit demo, on the document
//! handle.
//!
//! Builds a document from `crates/proseframe/fixtures/session.txt` (the
//! model's golden test builds the same one), then types, splits a
//! block, adds a comment, undoes and redoes, forks a second replica, edits
//! both concurrently, hands each one's changes to the other, and undoes
//! across the merge. After every step it prints the spans, the range
//! annotations and the change summary a view would receive: one line per
//! notice ([`Notice::Content`]), the blocks it names at the indices they
//! have now, whether blocks came, went or moved, and whether an
//! annotation or a side object changed.
//!
//! Run with `cargo run -p proseframe-examples --example session`.

use std::cell::RefCell;
use std::fs;
use std::future::Future;
use std::path::Path;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use proseframe::document::{
    Checkpoint, EditOptions, Error, Here, Initial, Notice, Packet, Profile, Read, Session,
    Subscription, What,
};
use proseframe::engine::{Command, Placed, SurfaceConfig};
use proseframe::model::{Annotation, BlockType, Fragment, Mark, MarkSpec, Schema, Span, builtin};
use proseframe::view::clock::ManualClock;
use proseframe::{Automerge, Document};

/// A replica of the session's document, and what its observer heard
/// since the last report.
struct Replica {
    doc: Document<Automerge>,
    heard: Rc<RefCell<Vec<What>>>,
    _observing: Subscription,
}

impl Replica {
    fn new(doc: Document<Automerge>) -> Replica {
        let heard: Rc<RefCell<Vec<What>>> = Rc::default();
        let into = heard.clone();
        let observing = doc.observe(move |notice| {
            if let Notice::Content { what, .. } = notice {
                into.borrow_mut().push(what.clone());
            }
        });
        Replica {
            doc,
            heard,
            _observing: observing,
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../proseframe/fixtures/session.txt");
    let text = fs::read_to_string(&fixture)?;
    // One clock for the session: it stamps every change, and Undo groups
    // keystrokes made close together.
    let clock = ManualClock::new(0);
    let alice = Replica::new(load_fixture(&text, clock.clone())?);
    report("loaded fixture", &alice)?;

    // Type a sentence one keystroke at a time at the end of the last
    // paragraph, as a keyboard would.
    let end = alice.doc.read(|read| read.end())?;
    alice.doc.execute(Placed::MoveTo {
        place: end,
        extend: false,
    })?;
    for (i, ch) in " Mostly.".chars().enumerate() {
        clock.set(i as u64 * 50);
        alice.doc.execute(Command::InsertText(ch.to_string()))?;
    }
    report("typed ' Mostly.' (one undo entry)", &alice)?;
    clock.advance(5_000);

    // Split the first paragraph after its first sentence (inside nothing,
    // but right after the commented span).
    alice
        .doc
        .edit(EditOptions::undoable("Split the paragraph"), |edit| {
            let at = {
                let read = edit.read();
                let block = read.blocks().nth(1).expect("fixture has a paragraph");
                let text = block.text();
                let sentence_end = text.find(". ").expect("two sentences") + 1;
                let sentence_end = text[..sentence_end].chars().count();
                block.at(sentence_end + 1)?
            };
            edit.split(&at, BlockType::Paragraph)
        })?;
    report("split paragraph 1 after its first sentence", &alice)?;

    // Comment on the new paragraph and format some of it: two edits, two
    // Undo entries.
    let id = alice.doc.edit(EditOptions::undoable("Comment"), |edit| {
        let range = edit.read().blocks().nth(2).unwrap().range();
        edit.annotate(
            &range,
            &Annotation::of_kind("comment")
                .with("author", "alice")
                .with("created_at_ms", 1_700_000_000_000_i64),
        )
    })?;
    alice.doc.edit(EditOptions::undoable("Bold"), |edit| {
        let range = {
            let read = edit.read();
            let block = read.blocks().nth(2).unwrap();
            read.range(&block.start(), &block.at(8)?)?
        };
        edit.format(&range, &Mark::flag(builtin::BOLD), true)
    })?;
    report("commented on the new paragraph and made it bold", &alice)?;

    alice.doc.execute(Command::Undo)?;
    alice.doc.execute(Command::Undo)?;
    report("undo twice (bold, then the comment)", &alice)?;
    alice.doc.execute(Command::Redo)?;
    report("redo once (the comment is back)", &alice)?;

    // A second replica edits concurrently inside and around the comment,
    // which covers the third block's text from its start.
    let bob = Replica::new(
        alice
            .doc
            .fork(Session::new("bob").with_clock(clock.clone()))?,
    );
    bob.doc.edit(EditOptions::undoable("Insert"), |edit| {
        let at = edit.read().blocks().nth(2).unwrap().at(5)?;
        edit.insert(&at, "[sic] ")?;
        Ok::<_, Error>(())
    })?;
    bob.doc
        .edit(EditOptions::undoable("Demote the title"), |edit| {
            let title = edit.read().first_block().id().clone();
            edit.set_block(&title, BlockType::Heading { level: 2 })
        })?;
    alice.doc.edit(EditOptions::undoable("Delete"), |edit| {
        let word = {
            let read = edit.read();
            let block = read.blocks().nth(2).unwrap();
            read.range(&block.start(), &block.at(5)?)?
        };
        edit.delete(&word)?;
        Ok::<_, Error>(())
    })?;
    alice.doc.edit(EditOptions::undoable("Note"), |edit| {
        edit.annotation(&id)
            .set_payload("note", "check this against the frost line")
    })?;
    report(
        "alice: deleted the first word of the commented span, added a note",
        &alice,
    )?;
    report(
        "bob: inserted '[sic] ' inside the span, demoted the title",
        &bob,
    )?;

    // Each hands its changes to the other, as an upload and a download
    // would: one replica delivers a batch, the other receives it.
    hand_on(&alice.doc, &bob.doc)?;
    hand_on(&bob.doc, &alice.doc)?;
    bob.heard.borrow_mut().clear();
    assert_eq!(
        alice.doc.read(|read| read.spans())?,
        bob.doc.read(|read| read.spans())?
    );
    report("merged both ways (replicas agree)", &alice)?;

    alice.doc.execute(Command::Undo)?;
    report("alice undid her note", &alice)?;
    alice.doc.execute(Command::Undo)?;
    report(
        "alice undid her delete: her word is back, bob's '[sic]' stays",
        &alice,
    )?;

    // Save a checkpoint and open it again, as an application does between
    // runs.
    let bytes = alice.doc.checkpoint()?.encode();
    let loaded = Document::open(
        Automerge,
        profile(),
        Session::new("reader"),
        &Checkpoint::decode(&bytes)?,
    )?;
    assert_eq!(
        loaded.read(|read| read.spans())?,
        alice.doc.read(|read| read.spans())?
    );
    loaded.read(|read| {
        println!(
            "saved {} bytes; reloaded copy has {} blocks and {} annotations, id {}",
            bytes.len(),
            read.block_count(),
            read.annotations().len(),
            read.id()
        );
    })?;
    Ok(())
}

/// Hand `from`'s changes to `to`: the batch `from` delivers, `to`
/// receives.
fn hand_on(
    from: &Document<Automerge>,
    to: &Document<Automerge>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut sent = None;
    now(from.deliver(async |outgoing| {
        sent = Some(outgoing.bytes().to_vec());
        Ok::<(), Error>(())
    }))?;
    if let Some(bytes) = sent {
        now(to.receive(&Packet::decode(&bytes)?, Here))?;
    }
    Ok(())
}

/// Run a call that finishes without waiting, as every call on [`Here`]
/// does.
fn now<T>(call: impl Future<Output = T>) -> T {
    let mut call = std::pin::pin!(call);
    match call.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(out) => out,
        Poll::Pending => unreachable!("a call on this thread does not wait"),
    }
}

/// The profile the session's documents are created and opened under.
fn profile() -> Profile {
    Profile::new("session", session_schema(), SurfaceConfig::rich_text())
}

/// The built-in schema plus the two annotation kinds the fixture uses,
/// `comment` and `highlight`.
fn session_schema() -> Schema {
    let mut schema = Schema::builtin();
    for kind in ["comment", "highlight"] {
        schema
            .add_mark(MarkSpec::flag(kind).annotated())
            .expect("two new kinds");
    }
    schema
}

/// Parse the fixture format described at the top of
/// `crates/proseframe/fixtures/session.txt`: its blocks are the content
/// the document starts with, and its annotations are written in one
/// maintenance edit, so neither is something to undo.
fn load_fixture(
    text: &str,
    clock: ManualClock,
) -> Result<Document<Automerge>, Box<dyn std::error::Error>> {
    let mut blocks: Vec<(BlockType, String)> = Vec::new();
    let mut annotations: Vec<(String, String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("annotate ") {
            let mut parts = rest.splitn(3, ' ');
            let kind = parts.next().unwrap_or_default().to_owned();
            let author = parts.next().unwrap_or_default().to_owned();
            let quoted = parts
                .next()
                .unwrap_or_default()
                .trim_matches('"')
                .to_owned();
            annotations.push((kind, author, quoted));
            continue;
        }
        let (kind, body) = match line.split_once(' ') {
            Some(("h1", b)) => (BlockType::Heading { level: 1 }, b),
            Some(("h2", b)) => (BlockType::Heading { level: 2 }, b),
            Some(("h3", b)) => (BlockType::Heading { level: 3 }, b),
            Some(("-", b)) => (BlockType::bullet(0), b),
            Some(("1.", b)) => (BlockType::ordered(0), b),
            Some((">", b)) => (BlockType::Blockquote, b),
            Some(("p", b)) => (BlockType::Paragraph, b),
            _ => return Err(format!("unrecognized fixture line: {line}").into()),
        };
        blocks.push((kind, body.to_owned()));
    }
    let content = Fragment::build(|f| {
        for (kind, body) in &blocks {
            f.block(kind.clone()).text(body);
        }
    });
    let doc = Document::create(
        Automerge,
        profile(),
        Session::new("alice").with_clock(clock),
        Initial::new().content(content),
    )?;
    doc.edit(EditOptions::maintenance("Load the fixture"), |edit| {
        for (kind, author, quoted) in &annotations {
            let range = edit
                .read()
                .find(quoted)
                .ok_or_else(|| format!("fixture text {quoted:?} not found"))?;
            edit.annotate(
                &range,
                &Annotation::of_kind(kind.as_str())
                    .with("author", author.as_str())
                    .with("created_at_ms", 1_700_000_000_000_i64),
            )?;
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })?;
    Ok(doc)
}

fn report(step: &str, replica: &Replica) -> Result<(), Error> {
    let heard = std::mem::take(&mut *replica.heard.borrow_mut());
    replica.doc.read(|read| {
        println!("== {step}");
        for span in read.spans() {
            match span {
                Span::Block(kind) => println!("  [{kind:?}]"),
                Span::Text(run) => {
                    let mut tags = Vec::new();
                    for f in &run.formatting {
                        tags.push(format!("{f:?}"));
                    }
                    for a in run.annotations() {
                        tags.push(a.family().to_owned());
                    }
                    if tags.is_empty() {
                        println!("    {:?}", run.text);
                    } else {
                        println!("    {:?} <{}>", run.text, tags.join(", "));
                    }
                }
            }
        }
        for annotation in read.annotations() {
            let where_ = match annotation.range {
                Some(r) => format!("{r} {:?}", read.text_range(r)),
                None => "dangling".to_owned(),
            };
            let note = annotation
                .payload()
                .str("note")
                .map(|n| format!(" note={n:?}"))
                .unwrap_or_default();
            println!(
                "  {} by {} at {where_}{note}",
                annotation.kind(),
                annotation.payload().str("author").unwrap_or("?")
            );
        }
        for what in &heard {
            println!("  change: {}", summary(&read, what));
        }
        println!();
    })
}

/// A notice as one line: the blocks it names that are still there, as
/// the range of indices they have now, whether blocks came, went or
/// moved, and whether an annotation or a side object changed.
fn summary(read: &Read<'_>, what: &What) -> String {
    let named: Vec<usize> = read
        .blocks()
        .enumerate()
        .filter(|(_, block)| {
            let id = block.id();
            what.text.contains(id) || what.formatting.contains(id) || what.added.contains(id)
        })
        .map(|(index, _)| index)
        .collect();
    let blocks = match (named.first(), named.last()) {
        (Some(first), Some(last)) => *first..*last + 1,
        _ => 0..0,
    };
    let structure =
        !what.added.is_empty() || !what.removed.is_empty() || !what.moved.is_empty() || what.order;
    let objects = !what.annotations.is_empty() || !what.objects.is_empty();
    format!(
        "blocks {}..{} structure={structure} objects={objects}",
        blocks.start, blocks.end
    )
}
