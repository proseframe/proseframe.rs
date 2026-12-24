//! What each fuzz target does with the bytes libFuzzer hands it, and the
//! inputs each starts from. `ci/fuzz-targets.sh` runs them.

#[allow(dead_code)]
#[path = "../../crates/proseframe/tests/store/untrusted.rs"]
mod untrusted;

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Once, OnceLock};

use proseframe::adapter::store::ReplicatedStore;
use proseframe::engine::{ClipboardPayload, Command, Editor, Platform, SurfaceConfig};
use proseframe::model::{Document, Schema, testing};
use proseframe::store::automerge::AutomergeStore;
use proseframe::store::yrs::YrsStore;

const NOTE: &str = "<h2>Trip</h2><p>Pack <b>warm</b> socks.</p>\
    <ul><li>Boots<ol><li>Laces</li></ol></li><li>Map</li></ul>\
    <blockquote><p>Leave early.</p><ul><li>By six</li></ul></blockquote>\
    <table><tr><td>Day</td><td>Miles</td></tr><tr><td>One</td><td><ul><li>12</li></ul></td></tr></table>\
    <p>Home by dark.</p>";

thread_local! {
    static LAST_PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

fn guarded(body: impl FnOnce()) {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let trace = std::backtrace::Backtrace::capture();
            LAST_PANIC.with(|last| *last.borrow_mut() = format!("{info}\n{trace}"));
        }));
    });
    if catch_unwind(AssertUnwindSafe(body)).is_err() {
        let panic = LAST_PANIC.with(RefCell::take);
        if !untrusted::is_upstream(&panic) {
            eprintln!("{panic}");
            std::process::abort();
        }
    }
}

/// Loads the bytes into an Automerge store, reads and edits it, merges it
/// into a fresh replica and opens it as a document. The checksum of every
/// chunk is written afresh first, or no changed byte would get past it.
pub fn load_automerge(data: &[u8]) {
    let bytes = resealed(data);
    guarded(|| load(&bytes, AutomergeStore::load, AutomergeStore::new));
}

/// As [`load_automerge`], for a Yrs store.
pub fn load_yrs(data: &[u8]) {
    let bytes = untrusted::yrs_seal(data);
    guarded(|| load(&bytes, YrsStore::load, YrsStore::new));
}

fn load<S: ReplicatedStore + 'static>(
    bytes: &[u8],
    load: fn(&[u8]) -> proseframe::adapter::store::Result<S>,
    fresh: fn() -> S,
) {
    let Ok(mut store) = load(bytes) else {
        return;
    };
    untrusted::exercise(&mut store);
    let again = || load(bytes).expect("bytes that loaded before");
    let _ = fresh().merge(&mut again());
    untrusted::edit_as_document(Box::new(again()));
}

/// Merges the bytes into a document as a teammate's changes, on the
/// document or on a copy detached for the merge (the first byte says), then
/// reads, edits, saves and opens the result.
pub fn merge_saved(data: &[u8]) {
    let Some((how, data)) = data.split_first() else {
        return;
    };
    let bytes = resealed(data);
    guarded(|| {
        let mut doc = open(base());
        if how % 2 == 0 {
            let _ = doc.merge_saved(&bytes);
        } else {
            let mut detached = doc.detach_for_merge().expect("a copy to merge on");
            let _ = detached.merge_saved(&bytes);
            doc.attach_merged(detached).expect("the copy of this document");
        }
        doc.verify_cache().expect("the merge reached the document");
        untrusted::read_and_edit(&mut doc);
        let reopened = open(&doc.save().expect("a save"));
        assert_eq!(reopened.text(), doc.text(), "the save holds the document");
    });
}

fn base() -> &'static [u8] {
    static BASE: OnceLock<Vec<u8>> = OnceLock::new();
    BASE.get_or_init(untrusted::note)
}

fn open(bytes: &[u8]) -> Document {
    let store = AutomergeStore::load(bytes).expect("a save");
    Document::open(Box::new(store), untrusted::schema()).expect("a document")
}

