use proseframe::adapter::store::{
    At, Entry, Kind, ObjectId, PatchAction, PathKey, Segment, Side, Store,
};
use proseframe::adapter::store::{PersistentStore, ReplicatedStore};
use proseframe::store::automerge::AutomergeStore;
use proseframe::store::testing::Replicas;
use proseframe::store::testing::{layout, paragraph, text};
use proseframe::store::{MemoryStore, Scalar, StoreError};

#[test]
fn a_saved_document_loads_with_the_same_ids() {
    let mut store = AutomergeStore::new();
    layout(&mut store);
    let ids = store.insert_text(1, "héllo😀").unwrap();
    let bytes = store.save().unwrap();
    let loaded = AutomergeStore::load(&bytes).unwrap();
    assert_eq!(loaded.spans(), store.spans());
    assert_eq!(loaded.element_ids(1..7), ids);
    assert_eq!(loaded.len(), 7, "positions are code points after a load");
    assert!(AutomergeStore::load(b"not a document").is_err());
}

const CRAFTED_SAVES: [&[&str]; 3] = [
    &[
        "856f4a837f99bece0094040110bfffaa54968e8aa0a29ebdf1fa943a0a01fbc4072cea7bc2531602b971ab294a105f3e",
        "f7599f6ffce10f41d4c731b037f20701020302130423024004430356021001040213110c131f155e2102232a34064228",
        "562f5743800108810102830103940105a5011a830003017d082b0203007f0002017e0001030700042f00000420027e03",
        "04030503167f17022b022e022f00051f00000a7f0000037f0000047400050004010001000100010009017f040a010009",
        "7e5c2c00027e54317c07636f6e74656e74026964046d657461076f626a65637473002077047472656504726f77730561",
        "7474727307706172656e7473047479706505617474727307706172656e74730474797065056c6576656c00027e046465",
        "6570016b000233007d027f020201752064011f621f621b66196808017f040a017c04067d5b02017f0f02017c1a790102",
        "03010420090202027e040103007f070201790701070107010708017f000b0178070002000201000204017f0202017f00",
        "7e005603007f02021679001600169601160002167f2604167e46000b1605007f960102007f960102147b360014160064",
        "6f632d3168656c6c68747470733a2f2f786f2077c3b6726c6420f09f98807365636f6e64206c696e6570617261677261",
        "7068706172616772617068020174776f036107007d010001290002007e34010a0103012400057f04626f6c6400027f04",
        "626f6c6400037f046c696e6b002602",
    ],
    &[
        "856f4a830f389dd60094040110bfffaa54968e8aa0a29ebdf1fa943a0a01fbc4072cea7bc2531602b971ab294a105f3e",
        "f7599f6ffce10f41d4c731b037f20701020302130423024004430356021001040213110c131f155e2102232a34064228",
        "562f5743800108810102830103940105a5011a030003017d082b0203007f0002017e0801030700042f00000420027e03",
        "04030503167f17022b022e022f00051f00000a7f0000037f0000047400050004010001000100010009017f040a010009",
        "7e5c2c00027e54317c07636f6e74656e74026964046d657461076f626a65637473002077047472656504726f77730561",
        "7474727307706172656e7473047479706505617474727307706172656e74730474797065056c6576656c00027e046465",
        "6570016b000233007d027f020201752064011f621f621b66196808017f040a017c04067d5b02017f0f02017c1a790102",
        "03010420090202027e040103007f070201790701070107010708017f000b0178070002000201000204017f0202017f00",
        "7e005603007f02021679001600169601160002167f2604167e46000b1605007f960102007f960102147b360014160064",
        "6f632d3168656c6c68747470733a2f2f786f2077c3b6726c6420f09f98807365636f6e64206c696e6570617261677261",
        "7068706172616772617068020174776f036107007d010001290002007e34010a0103012400057f04626f6c6400027f04",
        "626f6c6400037f046c696e6b002602",
    ],
    &[
        "856f4a837c999f2d0094040110bfffaa54968e8aa0a29ebdf1fa943a0a01fbc4072cea7bc2531602b971ab294a105f3e",
        "f7599f6ffce10f41d4c731b037f20701020302130423024004430356021001040213110c131f155e2102232a34064228",
        "562f5743800108810102830103940105a5011a030003017d082b0203007f0002017e0001030700042f00000420027e03",
        "04030503167f17022b022e022f00051f00000a7f0000037f0000047400050004010001000100010009017f040a010009",
        "7e5c2c00027e54317c07636f6e74656e74026964046d657461076f626a65637473002077047472656504726f77730561",
        "7474727307706172656e7473047479706505617474727307706172656e74730474797065056c6576656c00027e046465",
        "6570016b000233007d037f020201752064011f621f621b66196808017f040a017c04067d5b02017f0f02017c1a790102",
        "03010420090202027e040103007f070201790701070107010708017f000b0178070002000201000204017f0202017f00",
        "7e005603007f02021679001600169601160002167f2604167e46000b1605007f960102007f960102147b360014160064",
        "6f632d3168656c6c68747470733a2f2f786f2077c3b6726c6420f09f98807365636f6e64206c696e6570617261677261",
        "7068706172616772617068020174776f036107007d010001290002007e34010a0103012400057f04626f6c6400027f04",
        "626f6c6400037f046c696e6b002602",
    ],
];

