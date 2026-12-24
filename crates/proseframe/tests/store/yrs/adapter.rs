use crate::isolated;

use proseframe::adapter::store::{At, Expand, MarkSet, Store};
use proseframe::adapter::store::{PersistentStore, ReplicatedStore};
use proseframe::store::testing::Replicas;
use proseframe::store::testing::{effective, layout, paragraph, text};
use proseframe::store::yrs::YrsStore;
use proseframe::store::{Scalar, StoreError};
use yrs::updates::decoder::Decode;
use yrs::{
    Any, Array, ArrayPrelim, Doc, Map as _, MapPrelim, MapRef, OffsetKind, Options, Out, ReadTxn,
    StateVector, Text, TextPrelim, Transact, Transaction, TransactionMut, Update,
};

#[test]
fn save_and_load_round_trip() {
    let mut a = YrsStore::new();
    let l = layout(&mut a);
    a.insert_text(1, "hi 😀").unwrap();
    a.mark(1..3, "link", Some(Scalar::from("u")), Expand::None)
        .unwrap();
    for (i, s) in [
        Scalar::Int(1 << 40),
        Scalar::Uint(u64::MAX),
        Scalar::F64(2.0),
        Scalar::Counter(-3),
        Scalar::Timestamp(9),
        Scalar::Bytes(vec![0, 1]),
    ]
    .into_iter()
    .enumerate()
    {
        a.put(&l.meta, &format!("k{i}"), s).unwrap();
    }
    let bytes = a.save().unwrap();
    let mut b = YrsStore::load(&bytes).unwrap();
    assert_ne!(b.actor(), a.actor());
    assert_eq!(b.spans(), a.spans());
    assert_eq!(b.hydrate(&l.meta), a.hydrate(&l.meta));
    b.insert_text(3, "!").unwrap();
    assert_eq!(effective(&b.marks_at(3)), MarkSet::new());
}

