use crate::model::common;

use automerge::{AutoCommit, LoadOptions, ROOT, ReadDoc, TextEncoding};
use proseframe::adapter::store::{At, Expand, Kind, ObjectId, Store};
use proseframe::model::testing;
use proseframe::model::{
    Annotated, Annotation, Atom, Block, BlockType, Document, DocumentId, Mark, MarkSpec,
    ModelError, ObjectValue, Payload, PositionedBlock, Range, Schema, Span, TableMap, builtin,
};
use proseframe::store::MemoryStore;
use proseframe::store::automerge::AutomergeStore;
use proseframe::store::{Map, Scalar, Value};

use common::check_cache;
use proseframe::store::testing::Replicas;

fn memory() -> Box<dyn Store> {
    Box::new(MemoryStore::new())
}

fn automerge() -> Box<dyn Store> {
    Box::new(AutomergeStore::new())
}

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("citation").atomic())
        .unwrap();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    schema.add_mark(MarkSpec::flag("tag").annotated()).unwrap();
    schema
}

#[derive(Debug, PartialEq)]
struct Reading {
    id: DocumentId,
    text: String,
    spans: Vec<Span>,
    blocks: Vec<PositionedBlock>,
    objects: Vec<(String, Option<ObjectValue>)>,
    annotations: Vec<Annotated>,
    atoms: Vec<Atom>,
    tables: Vec<(String, TableMap)>,
    meta: Vec<(String, Option<String>)>,
}

fn read(d: &Document, meta_keys: &[&str]) -> Reading {
    check_cache(d);
    Reading {
        id: d.id(),
        text: d.text(),
        spans: d.spans(),
        blocks: d.blocks().collect(),
        objects: d
            .object_names()
            .into_iter()
            .map(|name| {
                let value = d.object_get(&[name.as_str()]);
                (name, value)
            })
            .collect(),
        annotations: d.annotations(),
        atoms: d.atoms(),
        tables: d
            .table_maps()
            .iter()
            .map(|(id, map)| (id.as_str().to_owned(), (**map).clone()))
            .collect(),
        meta: meta_keys
            .iter()
            .map(|k| (k.to_string(), d.meta(k)))
            .collect(),
    }
}

fn at(d: &Document, needle: &str) -> usize {
    let text = d.text();
    let byte = text
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} not in the document"));
    text[..byte].chars().count()
}

fn append(d: &mut Document, block: impl Into<Block>, text: &str) {
    let end = d.len();
    d.split_block(end, block).unwrap();
    d.insert(end + 1, text).unwrap();
}

const META_KEYS: &[&str] = &["title", "language", "absent"];

fn paragraph_marker() -> Map {
    let mut map = Map::new();
    map.insert("type".into(), Value::from("paragraph"));
    map.insert("parents".into(), Value::List(Vec::new()));
    map.insert("attrs".into(), Value::empty_map());
    map
}

fn hand_layout(mut store: Box<dyn Store>) -> Box<dyn Store> {
    let root = ObjectId::root();
    store
        .put(&root, "id", Scalar::from(DocumentId::new().as_str()))
        .unwrap();
    store.put_object(&root, "content", Kind::Text).unwrap();
    store.put_object(&root, "meta", Kind::Map).unwrap();
    let mut marker = paragraph_marker();
    marker.insert("kind".into(), Value::from("warning"));
    store.insert_block(0, &marker).unwrap();
    store.insert_text(1, "Hand-made words.").unwrap();
    writer_entry(store.as_mut(), "first");
    store.commit();
    store
}

fn writer_entry(store: &mut dyn Store, value: &str) {
    let writer = store
        .put_object(&ObjectId::root(), "writer", Kind::Map)
        .unwrap();
    store.put(&writer, "pass", Scalar::from(value)).unwrap();
}