#[test]
fn bytes_that_are_no_document_load_as_invalid_data() {
    let mut store = AutomergeStore::new();
    layout(&mut store);
    store.insert_text(1, "some text").unwrap();
    let saved = store.save().unwrap();
    let mut inputs: Vec<Vec<u8>> = vec![b"not a document".to_vec()];
    inputs.extend((1..saved.len()).map(|cut| saved[..cut].to_vec()));
    inputs.extend(CRAFTED_SAVES.iter().map(|parts| crate::saves::unhex(parts)));
    for bytes in inputs {
        match AutomergeStore::load(&bytes) {
            Err(StoreError::InvalidData(_)) => {}
            other => panic!("{} bytes loaded as {:?}", bytes.len(), other.map(|_| ())),
        }
    }
    assert!(AutomergeStore::load(&saved).is_ok());
}

#[test]
fn a_cursor_naming_an_op_that_is_no_element_is_refused() {
    use proseframe::adapter::store::{ElementId, Expand};
    use proseframe::store::Cursor;
    let mut store = AutomergeStore::new();
    let l = layout(&mut store);
    store.insert_text(1, "abcd").unwrap();
    store.insert_block(3, &paragraph()).unwrap();
    store
        .mark(1..4, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.put(&l.meta, "title", Scalar::from("t")).unwrap();
    let rows = store.put_object(&l.objects, "rows", Kind::List).unwrap();
    store.list_insert(&rows, 0, Scalar::Int(1)).unwrap();
    let elements = store.element_ids(0..store.len());
    store.commit();
    store.delete(5, 1).unwrap();
    let v = store.version();
    store.insert_text(1, "x").unwrap();
    let mut elements: Vec<String> = elements.iter().map(|e| e.to_string()).collect();
    elements.push(store.element_ids(1..2)[0].to_string());
    let actor = store.actor();
    let mut refused = 0;
    for counter in 0..64 {
        let id = format!("{counter}@{actor}");
        for side in [Side::After, Side::Before] {
            let c = Cursor::At(ElementId::from(id.as_str()), side);
            let now = store.position(&c);
            if elements.contains(&id) {
                assert!(now.is_ok(), "{c:?}, an element: {now:?}");
                continue;
            }
            assert!(
                matches!(now, Err(StoreError::InvalidCursor(_))),
                "{c:?}: {now:?}"
            );
            assert!(matches!(
                store.position_at_version(&c, &v),
                Err(StoreError::InvalidCursor(_))
            ));
            refused += 1;
        }
    }
    assert!(refused > 40, "the probe met ops that are no elements");
}

#[test]
fn merge_takes_the_other_replicas_changes_and_refuses_other_stores() {
    let mut a = AutomergeStore::new();
    layout(&mut a);
    a.insert_text(1, "one").unwrap();
    let mut b = a.fork().unwrap();
    b.insert_text(4, " two").unwrap();
    a.insert_text(1, ">").unwrap();
    a.begin_log();
    a.merge(&mut *b).unwrap();
    let patches = a.take_patches();
    assert_eq!(text(&a), "\u{fffc}>one two");
    assert!(patches.iter().any(|p| matches!(
        &p.action,
        PatchAction::SpliceText { index: 5, text, .. } if text == " two"
    )));
    let mut memory = MemoryStore::new();
    assert!(matches!(a.merge(&mut memory), Err(StoreError::Mismatch(_))));
}

#[test]
fn concurrent_puts_read_back_winner_first_and_patch_as_a_conflict() {
    let mut a = AutomergeStore::new();
    let l = layout(&mut a);
    let mut b = a.fork().unwrap();
    a.put(&l.meta, "k", Scalar::from("a")).unwrap();
    b.put(&l.meta, "k", Scalar::from("b")).unwrap();
    b.commit();
    a.begin_log();
    a.merge(&mut *b).unwrap();
    let patches = a.take_patches();
    let all = a.get_all(&l.meta, At::Key("k"));
    assert_eq!(all.len(), 2);
    assert_eq!(
        Some(all[0].clone()),
        a.get(&l.meta, At::Key("k")),
        "the winner first"
    );
    assert!(
        patches.iter().any(|p| p.obj == l.meta
            && matches!(&p.action,
                PatchAction::Conflict { key } | PatchAction::PutMap { key, .. } if key == "k")),
        "{patches:?}"
    );
}

fn list_items(
    store: &dyn Store,
    list: &ObjectId,
) -> Vec<(Entry, proseframe::adapter::store::ElementId)> {
    store
        .list_ids(list)
        .into_iter()
        .enumerate()
        .map(|(i, id)| (store.get(list, At::Index(i)).unwrap(), id))
        .collect()
}

fn replay(
    mut items: Vec<(Entry, proseframe::adapter::store::ElementId)>,
    list: &ObjectId,
    patches: &[proseframe::adapter::store::Patch],
) -> Vec<(Entry, proseframe::adapter::store::ElementId)> {
    for p in patches.iter().filter(|p| p.obj == *list) {
        match &p.action {
            PatchAction::DeleteSeq { index, len } => {
                items.drain(*index..*index + *len);
            }
            PatchAction::Insert { index, values } => {
                items.splice(*index..*index, values.iter().cloned());
            }
            other => panic!("not a list patch: {other:?}"),
        }
    }
    items
}

#[test]
fn a_list_increment_patches_as_the_element_read_again() {
    use automerge::transaction::Transactable;
    use automerge::{ObjType, ROOT, ScalarValue};

    let mut a = AutomergeStore::new();
    layout(&mut a);
    let doc = a.as_autocommit_mut();
    let raw = doc.put_object(ROOT, "tally", ObjType::List).unwrap();
    doc.insert(&raw, 0, "first").unwrap();
    doc.insert(&raw, 1, ScalarValue::counter(1)).unwrap();
    a.commit();
    let list = ObjectId::from(raw.to_string());
    let counter = a.list_ids(&list)[1].clone();

    let mut b = AutomergeStore::from_autocommit(a.as_autocommit_mut().fork());
    b.as_autocommit_mut().increment(&raw, 1, 4).unwrap();
    b.commit();
    let before = list_items(&a, &list);
    a.begin_log();
    a.merge(&mut b).unwrap();
    let patches = a.take_patches();
    let on_list: Vec<_> = patches.iter().filter(|p| p.obj == list).collect();
    assert_eq!(on_list.len(), 2, "{patches:?}");
    assert_eq!(
        on_list[0].action,
        PatchAction::DeleteSeq { index: 1, len: 1 }
    );
    assert_eq!(
        on_list[1].action,
        PatchAction::Insert {
            index: 1,
            values: vec![(Entry::Scalar(Scalar::Counter(5)), counter.clone())],
        }
    );
    assert_eq!(
        on_list[1].path,
        vec![(ObjectId::root(), PathKey::Key("tally".into()))],
        "routed by its path, as any change in the list"
    );
    assert_eq!(replay(before, &list, &patches), list_items(&a, &list));

    let before = list_items(&a, &list);
    a.begin_log();
    let doc = a.as_autocommit_mut();
    doc.increment(&raw, 1, 10).unwrap();
    doc.insert(&raw, 0, "zeroth").unwrap();
    let patches = a.take_patches();
    let after = list_items(&a, &list);
    assert_eq!(after[2], (Entry::Scalar(Scalar::Counter(15)), counter));
    assert_eq!(replay(before, &list, &patches), after, "{patches:?}");

    let before = list_items(&a, &list);
    a.begin_log();
    let doc = a.as_autocommit_mut();
    doc.increment(&raw, 2, 1).unwrap();
    doc.delete(&raw, 2).unwrap();
    let patches = a.take_patches();
    assert_eq!(
        replay(before, &list, &patches),
        list_items(&a, &list),
        "{patches:?}"
    );
}

fn shape(store: &dyn Store) -> Vec<(Option<String>, proseframe::adapter::store::MarkSet)> {
    store
        .spans()
        .into_iter()
        .map(|span| match span {
            Segment::Block { marks, .. } => (None, marks),
            Segment::Text { text, marks } => (Some(text), marks),
        })
        .collect()
}

#[test]
fn marker_marks_agree_with_the_memory_store_and_with_get_marks() {
    let mut am = AutomergeStore::new();
    let mut mem = MemoryStore::new();
    let mut seed: u64 = 0x5EED_0F00_0003;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let stores: [&mut dyn Store; 2] = [&mut am, &mut mem];
    let [am, mem] = stores;
    layout(am);
    layout(mem);
    for _ in 0..40 {
        let at = 1 + next(am.len());
        if next(3) == 0 {
            am.insert_block(at, &paragraph()).unwrap();
            mem.insert_block(at, &paragraph()).unwrap();
        } else {
            am.insert_text(at, "word ").unwrap();
            mem.insert_text(at, "word ").unwrap();
        }
    }
    am.commit();
    mem.commit();
    let names = ["bold", "hl", "code:1"];
    for step in 0..60 {
        let len = am.len();
        let start = next(len);
        let end = (start + 1 + next(12)).min(len);
        let name = names[next(names.len())];
        let value = match next(4) {
            0 => None,
            v => Some(Scalar::Int(v as i64)),
        };
        for store in [&mut *am, &mut *mem] {
            store
                .mark(
                    start..end,
                    name,
                    value.clone(),
                    proseframe::adapter::store::Expand::After,
                )
                .unwrap();
            store.commit();
        }
        if step % 15 == 14 {
            let at = 1 + next(len - 1);
            let n = (1 + next(4)).min(len - at);
            am.delete(at, n).unwrap();
            mem.delete(at, n).unwrap();
            am.commit();
            mem.commit();
        }
        assert_eq!(shape(am), shape(mem), "after step {step}");
    }
    let loaded = AutomergeStore::load(&am.save().unwrap()).unwrap();
    assert_eq!(shape(&loaded), shape(mem), "after a save and load");
    let mut marked = 0;
    for store in [&*am as &dyn Store, &loaded, &*mem] {
        let mut pos = 0;
        for span in store.spans() {
            if let Segment::Block { marks, .. } = &span {
                assert_eq!(marks, &store.marks_at(pos), "the marker at {pos}");
                marked += usize::from(!marks.is_empty());
            }
            pos += span.len();
        }
    }
    assert!(marked > 0, "no marker was marked; the test proves nothing");
}

#[test]
fn a_long_run_is_scanned_and_agrees_with_one_get_each() {
    let mut store = AutomergeStore::new();
    layout(&mut store);
    let body: String = "abcdefghij".repeat(300);
    let ids = store.insert_text(1, &body).unwrap();
    store
        .mark(
            5..2000,
            "bold",
            Some(Scalar::Bool(true)),
            proseframe::adapter::store::Expand::After,
        )
        .unwrap();
    store
        .mark(
            100..200,
            "bold",
            None,
            proseframe::adapter::store::Expand::After,
        )
        .unwrap();
    store.insert_block(1500, &paragraph()).unwrap();
    let scanned = store.element_ids(0..store.len());
    assert_eq!(scanned.len(), store.len());
    let one_by_one: Vec<_> = (0..store.len())
        .map(|p| store.element_at(p).unwrap().1)
        .collect();
    assert_eq!(scanned, one_by_one);
    assert_eq!(&scanned[1..1500], &ids[..1499]);
}

#[test]
fn a_long_run_far_into_a_text_agrees_with_one_get_each() {
    let mut store = AutomergeStore::new();
    layout(&mut store);
    store.insert_text(1, &"abcdefghij".repeat(6000)).unwrap();
    let far = store.len() - 1500..store.len();
    let one_by_one: Vec<_> = far
        .clone()
        .map(|p| store.element_at(p).unwrap().1)
        .collect();
    assert_eq!(store.element_ids(far), one_by_one);
}

#[test]
fn the_model_fixture_reads_through_the_socket() {
    let bytes = std::fs::read(format!(
        "{}/../../fixtures/documents/article.automerge",
        std::env::var("CARGO_MANIFEST_DIR").unwrap()
    ))
    .unwrap();
    let mut store = AutomergeStore::load(&bytes).unwrap();
    let content = store.root("content").expect("a content sequence");
    assert_eq!(store.object_kind(&content), Some(Kind::Text));
    let spans = store.spans();
    let len: usize = spans.iter().map(Segment::len).sum();
    assert_eq!(len, store.len());
    let mut pos = 0;
    for span in &spans {
        if let Segment::Block { id, map, .. } = span {
            assert_eq!(store.element_at(pos).unwrap().1, id.as_element());
            assert_eq!(
                store.hydrate(id),
                Ok(proseframe::store::Value::Map(map.clone()))
            );
            let path = store.path_of(id).unwrap();
            assert_eq!(path.last().unwrap().0, content);
        }
        pos += span.len();
    }
    assert!(matches!(
        store.get(&ObjectId::root(), At::Key("id")),
        Some(Entry::Scalar(Scalar::Str(_)))
    ));
    let c = store.cursor_at(3, Side::After).unwrap();
    assert_eq!(store.position(&c), Ok(3));
    let v = store.version();
    assert_eq!(store.position_at_version(&c, &v), Ok(3));
}

#[test]
fn a_nested_text_in_a_marker_costs_spans_only_its_own_key() {
    use automerge::transaction::Transactable;
    use automerge::{ObjType, ROOT, ReadDoc};
    let mut s = AutomergeStore::new();
    layout(&mut s);
    s.insert_text(1, "hi").unwrap();
    s.commit();
    {
        let doc = s.as_autocommit_mut();
        let (_, content) = doc.get(ROOT, "content").unwrap().unwrap();
        let (_, marker) = doc.get(&content, 0).unwrap().unwrap();
        doc.put_object(&marker, "caption", ObjType::Text).unwrap();
        doc.put(&marker, "kept", "yes").unwrap();
    }
    s.commit();
    let spans = s.spans();
    let Segment::Block { map, .. } = &spans[0] else {
        panic!("a marker first")
    };
    assert_eq!(
        map.get("type"),
        Some(&proseframe::store::Value::from("paragraph"))
    );
    assert_eq!(
        map.get("kept"),
        Some(&proseframe::store::Value::from("yes"))
    );
    assert!(!map.contains_key("caption"));
}

#[test]
fn a_document_nested_deeper_than_a_store_writes_one_is_refused() {
    use automerge::transaction::Transactable;
    crate::saves::the_deepest_object_a_store_writes_survives_a_save_and_a_load(
        Box::new(AutomergeStore::new()),
        |bytes| Box::new(AutomergeStore::load(bytes).unwrap()),
    );

    let mut doc = automerge::AutoCommit::new();
    let mut at = doc
        .put_object(automerge::ROOT, "objects", automerge::ObjType::Map)
        .unwrap();
    for _ in 0..5_000 {
        at = doc.put_object(&at, "in", automerge::ObjType::Map).unwrap();
    }
    assert!(matches!(
        AutomergeStore::load(&doc.save()),
        Err(StoreError::InvalidData(_))
    ));
}

#[test]
fn a_field_text_survives_a_save_and_a_load_with_its_ids_and_cursors() {
    crate::saves::a_field_text_survives_a_save_and_a_load_with_its_ids_and_cursors(
        Box::new(AutomergeStore::new()),
        |bytes| Box::new(AutomergeStore::load(bytes).unwrap()),
    );
}

#[test]
fn a_field_another_writer_made_reads_and_merges_through_the_model() {
    use automerge::transaction::Transactable;
    use automerge::{ObjType, ROOT, ReadDoc};
    use proseframe::model::{Document, ObjectValue, Schema};
    let mut doc = Document::with_store(Box::new(AutomergeStore::new()), Schema::builtin()).unwrap();
    doc.create_object("card:1").unwrap();
    let saved = doc.save().unwrap();
    let mut raw = AutomergeStore::load(&saved).unwrap().into_inner();
    let (_, objects) = raw.get(ROOT, "objects").unwrap().unwrap();
    let (_, side) = raw.get(&objects, "card:1").unwrap().unwrap();
    let label = raw.put_object(&side, "label", ObjType::Text).unwrap();
    raw.splice_text(&label, 0, 0, "caption").unwrap();
    raw.commit();
    let mut peer_raw = raw.fork();
    peer_raw.splice_text(&label, 0, 0, "A ").unwrap();
    peer_raw.commit();

    let mut doc = Document::open(
        Box::new(AutomergeStore::from_autocommit(raw)),
        Schema::builtin(),
    )
    .unwrap();
    assert_eq!(
        doc.object_get(&["card:1", "label"]),
        Some(ObjectValue::Text("caption".into()))
    );
    let mut peer = Document::open(
        Box::new(AutomergeStore::from_autocommit(peer_raw)),
        Schema::builtin(),
    )
    .unwrap();
    let len = doc.len();
    doc.take_changes();
    doc.merge(&mut peer).unwrap();
    let changes = doc.take_changes();
    assert_eq!(doc.len(), len);
    assert!(
        changes
            .iter()
            .any(|c| c.objects.named() == ["card:1".to_owned()] && !c.structure_changed),
        "{changes:?}"
    );
    let field = proseframe::model::AttrRef::object("card:1", "label");
    assert_eq!(doc.text_attr(&field), "A caption");
    assert!(doc.remove_object("card:1").unwrap());
    assert!(!doc.has_text_attr(&field));
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text_attr(&field), "A caption");
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    Changes,
    AnAuthor,
    AChangeThatWaitsForAnother,
}

