use crate::isolated;
use crate::support::schema_with_annotations;

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use proseframe::adapter::store::{At, Entry, Expand, Kind, ObjectId, Segment, Side, Store};
use proseframe::adapter::store::{PersistentStore, ReplicatedStore};
use proseframe::model::{Annotation, BlockType, Document, Mark, Schema, builtin};
use proseframe::store::automerge::AutomergeStore;
use proseframe::store::testing::Replicas;
use proseframe::store::testing::{layout, paragraph};
use proseframe::store::yrs::YrsStore;
use proseframe::store::{Cursor, Scalar, Value};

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

fn rich(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "hello wörld 😀").unwrap();
    let n = store.len();
    let (_, created) = store.insert_block(n, &paragraph()).unwrap();
    store.insert_text(store.len(), "second line").unwrap();
    store
        .mark(1..6, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store
        .mark(
            5..store.len(),
            "link",
            Some(Scalar::from("https://x")),
            Expand::None,
        )
        .unwrap();
    store.mark(3..4, "bold", None, Expand::After).unwrap();
    let rows = store.put_object(&l.objects, "rows", Kind::List).unwrap();
    store.list_insert(&rows, 0, Scalar::Int(1)).unwrap();
    store.list_insert(&rows, 1, Scalar::from("two")).unwrap();
    let mut m = proseframe::store::Map::new();
    m.insert("k".into(), Value::from(3i64));
    m.insert(
        "deep".into(),
        Value::List(vec![Value::from("a"), Value::empty_map()]),
    );
    store.put_tree(&l.meta, "tree", &Value::Map(m)).unwrap();
    if let Some((_, attrs)) = created.iter().find(|(k, _)| k == "attrs") {
        store.put(attrs, "level", Scalar::Int(2)).unwrap();
    }
    store.commit();
    store.delete(2, 2).unwrap();
    store.commit();
}

fn rich_document(mut doc: Document) -> Document {
    doc.insert(1, "Title").unwrap();
    doc.set_block_type(0, BlockType::Heading { level: 1 })
        .unwrap();
    let end = doc.len();
    doc.split_block(end, BlockType::Paragraph).unwrap();
    doc.insert(doc.len(), "Some text, some bold.").unwrap();
    doc.set_mark(12..16, &Mark::flag(builtin::BOLD), true)
        .unwrap();
    doc.annotate(
        8..12,
        &Annotation::of_kind("comment")
            .with("author", "a")
            .with("body", "b"),
    )
    .unwrap();
    let end = doc.len();
    doc.insert_table(end, 2, 2).unwrap();
    let end = doc.len();
    doc.insert(end, "cell").unwrap();
    doc.delete(3..5).unwrap();
    doc
}

fn schema() -> Schema {
    schema_with_annotations(&["comment"])
}

fn exercise(s: &mut dyn Store) {
    let root = ObjectId::root();
    let n = s.len().min(400);
    for p in 0..=n {
        let _ = s.element_at(p);
        let _ = s.marks_at(p);
        for side in [Side::After, Side::Before] {
            if let Ok(c) = s.cursor_at(p, side) {
                let _ = s.position(&c);
            }
        }
    }
    let _ = s.element_ids(0..n);
    for span in s.spans() {
        if let Segment::Block { id, .. } = span {
            let _ = s.path_of(&id);
            let _ = s.hydrate(&id);
            for k in s.keys(&id) {
                if let Some(Entry::Object(child, _)) = s.get(&id, At::Key(&k)) {
                    let _ = s.path_of(&child);
                    let _ = s.hydrate(&child);
                }
            }
        }
    }
    let mut stack = vec![(root.clone(), 0)];
    while let Some((obj, depth)) = stack.pop() {
        if depth > 8 {
            continue;
        }
        let _ = s.hydrate(&obj);
        let _ = s.path_of(&obj);
        let _ = s.list_ids(&obj);
        for i in 0..s.list_ids(&obj).len().min(50) {
            if let Some(Entry::Object(child, _)) = s.get(&obj, At::Index(i)) {
                stack.push((child, depth + 1));
            }
        }
        for k in s.keys(&obj) {
            let _ = s.get_all(&obj, At::Key(&k));
            if let Some(Entry::Object(child, _)) = s.get(&obj, At::Key(&k)) {
                stack.push((child, depth + 1));
            }
        }
    }
    let v = s.version();
    let _ = s.cursor_at_version(0, Side::After, &v);
    let _ = s.save().unwrap();
    if !s.is_empty() {
        let len = s.len();
        let _ = s.insert_text(len, "x");
        let _ = s.mark(0..s.len(), "bold", Some(Scalar::Bool(true)), Expand::After);
        let _ = s.insert_block(1.min(s.len()), &paragraph());
        let _ = s.delete(0, 1.min(s.len()));
        s.begin_log();
        let _ = s.insert_text(1.min(s.len()), "y");
        let _ = s.take_patches();
        let _ = s.insert_text(1.min(s.len()), "z");
        let _ = s.put(&root, "probe", Scalar::Int(1));
        let _ = s.abandon();
        s.commit();
        if let Ok(c) = s.cursor_at(s.len() / 2, Side::After) {
            let _ = s.delete(s.len() / 2, s.len() - s.len() / 2);
            let _ = s.position(&c);
            let _ = s.position_at_version(&c, &v);
        }
    }
    let _ = s.position(&Cursor::End);
    if let Ok(mut f) = s.fork() {
        if !f.is_empty() {
            let _ = f.insert_text(f.len(), "q");
            f.commit();
        }
        let _ = s.merge(f.as_mut());
    }
    let mut copy = s.clone_with_new_actor();
    let _ = copy.insert_text(copy.len(), "c");
    let _ = copy.save().unwrap();
}