fn synthetic(store: Box<dyn Store>) -> Document {
    let mut d = Document::with_store(hand_layout(store), schema()).unwrap();
    d.set_meta("title", "A synthetic document").unwrap();
    d.set_meta("language", "en").unwrap();

    append(
        &mut d,
        BlockType::Paragraph,
        "Plain words, bold words, italic words and a link.",
    );
    let bold = at(&d, "bold words");
    d.set_mark(
        Range::new(bold, bold + 10),
        &Mark::flag(builtin::BOLD),
        true,
    )
    .unwrap();
    let italic = at(&d, "words, italic");
    d.set_mark(
        Range::new(italic, italic + 20),
        &Mark::flag(builtin::ITALIC),
        true,
    )
    .unwrap();
    let link = at(&d, "a link");
    d.set_mark(
        Range::new(link, link + 6),
        &Mark::with_attr(builtin::LINK, "href", "https://example.test/"),
        true,
    )
    .unwrap();

    append(&mut d, BlockType::heading(2).unwrap(), "A heading");
    append(&mut d, BlockType::bullet(0), "First item");
    append(&mut d, BlockType::bullet(1), "Nested item");
    append(&mut d, BlockType::bullet(2), "Deeper item");
    append(&mut d, BlockType::ordered(0), "Numbered item");
    append(
        &mut d,
        Block::new("paragraph").within("blockquote"),
        "A quoted line",
    );

    append(&mut d, BlockType::Paragraph, "Ends in bold");
    append(&mut d, BlockType::Paragraph, "Starts in bold");
    let from = at(&d, "in bold");
    let to = at(&d, "Starts in") + 6;
    d.set_mark(Range::new(from, to), &Mark::flag(builtin::BOLD), true)
        .unwrap();

    append(&mut d, BlockType::Paragraph, "Tagged across");
    append(&mut d, BlockType::Paragraph, "two paragraphs.");
    let start = at(&d, "Tagged across");
    let end = at(&d, "two paragraphs") + 3;
    d.annotate(
        Range::new(start, end),
        &Annotation::of_kind("tag")
            .with("label", "theme-2")
            .with("author", "bob")
            .with("created_at_ms", 1_700_000_100_000_i64),
    )
    .unwrap();
    let comment = at(&d, "paragraphs.");
    d.annotate(
        Range::new(comment, comment + 10),
        &Annotation::of_kind("comment")
            .with("text", "check this")
            .with("resolved", false),
    )
    .unwrap();

    append(&mut d, BlockType::Paragraph, "As shown we agree.");
    let cite = at(&d, " we agree");
    d.insert_atom(
        cite,
        "citation",
        &Payload::new()
            .with("text", "(Ford 2021)")
            .with("key", "ford21"),
    )
    .unwrap();
    append(&mut d, Block::new("horizontal-rule"), "");

    append(&mut d, BlockType::Paragraph, "Before the table");
    let table = d.insert_table(d.len(), 2, 3).unwrap();
    let cells: Vec<_> = d
        .blocks()
        .filter(|b| b.block.is_cell())
        .map(|b| b.text_range().start)
        .collect();
    d.insert(cells[0], "Header one").unwrap();
    let cells: Vec<_> = d
        .blocks()
        .filter(|b| b.block.is_cell())
        .map(|b| b.text_range().start)
        .collect();
    d.insert(cells[4], "Body two").unwrap();
    let rows = d.list(&[&table.object_name(), "rows"]).unwrap();
    let cols = d.list(&[&table.object_name(), "cols"]).unwrap();
    let row = rows[1].as_str().unwrap().to_owned();
    d.merge_cells(
        &table,
        &proseframe::model::CellRef::new(&row, cols[1].as_str().unwrap()),
        &proseframe::model::CellRef::new(&row, cols[2].as_str().unwrap()),
    )
    .unwrap();
    d.set_column_width(&table, cols[0].as_str().unwrap(), Some(120))
        .unwrap();
    append(&mut d, BlockType::Paragraph, "After the table");

    d.create_object("settings:1").unwrap();
    d.object_put(&["settings:1", "caption"], "Findings")
        .unwrap();
    d.object_put_map(&["settings:1", "style"]).unwrap();
    d.object_put(&["settings:1", "style", "striped"], true)
        .unwrap();
    d.object_put(&["settings:1", "style", "width"], 3_i64)
        .unwrap();
    d.object_put_list(&["settings:1", "order"]).unwrap();
    for item in ["b", "a", "c"] {
        d.list_push(&["settings:1", "order"], item).unwrap();
    }
    d
}