fn rich() -> YrsStore {
    let mut s = YrsStore::new();
    let l = layout(&mut s);
    s.insert_text(1, "hello wörld 😀").unwrap();
    let n = s.len();
    s.insert_block(n, &paragraph()).unwrap();
    s.insert_text(s.len(), "second line").unwrap();
    s.mark(1..6, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    let rows = s
        .put_object(&l.objects, "rows", proseframe::adapter::store::Kind::List)
        .unwrap();
    s.list_insert(&rows, 0, Scalar::Int(1)).unwrap();
    s.commit();
    s
}

fn bare_update(store: &mut YrsStore) -> Vec<u8> {
    store.save().unwrap()[13..].to_vec()
}

fn raw_doc(store: &mut YrsStore) -> Doc {
    let doc = Doc::new();
    doc.transact_mut()
        .apply_update(Update::decode_v1(&bare_update(store)).unwrap())
        .unwrap();
    doc
}

fn encode(doc: &Doc) -> Vec<u8> {
    doc.transact()
        .encode_state_as_update_v1(&StateVector::default())
}

#[test]
fn a_damaged_save_is_refused() {
    let mut store = rich();
    let saved = store.save().unwrap();
    assert_eq!(
        text(&YrsStore::load(&saved).unwrap()),
        text(&store),
        "the save itself loads"
    );
    for i in 4..saved.len() {
        for bit in [0, 3, 7] {
            let mut damaged = saved.clone();
            damaged[i] ^= 1 << bit;
            assert!(
                matches!(YrsStore::load(&damaged), Err(StoreError::InvalidData(_))),
                "byte {i}, bit {bit}"
            );
        }
    }
    for cut in 4..saved.len() {
        assert!(
            matches!(
                YrsStore::load(&saved[..cut]),
                Err(StoreError::InvalidData(_))
            ),
            "cut at {cut}"
        );
    }
}

#[test]
fn a_bare_yjs_update_loads() {
    let mut store = rich();
    let bare = bare_update(&mut store);
    let loaded = YrsStore::load(&bare).unwrap();
    assert_eq!(text(&loaded), text(&store));
    assert_eq!(loaded.spans(), store.spans());
}

#[test]
fn an_update_that_retypes_the_text_as_an_array_is_refused() {
    isolated::run_ignored_test(module_path!(), "retyped_text_body").unwrap();
}

#[test]
#[ignore = "run by an_update_that_retypes_the_text_as_an_array_is_refused, in a child process"]
fn retyped_text_body() {
    let bytes = crate::saves::unhex(RETYPED_TEXT);
    assert!(matches!(
        YrsStore::load(&bytes),
        Err(StoreError::InvalidData(_))
    ));
}

#[test]
fn an_embed_other_than_a_marker_reads_as_one_object_replacement_character() {
    let mut store = rich();
    let doc = raw_doc(&mut store);
    let root = doc.get_or_insert_map("root");
    {
        let mut txn = doc.transact_mut();
        let Some(Out::YText(t)) = root.get(&txn, "content") else {
            panic!("no content text");
        };
        let mut image = std::collections::HashMap::new();
        image.insert("src".to_owned(), Any::from("x.png"));
        t.insert_embed(&mut txn, 2, Any::from(image));
        t.insert_embed(&mut txn, 4, ArrayPrelim::default());
        t.insert_embed(&mut txn, 5, MapPrelim::default());
    }
    let mut loaded = YrsStore::load(&encode(&doc)).unwrap();
    assert!(
        text(&loaded).starts_with("\u{fffc}h\u{fffc}e\u{fffc}\u{fffc}llo"),
        "{:?}",
        text(&loaded)
    );
    loaded.insert_text(3, "X").unwrap();
    loaded.delete(2, 1).unwrap();
    loaded
        .mark(1..5, "em", Some(Scalar::Bool(true)), Expand::None)
        .unwrap();
    loaded.commit();
    let again = YrsStore::load(&loaded.save().unwrap()).unwrap();
    assert_eq!(text(&again), text(&loaded));
    loaded.delete(1, loaded.len() - 1).unwrap();
    assert_eq!(text(&loaded), "\u{fffc}");
}

#[test]
fn a_text_holding_an_embedded_string_is_refused() {
    let mut store = rich();
    let doc = raw_doc(&mut store);
    let root = doc.get_or_insert_map("root");
    {
        let mut txn = doc.transact_mut();
        let Some(Out::YText(t)) = root.get(&txn, "content") else {
            panic!("no content text");
        };
        t.insert_embed(&mut txn, 1, Any::from("an image"));
    }
    assert!(matches!(
        YrsStore::load(&encode(&doc)),
        Err(StoreError::InvalidData(_))
    ));
}

#[test]
fn an_update_whose_items_do_not_fit_their_types_is_refused() {
    let doc = Doc::new();
    let root = doc.get_or_insert_map("root");
    {
        let mut txn = doc.transact_mut();
        root.insert(&mut txn, "list", ArrayPrelim::from([1, 2, 3]));
    }
    let fine = encode(&doc);
    assert!(YrsStore::load(&fine).is_ok(), "the well-formed update");
    let refused = |update: &Doc| {
        matches!(
            YrsStore::load(&encode(update)),
            Err(StoreError::InvalidData(_))
        )
    };
    let as_list = Doc::new();
    {
        let arr = as_list.get_or_insert_array("root");
        let mut txn = as_list.transact_mut();
        arr.push_back(&mut txn, 1);
    }
    assert!(refused(&as_list), "list elements in the root map");
}

#[test]
fn an_update_naming_a_client_wider_than_53_bits_is_refused() {
    let wide = "808080808080808010";
    let gc_block = crate::saves::unhex(&["0101", wide, "00", "0001", "00"]);
    let deleted = crate::saves::unhex(&["00", "01", wide, "01", "00", "01"]);
    let narrow = crate::saves::unhex(&["0101", "05", "00", "0001", "00"]);
    assert!(
        YrsStore::load(&narrow).is_ok(),
        "the same block of client 5"
    );
    for update in [gc_block, deleted] {
        assert!(matches!(
            YrsStore::load(&update),
            Err(StoreError::InvalidData(_))
        ));
    }
}

const RETYPED_TEXT: &[&str] = &[
    "01229b92caee0a00280104726f6f74026964017705646f632d31270104726f6f7407636f6e74656e7400270104726f6f",
    "740c6170706c69636174696f6e7301270104726f6f74046d65746101270104726f6f74076f626a656374730107009b92",
    "caee0a010127009b92caee0a050561747472730127009b92caee0a0507706172656e74730028009b92caee0a05047479",
    "7065017709706172616772617068849b92caee0a050168849b92caee0a090165849b92caee0a0a016c849b92caee0a0b",
    "016c849b92caee0a0c016f849b92caee0a0d0c2077c3b6726c6420f09f9880879b92caee0a160127009b92caee0a1705",
    "61747472730127009b92caee0a1707706172656e74730028009b92caee0a170474797065017709706172616772617068",
    "849b92caee0a170b7365636f6e64206c696e65c69b92caee0a059b92caee0a0904626f6c64127b2265223a2261222c22",
    "76223a747275657dc69b92caee0a0d9b92caee0a0e04626f6c64046e756c6cc69b92caee0a0c9b92caee0a0d046c696e",
    "6b197b2265223a226e222c2276223a2268747470733a2f2f78227d869b92caee0a25046c696e6b046e756c6cc69b92ca",
    "ee0a0a9b92caee0a0b04626f6c64127b2263223a747275652c2265223a2261227dc69b92caee0a0b9b92caee0a0c0462",
    "6f6c64127b2265223a2261222c2276223a747275657d27009b92caee0a0404726f77730008009b92caee0a2c027d0177",
    "0374776f27009b92caee0a0304747265650127009b92caee0a2f04646565700008009b92caee0a3001770161879b92ca",
    "ee0a310128009b92caee0a2f016b017d0328009b92caee0a18056c6576656c017d02019b92caee0a020a022a02",
];

#[test]
fn a_nested_text_in_a_marker_costs_spans_only_its_own_key() {
    use yrs::types::text::YChange;
    let mut store = YrsStore::new();
    layout(&mut store);
    store.insert_text(1, "hi").unwrap();
    let doc = raw_doc(&mut store);
    let root = doc.get_or_insert_map("root");
    {
        let mut txn = doc.transact_mut();
        let Some(Out::YText(t)) = root.get(&txn, "content") else {
            panic!("no content text");
        };
        let marker = t
            .diff(&txn, YChange::identity)
            .into_iter()
            .find_map(|d| match d.insert {
                Out::YMap(m) => Some(m),
                _ => None,
            })
            .expect("a marker");
        marker.insert(&mut txn, "caption", TextPrelim::new("cap"));
    }
    let loaded = YrsStore::load(&encode(&doc)).unwrap();
    let spans = loaded.spans();
    let proseframe::adapter::store::Segment::Block { map, .. } = &spans[0] else {
        panic!("a marker first")
    };
    assert_eq!(
        map.get("type"),
        Some(&proseframe::store::Value::from("paragraph"))
    );
    assert!(!map.contains_key("caption"));
}

#[test]
fn a_document_nested_deeper_than_a_store_writes_one_is_refused() {
    crate::saves::the_deepest_object_a_store_writes_survives_a_save_and_a_load(
        Box::new(YrsStore::new()),
        |bytes| Box::new(YrsStore::load(bytes).unwrap()),
    );

    let doc = Doc::new();
    let root = doc.get_or_insert_map("root");
    {
        let mut txn = doc.transact_mut();
        let mut at = root.insert(&mut txn, "objects", MapPrelim::default());
        for _ in 0..5_000 {
            at = at.insert(&mut txn, "in", MapPrelim::default());
        }
    }
    assert!(matches!(
        YrsStore::load(&encode(&doc)),
        Err(StoreError::InvalidData(_))
    ));
}

#[test]
fn a_field_text_survives_a_save_and_a_load_with_its_ids_and_cursors() {
    crate::saves::a_field_text_survives_a_save_and_a_load_with_its_ids_and_cursors(
        Box::new(YrsStore::new()),
        |bytes| Box::new(YrsStore::load(bytes).unwrap()),
    );
}

#[test]
fn two_replicas_making_one_field_keep_one_of_them() {
    let mut a = YrsStore::new();
    let l = layout(&mut a);
    let side = a
        .put_object(&l.objects, "card:1", proseframe::adapter::store::Kind::Map)
        .unwrap();
    a.commit();
    let mut b = a.fork().unwrap();
    let fa = a.text_object_create(&side, "label").unwrap();
    a.text_object_splice(&fa, 0, 0, "from a").unwrap();
    a.commit();
    let fb = b.text_object_create(&side, "label").unwrap();
    b.text_object_splice(&fb, 0, 0, "from b").unwrap();
    b.commit();
    a.merge(b.as_mut()).unwrap();
    b.merge(&mut a).unwrap();
    let kept = |s: &dyn Store| match s.get(&side, At::Key("label")) {
        Some(proseframe::adapter::store::Entry::Object(id, _)) => s.text_object_read(&id).unwrap(),
        other => panic!("{other:?}"),
    };
    assert_eq!(kept(&a), kept(b.as_ref()));
    assert!(["from a", "from b"].contains(&kept(&a).as_str()));
}

#[test]
fn a_peers_field_keystroke_merges_as_a_change_to_its_side_object() {
    use proseframe::model::{AttrRef, Document, ObjectValue, Schema};
    let mut doc = Document::with_store(Box::new(YrsStore::new()), Schema::builtin()).unwrap();
    doc.create_object("card:1").unwrap();
    doc.object_put_text(&["card:1", "label"], "caption")
        .unwrap();
    let mut peer = doc.fork().unwrap();
    let field = AttrRef::object("card:1", "label");
    peer.edit_text_attr(&field, &[proseframe::model::Splice::insert(0, "A ")])
        .unwrap();
    doc.take_changes();
    doc.merge(&mut peer).unwrap();
    let changes = doc.take_changes();
    assert_eq!(doc.text_attr(&field), "A caption");
    assert!(
        changes
            .iter()
            .all(|c| !c.structure_changed && c.objects.named() == ["card:1".to_owned()]),
        "{changes:?}"
    );

    let mut saved = YrsStore::load(&doc.save().unwrap()).unwrap();
    let raw = raw_doc(&mut saved);
    {
        let root = raw.get_or_insert_map("root");
        let mut txn = raw.transact_mut();
        let Some(Out::YMap(objects)) = root.get(&txn, "objects") else {
            panic!("objects");
        };
        let Some(Out::YMap(side)) = objects.get(&txn, "card:1") else {
            panic!("the side object");
        };
        side.insert(&mut txn, "alt", TextPrelim::new("alt text"));
    }
    let mut foreign = Document::open(
        Box::new(YrsStore::load(&encode(&raw)).unwrap()),
        Schema::builtin(),
    )
    .unwrap();
    assert_eq!(
        foreign.object_get(&["card:1", "alt"]),
        Some(ObjectValue::Text("alt text".into()))
    );
    assert!(foreign.remove_object("card:1").unwrap());
    assert!(foreign.undo().unwrap());
    assert_eq!(
        foreign.text_attr(&AttrRef::object("card:1", "alt")),
        "alt text"
    );
    assert_eq!(foreign.text_attr(&field), "A caption");
}

#[test]
fn a_deleted_list_items_cursor_answers_where_it_was_among_a_peers_items() {
    let mut a = YrsStore::new();
    let l = layout(&mut a);
    let rows = a
        .put_object(&l.objects, "rows", proseframe::adapter::store::Kind::List)
        .unwrap();
    for (i, item) in ["a", "d", "n"].into_iter().enumerate() {
        a.list_insert(&rows, i, Scalar::from(item)).unwrap();
    }
    a.commit();
    let d = proseframe::store::Cursor::after(&a.list_ids(&rows)[1]);
    let mut b = a.fork().unwrap();
    a.delete_key(&rows, At::Index(1)).unwrap();
    a.commit();
    b.list_insert(&rows, 2, Scalar::from("t")).unwrap();
    b.list_insert(&rows, 1, Scalar::from("s")).unwrap();
    b.commit();
    a.merge(&mut *b).unwrap();
    assert_eq!(a.list_ids(&rows).len(), 4);
    assert_eq!(
        a.list_position(&rows, &d),
        Ok(2),
        "after the s, before the t"
    );
}

#[test]
fn a_merge_that_replaces_the_sequence_logs_one_reset() {
    use proseframe::adapter::store::{Kind, ObjectId, Patch, PatchAction};
    let mut a = YrsStore::new();
    layout(&mut a);
    a.insert_text(1, "hello").unwrap();
    a.commit();
    let mut b = a.fork().unwrap();
    b.delete_key(&ObjectId::root(), At::Key("content")).unwrap();
    b.put_object(&ObjectId::root(), "content", Kind::Text)
        .unwrap();
    b.insert_text(0, "new").unwrap();
    b.commit();
    a.begin_log();
    a.merge(b.as_mut()).unwrap();
    a.insert_text(0, "x").unwrap();
    assert_eq!(
        a.take_patches(),
        vec![Patch {
            obj: ObjectId::root(),
            path: Vec::new(),
            action: PatchAction::Reset,
        }]
    );
    assert_eq!(text(&a), "xnew");
}

#[test]
fn a_key_a_peer_wrote_and_removed_within_one_merge_is_reported_removed() {
    use proseframe::adapter::store::{Kind, ObjectId, PatchAction};
    type Write = fn(&MapRef, &mut TransactionMut<'_>);
    let scalar: Write = |map, txn| {
        map.insert(txn, "k", 2);
    };
    let object: Write = |map, txn| {
        map.insert(txn, "k", MapPrelim::from([("inner", 2)]));
    };
    for (what, write) in [("a scalar", scalar), ("an object", object)] {
        for held_before in [true, false] {
            for collects in [true, false] {
                let case =
                    format!("{what}, key held before {held_before}, peer collects {collects}");
                let mut a = YrsStore::new();
                let l = layout(&mut a);
                a.insert_text(1, "hello").unwrap();
                let list = a.put_object(&l.objects, "list", Kind::List).unwrap();
                a.list_insert(&list, 0, Scalar::from("one")).unwrap();
                let map = a.put_object(&l.objects, "map", Kind::Map).unwrap();
                if held_before {
                    a.put(&map, "k", Scalar::from("old")).unwrap();
                    a.delete_key(&map, At::Key("k")).unwrap();
                }
                a.commit();

                let peer = Doc::with_options(Options {
                    skip_gc: !collects,
                    offset_kind: OffsetKind::Utf16,
                    ..Options::default()
                });
                let update = Update::decode_v1(&bare_update(&mut a)).unwrap();
                peer.transact_mut().apply_update(update).unwrap();
                let root = peer.get_or_insert_map("root");
                let at = |txn: &Transaction<'_>| {
                    let Some(Out::YMap(objects)) = root.get(txn, "objects") else {
                        panic!("objects");
                    };
                    let (map, list) = (objects.get(txn, "map"), objects.get(txn, "list"));
                    let (Some(Out::YMap(map)), Some(Out::YArray(list)), Some(Out::YText(text))) =
                        (map, list, root.get(txn, "content"))
                    else {
                        panic!("what a wrote");
                    };
                    (map, list, text)
                };
                let (peer_map, peer_list, peer_text) = at(&peer.transact());
                write(&peer_map, &mut peer.transact_mut());
                peer_list.push_back(&mut peer.transact_mut(), "two");
                let end = peer_text.len(&peer.transact());
                peer_text.insert(&mut peer.transact_mut(), end, "!");
                peer_map.remove(&mut peer.transact_mut(), "k");
                peer_list.remove(&mut peer.transact_mut(), 1);
                peer_text.remove_range(&mut peer.transact_mut(), end, 1);

                a.begin_log();
                a.merge(&mut YrsStore::load(&encode(&peer)).unwrap())
                    .unwrap();
                let removed: Vec<(ObjectId, String)> = a
                    .take_patches()
                    .into_iter()
                    .map(|patch| match patch.action {
                        PatchAction::DeleteMap { key } => (patch.obj, key),
                        other => panic!("{case}: {other:?}"),
                    })
                    .collect();
                assert_eq!(removed, [(map, "k".to_owned())], "{case}");
            }
        }
    }
}