fn edit_as_document(store: Box<dyn Store>) {
    let Ok(mut doc) = Document::open(store, schema()) else {
        return;
    };
    let _ = doc.validate();
    let _ = doc.text();
    let _ = doc.spans();
    let _ = doc.annotations();
    let _ = doc.tables();
    let end = doc.len();
    let _ = doc.insert(end, "typed");
    let _ = doc.split_block(doc.len(), BlockType::Paragraph);
    let _ = doc.set_mark(1..doc.len(), &Mark::flag(builtin::ITALIC), true);
    if doc.len() > 3 {
        let _ = doc.delete(1..3);
    }
    let _ = doc.undo();
    let _ = doc.undo();
    let _ = doc.redo();
    let _ = doc.save();
    if let Ok(mut fork) = doc.fork() {
        let _ = fork.insert(1, "f");
        let _ = doc.merge(&mut fork);
    }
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
    panicked(|| edit_as_document(Box::new(reloaded))).map(|p| format!("document: {p}"))
}

const UPSTREAM: &[(&str, &str)] = &[("MissingOps", "op_set2/change/collector.rs")];

fn is_upstream(panic: &str) -> bool {
    UPSTREAM
        .iter()
        .any(|(message, file)| panic.contains(message) && panic.contains(file))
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

mod sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    pub(crate) fn digest(data: &[u8]) -> [u8; 32] {
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        let mut msg = data.to_vec();
        let bits = (data.len() as u64).wrapping_mul(8);
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bits.to_be_bytes());
        for block in msg.chunks(64) {
            let mut w = [0u32; 64];
            for (i, word) in block.chunks(4).enumerate() {
                w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let mut v = h;
            for i in 0..64 {
                let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
                let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
                let t1 = v[7]
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
                let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
                let t2 = s0.wrapping_add(maj);
                v[7] = v[6];
                v[6] = v[5];
                v[5] = v[4];
                v[4] = v[3].wrapping_add(t1);
                v[3] = v[2];
                v[2] = v[1];
                v[1] = v[0];
                v[0] = t1.wrapping_add(t2);
            }
            for (h, v) in h.iter_mut().zip(v) {
                *h = h.wrapping_add(v);
            }
        }
        let mut out = [0u8; 32];
        for (i, word) in h.iter().enumerate() {
            out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

const AUTOMERGE_MAGIC: [u8; 4] = [0x85, 0x6f, 0x4a, 0x83];

fn uleb(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let mut b = (n & 0x7f) as u8;
        n >>= 7;
        if n != 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
}

fn read_uleb(b: &[u8]) -> (u64, usize) {
    let (mut n, mut shift, mut i) = (0u64, 0, 0);
    loop {
        let byte = b[i];
        n |= u64::from(byte & 0x7f) << shift;
        i += 1;
        if byte & 0x80 == 0 {
            return (n, i);
        }
        shift += 7;
    }
}

fn seal(typ: u8, data: &[u8]) -> Vec<u8> {
    let mut hashed = vec![typ];
    uleb(data.len() as u64, &mut hashed);
    hashed.extend_from_slice(data);
    let h = sha256::digest(&hashed);
    let mut out = AUTOMERGE_MAGIC.to_vec();
    out.extend_from_slice(&h[..4]);
    out.extend_from_slice(&hashed);
    out
}

fn unseal(bytes: &[u8]) -> (u8, Vec<u8>) {
    assert_eq!(&bytes[..4], &AUTOMERGE_MAGIC);
    let typ = bytes[8];
    let (len, n) = read_uleb(&bytes[9..]);
    let data = bytes[9 + n..9 + n + len as usize].to_vec();
    assert_eq!(9 + n + len as usize, bytes.len(), "one chunk");
    (typ, data)
}

fn automerge_saves() -> Vec<Vec<u8>> {
    let mut store = AutomergeStore::new();
    rich(&mut store);
    let first = store.as_autocommit_mut().save_nocompress();
    let mut doc = rich_document(Document::with_schema(schema()));
    let mut loaded = AutomergeStore::load(&doc.save().unwrap()).unwrap();
    let second = loaded.as_autocommit_mut().save_nocompress();
    let (typ, _) = unseal(&first);
    assert_eq!(
        seal(typ, &unseal(&first).1),
        first,
        "the seal is Automerge's"
    );
    vec![first, second]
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

fn yrs_seal(update: &[u8]) -> Vec<u8> {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in update {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut out = b"\0PFY\x01".to_vec();
    out.extend_from_slice(&hash.to_le_bytes());
    out.extend_from_slice(update);
    out
}

fn yrs_updates() -> Vec<Vec<u8>> {
    let mut store = YrsStore::new();
    rich(&mut store);
    let first = store.save().unwrap();
    let mut doc = rich_document(Document::with_store(Box::new(YrsStore::new()), schema()).unwrap());
    let second = doc.save().unwrap();
    for save in [&first, &second] {
        assert_eq!(yrs_seal(&save[13..]), *save, "the seal is the store's");
    }
    vec![first[13..].to_vec(), second[13..].to_vec()]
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

    use super::{YrsStore, rich_document, schema};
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