/// Pastes the bytes as HTML into a note with a heading, lists, a quote and
/// a table, over the selection the first four bytes give.
pub fn paste_html(data: &[u8]) {
    let Some((at, html)) = data.split_first_chunk::<4>() else {
        return;
    };
    let html = String::from_utf8_lossy(html).into_owned();
    guarded(|| {
        let mut ed = editor();
        paste(&mut ed, NOTE.to_owned());
        let len = ed.document().len();
        for (raw, extend) in [([at[0], at[1]], false), ([at[2], at[3]], true)] {
            let pos = 1 + usize::from(u16::from_le_bytes(raw)) % len;
            let _ = ed.execute(Command::MoveTo { pos, extend });
        }
        ed.document_mut().close_history();
        let before = ed.document().text();
        paste(&mut ed, html);
        let malformed = ed.document().validate();
        assert!(malformed.is_empty(), "{malformed:?}");
        ed.document().verify_cache().expect("the paste reached the document");
        if ed.document().text() != before {
            ed.execute(Command::Undo).expect("an undo");
            assert_eq!(ed.document().text(), before, "undo takes the paste back");
        }
    });
}

fn editor() -> Editor {
    let schema: Schema = untrusted::schema();
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema);
    config.annotations = SurfaceConfig::every_annotation_of(&schema);
    Editor::with_document(testing::fresh_with_schema(schema), config)
}

fn paste(ed: &mut Editor, html: String) {
    let payload = ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some(html),
    };
    let _ = ed.execute(Command::Paste(payload));
}

fn resealed(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some((typ, data, after)) = chunk(rest) {
        out.extend(untrusted::seal(typ, data));
        rest = after;
    }
    out.extend_from_slice(rest);
    out
}

fn chunk(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let typ = *bytes.strip_prefix(&untrusted::AUTOMERGE_MAGIC)?.get(4)?;
    let last = bytes[9..].iter().take(9).position(|b| b & 0x80 == 0)?;
    let (len, n) = untrusted::read_uleb(&bytes[9..=9 + last]);
    let data = &bytes[9 + n..];
    let (data, after) = data.split_at_checked(usize::try_from(len).ok()?)?;
    Some((typ, data, after))
}

/// The inputs a target starts from, by the target's name.
pub fn seeds() -> Vec<(&'static str, Vec<Vec<u8>>)> {
    let note = |html: &str| [&[1, 0, 1, 0], html.as_bytes()].concat();
    vec![
        ("load_automerge", untrusted::automerge_saves()),
        ("load_yrs", untrusted::yrs_updates()),
        ("merge_saved", teammates_changes()),
        ("paste_html", vec![note(NOTE), note(NOTE_FROM_A_BROWSER)]),
    ]
}

const NOTE_FROM_A_BROWSER: &str = "<meta charset='utf-8'><style>p{margin:0}</style>\
    <!--StartFragment--><div style=\"text-align:center\"><span style=\"font-weight:700\">Bold</span>\
    <a href=\"https://example.com/a\">a link</a><br><img src=\"x.png\" alt=\"\"></div>\
    <table><tbody><tr><th colspan=2 rowspan=\"3\">a</th></tr><tr><td>b</td></tr></tbody></table>\
    <ol start=4 type=\"a\"><li><p>one</p><pre>two\nthree</pre></li></ol><hr><!--EndFragment-->";

fn teammates_changes() -> Vec<Vec<u8>> {
    let edits: [fn(&mut Document); 4] = [
        |doc| doc.insert(3, "word ").unwrap(),
        |doc| doc.delete(2..9).unwrap(),
        |doc| drop(doc.insert_table(doc.len(), 2, 2)),
        |doc| untrusted::read_and_edit(doc),
    ];
    let mut seeds = Vec::new();
    for edit in edits {
        let store = untrusted::by(2, AutomergeStore::load(base()).expect("a save"));
        let mut doc = Document::open(Box::new(store), untrusted::schema()).expect("a document");
        let version = doc.version();
        edit(&mut doc);
        let changes = doc.save_since(&version).expect("a save");
        for how in [0, 1] {
            seeds.push([&[how], changes.as_slice()].concat());
        }
    }
    seeds
}