fn article() -> Document {
    let bytes = std::fs::read(format!(
        "{}/../../fixtures/documents/article.automerge",
        std::env::var("CARGO_MANIFEST_DIR").unwrap()
    ))
    .unwrap();
    Document::load(&bytes).unwrap()
}

#[derive(Debug, PartialEq)]
struct Raw {
    root_keys: Vec<String>,
    id: String,
    maps: Vec<(String, automerge::hydrate::Value)>,
    spans: Vec<automerge::Span>,
}

fn raw(d: &mut Document) -> Raw {
    let doc = AutoCommit::load_with_options(
        &d.save().unwrap(),
        LoadOptions::new().text_encoding(TextEncoding::UnicodeCodePoint),
    )
    .unwrap();
    let root_keys: Vec<String> = doc.keys(ROOT).collect();
    let id = match doc.get(ROOT, "id").unwrap().unwrap().0 {
        automerge::Value::Scalar(s) => s.to_string(),
        other => panic!("id is {other:?}"),
    };
    let maps = ["meta", "objects", "writer"]
        .into_iter()
        .filter_map(|key| {
            let (_, obj) = doc.get(ROOT, key).unwrap()?;
            Some((key.to_owned(), doc.hydrate(&obj, None).unwrap()))
        })
        .collect();
    let (_, content) = doc.get(ROOT, "content").unwrap().unwrap();
    let spans = doc.spans(&content).unwrap().collect();
    Raw {
        root_keys,
        id,
        maps,
        spans,
    }
}

fn assert_same(source: &Document, copied: &Document, back: &Document) {
    let expected = read(source, META_KEYS);
    assert_eq!(
        read(copied, META_KEYS),
        expected,
        "the copy reads differently"
    );
    assert_eq!(
        read(back, META_KEYS),
        expected,
        "the copy back reads differently"
    );
}

fn assert_types_the_same(a: &Document, b: &Document) {
    for pos in 1..=a.len() {
        let mut x = a.scratch_copy();
        let mut y = b.scratch_copy();
        let rx = x.insert(pos, "x").map_err(|e| format!("{e:?}"));
        let ry = y.insert(pos, "x").map_err(|e| format!("{e:?}"));
        assert_eq!(rx, ry, "insert at {pos}");
        assert_eq!(x.spans(), y.spans(), "typing at {pos}");
        assert_eq!(x.annotations(), y.annotations(), "typing at {pos}");
    }
}

type Make = fn() -> Box<dyn Store>;

const WAYS: [(&str, Make, Make); 2] = [
    ("from Automerge to memory and back", automerge, memory),
    ("from memory to Automerge and back", memory, automerge),
];

fn failing_ways(check: fn(Make, Make)) -> Vec<&'static str> {
    WAYS.iter()
        .filter(|(_, start, other)| std::panic::catch_unwind(|| check(*start, *other)).is_err())
        .map(|(way, _, _)| *way)
        .collect()
}

