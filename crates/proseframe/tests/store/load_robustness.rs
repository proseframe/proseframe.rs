use crate::isolated;
use crate::untrusted::{
    automerge_saves, by, edit_as_document, exercise, is_upstream, note, schema, seal, unseal,
    yrs_seal, yrs_updates,
};

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use proseframe::adapter::store::ReplicatedStore;
use proseframe::model::Document;
use proseframe::store::automerge::AutomergeStore;
use proseframe::store::yrs::YrsStore;

thread_local! {
    static LAST_PANIC: RefCell<String> = const { RefCell::new(String::new()) };
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

fn quiet_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !QUIET.with(Cell::get) {
                default(info);
                return;
            }
            let message = info
                .payload()
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| {
                    info.payload()
                        .downcast_ref::<&str>()
                        .map(|s| (*s).to_owned())
                })
                .unwrap_or_default();
            let at = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_default();
            let first = message.lines().next().unwrap_or("").to_owned();
            LAST_PANIC.with(|l| *l.borrow_mut() = format!("{first} @ {at}"));
        }));
    });
}

fn panicked(f: impl FnOnce()) -> Option<String> {
    QUIET.with(|q| q.set(true));
    let result = catch_unwind(AssertUnwindSafe(f));
    QUIET.with(|q| q.set(false));
    result
        .err()
        .map(|_| LAST_PANIC.with(|l| l.borrow().clone()))
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() as usize) % n
        }
    }
}

fn cases() -> usize {
    std::env::var("PROSEFRAME_LOAD_CASES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3000)
}

fn damage(bytes: &[u8], other: &[u8], rng: &mut Lcg) -> Vec<u8> {
    let mut b = bytes.to_vec();
    let times = if rng.below(10) < 7 {
        1
    } else {
        2 + rng.below(2)
    };
    for _ in 0..times {
        if b.is_empty() {
            b.push(rng.next() as u8);
            continue;
        }
        let at = rng.below(b.len());
        match rng.below(8) {
            0 => b[at] ^= 1 << rng.below(8),
            1 => b[at] = [0x00, 0xff, 0x7f, 0x80, 0x01][rng.below(5)],
            2 => b[at] = rng.next() as u8,
            3 => b.truncate(at),
            4 => {
                let end = (at + 1 + rng.below(16)).min(b.len());
                b.drain(at..end);
            }
            5 => {
                let n = 1 + rng.below(8);
                let stray: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
                b.splice(at..at, stray);
            }
            6 => {
                let end = (at + 1 + rng.below(32)).min(b.len());
                let copy = b[at..end].to_vec();
                let to = rng.below(b.len() + 1);
                b.splice(to..to, copy);
            }
            _ => {
                if !other.is_empty() {
                    let from = rng.below(other.len());
                    let end = (from + 1 + rng.below(32)).min(other.len());
                    let to_end = (at + rng.below(32)).min(b.len());
                    b.splice(at..to_end, other[from..end].iter().copied());
                }
            }
        }
    }
    b
}

fn try_case<S: ReplicatedStore + 'static>(
    bytes: &[u8],
    load: fn(&[u8]) -> proseframe::adapter::store::Result<S>,
    fresh: fn() -> S,
) -> Option<String> {
    let mut loaded = None;
    if let Some(p) = panicked(|| loaded = load(bytes).ok()) {
        return Some(format!("load: {p}"));
    }
    let mut store = loaded?;
    if let Some(p) = panicked(|| exercise(&mut store)) {
        return Some(format!("store reads and edits: {p}"));
    }
    let mut reloaded = load(bytes).ok()?;
    let merged = panicked(|| {
        let mut peer = fresh();
        let _ = peer.merge(&mut reloaded);
    });
    if let Some(p) = merged {
        return Some(format!("a fresh replica merges it: {p}"));
    }
    let reloaded = load(bytes).ok()?;
    panicked(|| drop(edit_as_document(Box::new(reloaded)))).map(|p| format!("document: {p}"))
}