#[test]
fn an_edit_abandoned_after_part_of_it_was_read_leaves_the_store_as_it_was() {
    for held in [
        Held::Changes,
        Held::AnAuthor,
        Held::AChangeThatWaitsForAnother,
    ] {
        let mut store = AutomergeStore::new();
        layout(&mut store);
        if held == Held::AnAuthor {
            store.set_store_author(Some(b"someone"));
        }
        store.insert_text(1, "calm water").unwrap();
        let shared = store.version();
        let mut peer = AutomergeStore::load(&store.save().unwrap()).unwrap();
        peer.insert_text(1, "very ").unwrap();
        let first = peer.save_since(&shared).unwrap();
        let after_first = peer.version();
        peer.insert_text(1, "still ").unwrap();
        let second = peer.save_since(&after_first).unwrap();
        if held == Held::AChangeThatWaitsForAnother {
            store.receive(&second).unwrap();
        }
        let whole = |store: &mut AutomergeStore| {
            (
                store.spans(),
                store.element_ids(0..store.len()),
                store.actor(),
                store.waiting(),
                store.version(),
            )
        };
        let before = whole(&mut store);

        store.insert_text(1, "x").unwrap();
        store.begin_log();
        store.delete(3, 4).unwrap();
        store.take_patches();
        store.begin_log();
        store.insert_text(3, "y").unwrap();
        store.abandon();
        assert_eq!(whole(&mut store), before, "{held:?}");

        store.insert_text(store.len(), " now").unwrap();
        store.receive(&first).unwrap();
        store.receive(&second).unwrap();
        let mut loaded = AutomergeStore::load(&store.save().unwrap()).unwrap();
        assert_eq!(loaded.spans(), store.spans(), "{held:?}");
        assert!(!loaded.waiting(), "{held:?}");
        assert!(
            text(&store).contains("still very calm water now"),
            "{held:?}"
        );
    }
}