#[test]
fn the_synthetic_document_goes_to_the_other_store_and_back() {
    let failed = failing_ways(|start, other| {
        let mut source = synthetic(start());
        assert!(!source.object_names().is_empty());
        assert_eq!(source.annotations().len(), 2);
        assert_eq!(source.atoms().len(), 1);
        assert_eq!(source.tables().len(), 1);

        let copied = source.copy_to(other()).unwrap();
        assert_eq!(copied.capabilities(), other().capabilities());
        let mut back = copied.copy_to(start()).unwrap();
        assert_same(&source, &copied, &back);
        if source.capabilities().merge {
            assert_eq!(
                raw(&mut back),
                raw(&mut source),
                "Automerge reads differently"
            );
        }
        assert_types_the_same(&source, &back);
    });
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn the_article_fixture_goes_from_automerge_to_memory_and_back() {
    let mut source = article();
    assert!(source.block_count() > 100);
    let copied = source.copy_to(memory()).unwrap();
    let mut back = copied.copy_to(automerge()).unwrap();
    assert_same(&source, &copied, &back);
    assert_eq!(
        raw(&mut back),
        raw(&mut source),
        "Automerge reads differently"
    );
}

fn marks_on_markers_alone(mut store: Box<dyn Store>) -> Document {
    let root = ObjectId::root();
    store
        .put(&root, "id", Scalar::from(DocumentId::new().as_str()))
        .unwrap();
    store.put_object(&root, "content", Kind::Text).unwrap();
    store.put_object(&root, "meta", Kind::Map).unwrap();
    store.put_object(&root, "objects", Kind::Map).unwrap();
    store.insert_block(0, &paragraph_marker()).unwrap();
    store.insert_text(1, "Before").unwrap();
    store.insert_block(7, &paragraph_marker()).unwrap();
    store.insert_block(8, &paragraph_marker()).unwrap();
    store.insert_text(9, "After").unwrap();
    store
        .mark(7..9, builtin::BOLD, Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store
        .mark(
            0..1,
            builtin::ITALIC,
            Some(Scalar::Bool(true)),
            Expand::After,
        )
        .unwrap();
    store.commit();
    let d = Document::with_store(store, schema()).unwrap();
    assert_eq!(d.text(), "\u{fffc}Before\u{fffc}\u{fffc}After");
    assert!(
        d.spans().iter().all(|span| match span {
            Span::Text(run) => run.formatting.is_empty(),
            Span::Block(_) => true,
        }),
        "no text is marked: {:?}",
        d.spans()
    );
    d
}

fn raw_marks(d: &mut Document) -> Vec<Vec<(String, automerge::ScalarValue)>> {
    let doc = AutoCommit::load_with_options(
        &d.save().unwrap(),
        LoadOptions::new().text_encoding(TextEncoding::UnicodeCodePoint),
    )
    .unwrap();
    let (_, content) = doc.get(ROOT, "content").unwrap().unwrap();
    (0..doc.length(&content))
        .map(|pos| {
            doc.get_marks(&content, pos, None)
                .unwrap()
                .iter()
                .filter(|(_, v)| !matches!(v, automerge::ScalarValue::Null))
                .map(|(k, v)| (k.to_owned(), v.clone()))
                .collect()
        })
        .collect()
}

#[test]
fn a_mark_over_markers_alone_goes_to_the_other_store_and_back() {
    let failed = failing_ways(|start, other| {
        let mut source = marks_on_markers_alone(start());
        let mut copied = source.copy_to(other()).unwrap();
        let in_automerge = if source.capabilities().merge {
            raw_marks(&mut source)
        } else {
            raw_marks(&mut copied)
        };
        let bold = vec![("bold".to_owned(), automerge::ScalarValue::Boolean(true))];
        let italic = vec![("italic".to_owned(), automerge::ScalarValue::Boolean(true))];
        assert_eq!(in_automerge[0], italic);
        assert_eq!(in_automerge[7], bold);
        assert_eq!(in_automerge[8], bold);
        assert_eq!(in_automerge.iter().filter(|m| !m.is_empty()).count(), 3);

        let mut back = copied.copy_to(start()).unwrap();
        assert_same(&source, &copied, &back);
        if source.capabilities().merge {
            assert_eq!(
                raw_marks(&mut back),
                in_automerge,
                "the markers' marks moved"
            );
            assert_eq!(
                raw(&mut back),
                raw(&mut source),
                "Automerge reads differently"
            );
        }
        assert_types_the_same(&source, &copied);
        assert_types_the_same(&source, &back);
    });
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn conflicting_maps_arrive_as_their_union() {
    let mut a = hand_layout(automerge());
    let mut b = a.fork().unwrap();
    writer_entry(a.as_mut(), "from a");
    a.commit();
    let writer = b
        .put_object(&ObjectId::root(), "writer", Kind::Map)
        .unwrap();
    b.put(&writer, "reviewer", Scalar::from("carol")).unwrap();
    b.commit();
    a.merge(b.as_mut()).unwrap();
    assert_eq!(a.get_all(&ObjectId::root(), At::Key("writer")).len(), 2);

    let mut source = Document::with_store(a, schema()).unwrap();
    let mut other = source.fork().unwrap();
    source.create_object("left:1").unwrap();
    source.object_put(&["left:1", "k"], "left").unwrap();
    other.create_object("right:1").unwrap();
    other.object_put(&["right:1", "k"], "right").unwrap();
    source.merge(&mut other).unwrap();
    assert_eq!(source.object_names(), vec!["left:1", "right:1"]);

    let copied = source.copy_to(memory()).unwrap();
    assert_eq!(read(&copied, META_KEYS), read(&source, META_KEYS));
    let mut back = copied.copy_to(automerge()).unwrap();
    assert_eq!(read(&back, META_KEYS), read(&source, META_KEYS));
    let Raw { maps, .. } = raw(&mut back);
    let writer = maps
        .iter()
        .find(|(key, _)| key == "writer")
        .map(|(_, value)| format!("{value:?}"))
        .unwrap();
    assert!(writer.contains("carol"), "{writer}");
    assert!(writer.contains("pass"), "{writer}");
}

#[test]
fn editing_the_copy_never_touches_the_source() {
    let mut source = testing::fresh_with_schema(schema());
    source.insert(1, "Shared words here.").unwrap();
    source
        .set_mark(Range::new(1, 7), &Mark::flag(builtin::BOLD), true)
        .unwrap();
    source.create_object("note:1").unwrap();
    source.object_put(&["note:1", "k"], "v").unwrap();
    source.set_selection(Range::new(2, 4)).unwrap();
    source.set_meta("title", "kept").unwrap();
    let before = read(&source, META_KEYS);

    let mut copy = source.copy_to(memory()).unwrap();
    assert_eq!(copy.id(), source.id());
    assert!(copy.schema().atomic_mark("citation").is_some());
    assert!(!copy.can_undo(), "a copy starts with no history");
    assert_eq!(copy.recorded_selection(), None);
    assert!(source.can_undo());

    copy.insert(1, "New ").unwrap();
    copy.set_mark(Range::new(5, 12), &Mark::flag(builtin::ITALIC), true)
        .unwrap();
    copy.object_put(&["note:1", "k"], "changed").unwrap();
    copy.create_object("note:2").unwrap();
    copy.set_meta("title", "changed").unwrap();
    let cited = copy.len() - 1;
    copy.insert_atom(cited, "citation", &Payload::new().with("text", "x"))
        .unwrap();
    copy.undo().unwrap();
    assert_eq!(read(&source, META_KEYS), before, "the source moved");

    let copied = read(&copy, META_KEYS);
    source.insert(1, "Other ").unwrap();
    source.object_put(&["note:1", "k"], "source").unwrap();
    assert_eq!(read(&copy, META_KEYS), copied, "the copy moved");
}

#[test]
fn a_store_that_is_not_empty_is_refused() {
    let source = testing::fresh();
    let mut taken = memory();
    taken
        .put(&ObjectId::root(), "id", Scalar::from("someone else"))
        .unwrap();
    assert!(matches!(
        source.copy_to(taken),
        Err(ModelError::Invariant(_))
    ));
}

#[test]
fn a_nested_text_from_another_writer_is_left_out_and_only_it() {
    use automerge::ObjType;
    use automerge::transaction::Transactable;

    let mut doc = Document::new();
    doc.create_object("notes").unwrap();
    doc.object_put(&["notes", "leaf"], "value").unwrap();
    let mut am = AutoCommit::load(&doc.save().unwrap()).unwrap();
    let (_, objects) = am.get(ROOT, "objects").unwrap().unwrap();
    let (_, notes) = am.get(&objects, "notes").unwrap().unwrap();
    let caption = am.put_object(&notes, "caption", ObjType::Text).unwrap();
    am.splice_text(&caption, 0, 0, "a caption").unwrap();
    let extra = am.put_object(ROOT, "extra", ObjType::List).unwrap();
    am.insert(&extra, 0, "kept").unwrap();
    let nested = am.insert_object(&extra, 1, ObjType::Text).unwrap();
    am.splice_text(&nested, 0, 0, "nested").unwrap();
    am.insert(&extra, 2, "also kept").unwrap();

    let source = Document::load(&am.save()).unwrap();
    let mut copy = source.copy_to(automerge()).unwrap();
    assert_eq!(
        copy.object_get(&["notes", "leaf"]),
        Some(ObjectValue::Scalar("value".into()))
    );
    let saved = AutoCommit::load(&copy.save().unwrap()).unwrap();
    let (_, extra) = saved
        .get(ROOT, "extra")
        .unwrap()
        .expect("the root list is copied");
    assert_eq!(saved.length(&extra), 2, "the list without its text");
}

#[cfg(feature = "yrs")]
#[test]
fn a_nested_text_from_another_yrs_writer_is_left_out_and_only_it() {
    use yrs::updates::decoder::Decode;
    use yrs::{Map as _, Out, ReadTxn, StateVector, Text, TextPrelim, Transact, Update};

    let mut doc = Document::with_store(
        Box::new(proseframe::store::yrs::YrsStore::new()),
        Schema::builtin(),
    )
    .unwrap();
    doc.create_object("notes").unwrap();
    doc.object_put(&["notes", "leaf"], "value").unwrap();
    let update = doc.save().unwrap()[13..].to_vec();
    let raw = yrs::Doc::new();
    raw.transact_mut()
        .apply_update(Update::decode_v1(&update).unwrap())
        .unwrap();
    let root = raw.get_or_insert_map("root");
    {
        let mut txn = raw.transact_mut();
        let Some(Out::YMap(objects)) = root.get(&txn, "objects") else {
            panic!("no objects map")
        };
        let Some(Out::YMap(notes)) = objects.get(&txn, "notes") else {
            panic!("no notes map")
        };
        let caption = notes.insert(&mut txn, "caption", TextPrelim::new(""));
        caption.insert(&mut txn, 0, "a caption");
    }
    let foreign = raw
        .transact()
        .encode_state_as_update_v1(&StateVector::default());
    let store = proseframe::store::yrs::YrsStore::load(&foreign).unwrap();
    let source = Document::open(Box::new(store), Schema::builtin()).unwrap();
    let copy = source.copy_to(memory()).unwrap();
    assert_eq!(
        copy.object_get(&["notes", "leaf"]),
        Some(ObjectValue::Scalar("value".into()))
    );
}

#[test]
fn a_copy_and_its_source_are_not_merged() {
    use proseframe::store::StoreError;
    let refused =
        |r: Result<(), ModelError>| matches!(r, Err(ModelError::Store(StoreError::Mismatch(_))));
    let mut source = Document::new();
    source.insert(1, "alpha").unwrap();
    let mut copy = source.copy_to(automerge()).unwrap();
    let mut other = source.copy_to(automerge()).unwrap();
    copy.insert(6, " from the copy").unwrap();
    copy.set_meta("from", "copy").unwrap();
    source.insert(6, " from the source").unwrap();
    assert!(refused(source.merge(&mut copy)));
    assert!(refused(copy.merge(&mut source)));
    assert!(refused(copy.merge(&mut other)));
    assert_eq!(source.text(), "\u{fffc}alpha from the source");
    assert_eq!(copy.text(), "\u{fffc}alpha from the copy");
    assert_eq!(source.meta("from"), None);
    let mut replica = copy.fork().unwrap();
    replica.insert(1, ">").unwrap();
    copy.merge(&mut replica).unwrap();
    assert_eq!(copy.text(), "\u{fffc}>alpha from the copy");
}