static CURRENT: Mutex<(&str, usize)> = Mutex::new(("", 0));

fn watch() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            let mut last = ("", usize::MAX);
            let mut since = Instant::now();
            let mut told = false;
            loop {
                std::thread::sleep(Duration::from_millis(250));
                let now = *CURRENT.lock().unwrap_or_else(|e| e.into_inner());
                if now != last {
                    (last, since, told) = (now, Instant::now(), false);
                } else if !told && since.elapsed() > Duration::from_secs(10) {
                    let (name, case) = now;
                    let _ = writeln!(std::io::stderr(), "{name} case {case} has run 10 s");
                    told = true;
                }
            }
        });
    });
}

const SHOWN: usize = 8;

fn sweep<S: ReplicatedStore + 'static>(
    name: &'static str,
    inputs: impl Iterator<Item = Vec<u8>>,
    load: fn(&[u8]) -> proseframe::adapter::store::Result<S>,
    fresh: fn() -> S,
) {
    quiet_panics();
    watch();
    let mut failures = Vec::new();
    let mut known = Vec::new();
    let mut total = 0;
    let mut loaded = 0;
    for (k, bytes) in inputs.enumerate() {
        *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = (name, k);
        total += 1;
        let mut ok = false;
        let _ = panicked(|| ok = load(&bytes).is_ok());
        if ok {
            loaded += 1;
        }
        if let Some(p) = try_case(&bytes, load, fresh) {
            let list = if is_upstream(&p) {
                &mut known
            } else {
                &mut failures
            };
            let mut line = format!("case {k}: {p}");
            if list.len() < SHOWN {
                let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                line = format!("{line}\n  {hex}");
            }
            list.push(line);
        }
    }
    eprintln!("{name}: {total} inputs, {loaded} loaded");
    for line in &known {
        eprintln!("{name}: known Automerge panic, not failed: {line}");
    }
    assert!(
        failures.is_empty(),
        "{name}: {} of {total} inputs panicked:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn damaged_automerge_saves_load_or_are_refused_and_never_panic() {
    isolated::run_ignored_test(module_path!(), "automerge_sweep").unwrap();
}

#[test]
#[ignore = "run by damaged_automerge_saves_load_or_are_refused_and_never_panic, in a child process"]
fn automerge_sweep() {
    let saves = automerge_saves();
    let mut rng = Lcg(0x005e_eda0);
    let n = cases();
    let inputs = (0..n).map(move |k| {
        let base = &saves[k % saves.len()];
        let other = &saves[(k + 1) % saves.len()];
        let (typ, data) = unseal(base);
        let (_, other_data) = unseal(other);
        if k % 10 == 9 {
            damage(base, other, &mut rng)
        } else {
            seal(typ, &damage(&data, &other_data, &mut rng))
        }
    });
    sweep(
        "automerge",
        inputs,
        AutomergeStore::load,
        AutomergeStore::new,
    );
}

#[test]
fn damaged_yrs_saves_load_or_are_refused_and_never_panic() {
    isolated::run_ignored_test(module_path!(), "yrs_sweep").unwrap();
}

#[test]
#[ignore = "run by damaged_yrs_saves_load_or_are_refused_and_never_panic, in a child process"]
fn yrs_sweep() {
    let updates = yrs_updates();
    let mut rng = Lcg(0x005e_ede5);
    let n = cases();
    let inputs = (0..n).map(move |k| {
        let base = &updates[k % updates.len()];
        let other = &updates[(k + 1) % updates.len()];
        let damaged = damage(base, other, &mut rng);
        match k % 4 {
            0 => damaged,
            1 => {
                let mut sealed = yrs_seal(base);
                let at = 13 + rng.below(base.len());
                sealed[at] ^= 1;
                sealed
            }
            _ => yrs_seal(&damaged),
        }
    });
    sweep("yrs", inputs, YrsStore::load, YrsStore::new);
}

fn from_hex(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .map(|at| u8::from_str_radix(&hex[2 * at..2 * at + 2], 16).unwrap())
        .collect()
}

#[test]
fn yrs_updates_a_fuzz_target_crashed_on_are_refused() {
    for (what, update) in [
        (
            "an old JSON item that waits for another replica's",
            "010100006201000000010000",
        ),
        ("a deletion past the last clock", "00010501ffffffff0f05"),
        (
            "a number longer than 64 bits",
            "0101010008010161017dffffffffffffffffffffff0100",
        ),
        (
            "a clock near the most there can be",
            "030000010400938100000307000001040093000104001a0001000100f9ffffffffe501000000a904000300",
        ),
        (
            "one replica's items in two places",
            "1200000001017b0001000000010100040100010000002c0000000020120000000000000101000300100000000000\
             010100230001000000014a00000100000000000000000000000000000000000000c2c200c203",
        ),
        (
            "text that overlaps what fills a gap",
            "0201000b000101000b0021010000000143a28e06000300280104bbc2c2c20a726f6f740234006f",
        ),
    ] {
        assert!(
            YrsStore::load(&yrs_seal(&from_hex(update))).is_err(),
            "{what}"
        );
    }
}

#[test]
fn damaged_changes_a_fuzz_target_crashed_on_leave_the_document_as_its_store_is() {
    for (what, change) in [
        (
            "a change Automerge cannot write out again",
            "856f4a83861214ca01740150bfbbca681de0897df63e23dd471a22373860dfb928a0310a1c\
             fe4421d7a49010020202020202020202020202020202020136000001100101010101010101010101010000\
             00000000000202110213043401420256027002710273040701070207017f0c06010707030700070107017f\
             0c0601",
        ),
        (
            "a change Automerge panics partway through",
            "856f4a830bd8fdfe01750150bfbbca681de0897df63e23dd471a22373860dfb928a0310a1c\
             fe4421d7a49010020202020202020202020202020202020135000001100101010101010101010101\
             010101010109010202021104130534024202560257057002050105027f0104007e0c2a0301000505\
             010516776f7264200500",
        ),
    ] {
        let change = from_hex(change);
        for detached in [false, true] {
            let store = AutomergeStore::load(&note()).unwrap();
            let mut doc = Document::open(Box::new(store), schema()).unwrap();
            if detached {
                let mut copy = doc.detach_for_merge().unwrap();
                let _ = copy.merge_saved(&change);
                doc.attach_merged(copy).unwrap();
            } else {
                let _ = doc.merge_saved(&change);
            }
            doc.verify_cache().unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(doc.text().contains("second line"), "{what}");
        }
    }
}

#[test]
fn a_document_sent_a_damaged_change_still_saves_and_opens_again() {
    let base = note();
    let mut peer = Document::open(
        Box::new(by(3, AutomergeStore::load(&base).unwrap())),
        schema(),
    )
    .unwrap();
    peer.insert(3, "word ").unwrap();
    peer.insert_table(peer.len(), 2, 2).unwrap();
    peer.delete(4..6).unwrap();
    let heads = AutomergeStore::load(&base)
        .unwrap()
        .as_autocommit_mut()
        .get_heads();
    let sent: Vec<Vec<u8>> = AutomergeStore::load(&peer.save().unwrap())
        .unwrap()
        .as_autocommit_mut()
        .get_changes(&heads)
        .iter()
        .map(|change| change.raw_bytes().to_vec())
        .collect();
    quiet_panics();
    let mut rng = Lcg(0x005e_edc4);
    let mut taken = 0;
    for case in 0..400 {
        let mut damaged = sent.clone();
        let one = &mut damaged[case % sent.len()];
        let (typ, data) = unseal(one);
        *one = seal(typ, &damage(&data, &[], &mut rng));
        let damaged = damaged.concat();
        let mut doc =
            Document::open(Box::new(AutomergeStore::load(&base).unwrap()), schema()).unwrap();
        let mut merged = false;
        let panic = panicked(|| {
            merged = doc.merge_saved(&damaged).is_ok();
            doc.verify_cache().unwrap();
            AutomergeStore::load(&doc.save().unwrap()).unwrap();
        });
        assert_eq!(panic, None, "case {case}");
        taken += usize::from(merged);
    }
    assert!(taken > 20, "only {taken} of the damaged changes were taken");
}

#[test]
fn yjs_documents_in_foreign_shapes_load_or_are_refused_and_never_panic() {
    isolated::run_ignored_test(module_path!(), "foreign_shapes_body").unwrap();
}

#[test]
#[ignore = "run by yjs_documents_in_foreign_shapes_load_or_are_refused_and_never_panic, in a child process"]
fn foreign_shapes_body() {
    let shapes = foreign::shapes();
    let count = shapes.len();
    sweep(
        "foreign Yjs shapes",
        shapes.into_iter(),
        YrsStore::load,
        YrsStore::new,
    );
    assert!(count > 20);
}

mod foreign {
    use std::collections::HashMap;
    use std::sync::Arc;

    use yrs::types::Attrs;
    use yrs::updates::decoder::Decode;
    use yrs::{
        Any, Array, ArrayPrelim, Doc, Map, MapPrelim, Out, ReadTxn, StateVector, Text, TextPrelim,
        Transact, TransactionMut, Update, XmlElementPrelim, XmlFragment, XmlFragmentPrelim,
        XmlTextPrelim,
    };

    use super::YrsStore;
    use crate::untrusted::{rich_document, schema};
    use proseframe::model::Document;

    fn encode(doc: &Doc) -> Vec<u8> {
        doc.transact()
            .encode_state_as_update_v1(&StateVector::default())
    }

    fn proseframe_doc() -> Doc {
        let mut d =
            rich_document(Document::with_store(Box::new(YrsStore::new()), schema()).unwrap());
        let update = d.save().unwrap()[13..].to_vec();
        let doc = Doc::new();
        doc.transact_mut()
            .apply_update(Update::decode_v1(&update).unwrap())
            .unwrap();
        doc
    }

    fn changed(edit: impl FnOnce(&mut TransactionMut, &yrs::TextRef, &yrs::MapRef)) -> Vec<u8> {
        let doc = proseframe_doc();
        let root = doc.get_or_insert_map("root");
        {
            let mut txn = doc.transact_mut();
            let Some(Out::YText(content)) = root.get(&txn, "content") else {
                panic!("no content")
            };
            edit(&mut txn, &content, &root);
        }
        encode(&doc)
    }

    fn nested_maps(depth: usize) -> Vec<u8> {
        let doc = Doc::new();
        let root = doc.get_or_insert_map("root");
        let mut txn = doc.transact_mut();
        let mut at = root.insert(&mut txn, "objects", MapPrelim::default());
        for _ in 0..depth {
            at = at.insert(&mut txn, "inner", MapPrelim::default());
        }
        at.insert(&mut txn, "leaf", "value");
        drop(txn);
        encode(&doc)
    }

    pub(crate) fn shapes() -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        out.push(encode(&Doc::new()));
        for make in [
            |d: &Doc| {
                let a = d.get_or_insert_array("root");
                a.push_back(&mut d.transact_mut(), 1);
            },
            |d: &Doc| {
                let t = d.get_or_insert_text("root");
                t.insert(&mut d.transact_mut(), 0, "text at the root");
            },
            |d: &Doc| {
                let x = d.get_or_insert_xml_fragment("root");
                x.insert(&mut d.transact_mut(), 0, XmlElementPrelim::empty("p"));
            },
            |d: &Doc| {
                let m = d.get_or_insert_map("elsewhere");
                m.insert(&mut d.transact_mut(), "content", TextPrelim::new("x"));
            },
            |d: &Doc| {
                let x = d.get_or_insert_xml_fragment("prosemirror");
                let mut txn = d.transact_mut();
                let p = x.insert(&mut txn, 0, XmlElementPrelim::empty("paragraph"));
                p.insert(&mut txn, 0, XmlTextPrelim::new("y-prosemirror"));
            },
        ] {
            let d = Doc::new();
            make(&d);
            out.push(encode(&d));
        }
        for kind in 0..6 {
            let d = Doc::new();
            let root = d.get_or_insert_map("root");
            {
                let mut txn = d.transact_mut();
                root.insert(&mut txn, "id", "doc");
                match kind {
                    0 => {
                        root.insert(&mut txn, "content", ArrayPrelim::from(["a", "b"]));
                    }
                    1 => {
                        root.insert(&mut txn, "content", MapPrelim::default());
                    }
                    2 => {
                        root.insert(&mut txn, "content", "a string");
                    }
                    3 => {
                        root.insert(&mut txn, "content", XmlFragmentPrelim::default());
                    }
                    4 => {
                        root.insert(&mut txn, "content", TextPrelim::new("no markers at all"));
                        root.insert(&mut txn, "meta", TextPrelim::new("meta as text"));
                        root.insert(&mut txn, "objects", ArrayPrelim::from([1, 2]));
                    }
                    _ => {
                        root.insert(&mut txn, "content", TextPrelim::new(""));
                        root.insert(&mut txn, "second", TextPrelim::new("another text"));
                    }
                }
            }
            out.push(encode(&d));
        }
        let anys: Vec<Any> = vec![
            Any::Null,
            Any::Undefined,
            Any::Bool(true),
            Any::from(7),
            Any::from(1.5),
            Any::from(vec![1u8, 2, 3]),
            Any::from(vec![Any::from(1), Any::from("x")]),
            Any::from(HashMap::from([("src".to_owned(), Any::from("x.png"))])),
        ];
        for any in anys {
            out.push(changed(|txn, content, _| {
                content.insert_embed(txn, 2, any);
            }));
        }
        out.push(changed(|txn, content, _| {
            content.insert_embed(txn, 1, ArrayPrelim::from([1, 2]));
            content.insert_embed(txn, 3, TextPrelim::new("a nested text"));
            let len = content.len(txn);
            content.insert_embed(txn, len, XmlElementPrelim::empty("img"));
        }));
        out.push(changed(|txn, content, _| {
            let len = content.len(txn);
            let mut attrs = Attrs::new();
            attrs.insert(Arc::from("bold"), Any::Bool(true));
            attrs.insert(Arc::from("link"), Any::from(vec![Any::from(1)]));
            content.format(txn, 0, len, attrs);
            let mut cleared = Attrs::new();
            cleared.insert(Arc::from("never"), Any::Null);
            content.format(txn, 1, 3, cleared);
        }));
        out.push(changed(|txn, content, _| {
            let mut marker = None;
            for d in content.diff(txn, yrs::types::text::YChange::identity) {
                if let Out::YMap(m) = d.insert {
                    marker = Some(m);
                    break;
                }
            }
            let marker = marker.expect("a marker");
            marker.insert(txn, "type", 42);
            marker.insert(txn, "attrs", TextPrelim::new("attrs as text"));
            marker.insert(txn, "parents", MapPrelim::default());
            marker.insert(txn, "caption", XmlFragmentPrelim::default());
        }));
        out.push(changed(|txn, _, root| {
            let Some(Out::YMap(objects)) = root.get(txn, "objects") else {
                panic!("no objects")
            };
            let note = objects.insert(txn, "note:1", MapPrelim::default());
            note.insert(txn, "body", TextPrelim::new("a nested text"));
            note.insert(txn, "xml", XmlFragmentPrelim::default());
            let list = note.insert(txn, "list", ArrayPrelim::default());
            list.push_back(txn, MapPrelim::default());
            list.push_back(txn, TextPrelim::new("text in a list"));
        }));
        out.push(changed(|txn, content, root| {
            root.insert(txn, "id", 12);
            let len = content.len(txn);
            content.remove_range(txn, 0, len);
        }));
        for depth in [64, 1000, 50_000] {
            out.push(nested_maps(depth));
        }
        out
    }
}
