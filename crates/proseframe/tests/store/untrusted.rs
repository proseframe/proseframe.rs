use automerge::ActorId;
use proseframe::adapter::store::PersistentStore;
use proseframe::adapter::store::{At, Entry, Expand, Kind, ObjectId, Segment, Side, Store};
use proseframe::model::{Annotation, BlockType, Document, Mark, MarkSpec, Schema, builtin};
use proseframe::store::automerge::AutomergeStore;
use proseframe::store::testing::Replicas;
use proseframe::store::testing::{layout, paragraph};
use proseframe::store::yrs::YrsStore;
use proseframe::store::{Cursor, Scalar, Value};

pub(crate) fn rich(store: &mut dyn Store) {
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

pub(crate) fn rich_document(mut doc: Document) -> Document {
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

pub(crate) fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    schema
}

pub(crate) fn exercise(s: &mut dyn Store) {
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

pub(crate) fn edit_as_document(store: Box<dyn Store>) -> Option<Document> {
    let mut doc = Document::open(store, schema()).ok()?;
    read_and_edit(&mut doc);
    Some(doc)
}

pub(crate) fn read_and_edit(doc: &mut Document) {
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
    doc.verify_cache()
        .expect("the document agrees with its store");
}

pub(crate) fn note() -> Vec<u8> {
    let mut store = by(1, AutomergeStore::new());
    rich(&mut store);
    store.save().unwrap()
}

pub(crate) fn by(actor: u8, mut store: AutomergeStore) -> AutomergeStore {
    store
        .as_autocommit_mut()
        .set_actor(ActorId::from(vec![actor; 16]));
    store
}

pub(crate) const UPSTREAM: &[(&str, &str)] = &[
    ("MissingOps", "op_set2/change/collector.rs"),
    ("MissingDep", "op_set2/change/collector.rs"),
    ("a save: ", "error inflating document chunk ops"),
];

pub(crate) fn is_upstream(panic: &str) -> bool {
    UPSTREAM
        .iter()
        .any(|(message, file)| panic.contains(message) && panic.contains(file))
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

pub(crate) const AUTOMERGE_MAGIC: [u8; 4] = [0x85, 0x6f, 0x4a, 0x83];

pub(crate) fn uleb(mut n: u64, out: &mut Vec<u8>) {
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

pub(crate) fn read_uleb(b: &[u8]) -> (u64, usize) {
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

pub(crate) fn seal(typ: u8, data: &[u8]) -> Vec<u8> {
    let mut hashed = vec![typ];
    uleb(data.len() as u64, &mut hashed);
    hashed.extend_from_slice(data);
    let h = sha256::digest(&hashed);
    let mut out = AUTOMERGE_MAGIC.to_vec();
    out.extend_from_slice(&h[..4]);
    out.extend_from_slice(&hashed);
    out
}

pub(crate) fn unseal(bytes: &[u8]) -> (u8, Vec<u8>) {
    assert_eq!(&bytes[..4], &AUTOMERGE_MAGIC);
    let typ = bytes[8];
    let (len, n) = read_uleb(&bytes[9..]);
    let data = bytes[9 + n..9 + n + len as usize].to_vec();
    assert_eq!(9 + n + len as usize, bytes.len(), "one chunk");
    (typ, data)
}

pub(crate) fn automerge_saves() -> Vec<Vec<u8>> {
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

pub(crate) fn yrs_seal(update: &[u8]) -> Vec<u8> {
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

pub(crate) fn yrs_updates() -> Vec<Vec<u8>> {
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
