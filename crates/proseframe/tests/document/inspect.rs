use std::collections::BTreeSet;

use automerge::transaction::Transactable;
use automerge::{AutoCommit, LoadOptions, ObjType, ROOT, TextEncoding};
use proseframe::Document;
use proseframe::adapter::store::ObjectId;
use proseframe::document::Edit;
use proseframe::document::{Automerge, EditOptions, Error, Initial, Session};
use proseframe::model::{Block, Mark, Place, Schema, TextRange, builtin};
use proseframe::store::automerge::{Inspection, Touched};
use proseframe::store::{Map, Value};

use super::{paragraphs_of, profile, session};

fn at(w: &Edit<'_>, block: usize, offset: usize) -> Place {
    w.read().blocks().nth(block).unwrap().at(offset).unwrap()
}

fn span(w: &Edit<'_>, block: usize, from: usize, to: usize) -> TextRange {
    w.read()
        .range(&at(w, block, from), &at(w, block, to))
        .unwrap()
}

fn id(w: &Edit<'_>, block: usize) -> proseframe::model::BlockId {
    w.read().blocks().nth(block).unwrap().id().clone()
}

fn paragraphs(texts: &[&str]) -> Document<Automerge> {
    let (session, _clock) = session();
    let doc = Document::create(
        Automerge,
        profile(Schema::builtin()),
        session,
        Initial::new().content(paragraphs_of(texts)),
    )
    .unwrap();
    doc.edit(EditOptions::maintenance("Fill the fixture"), |w| {
        w.set_meta("title", "Field notes")?;
        w.object("speaker-1").create()?;
        w.object("speaker-1").put(&["name"], "Ines")
    })
    .unwrap();
    doc
}

fn native(doc: &Document<Automerge>) -> AutoCommit {
    let bytes = doc.checkpoint().unwrap().snapshot().to_vec();
    let options = LoadOptions::new().text_encoding(TextEncoding::UnicodeCodePoint);
    AutoCommit::load_with_options(&bytes, options).unwrap()
}

fn ids(doc: &AutoCommit) -> Vec<ObjectId> {
    Inspection::new(doc)
        .unwrap()
        .blocks()
        .into_iter()
        .map(|b| b.id)
        .collect()
}

fn incoming(
    teammate_writes: impl FnOnce(&Document<Automerge>, &mut AutoCommit),
) -> (Touched, Vec<ObjectId>, Vec<ObjectId>) {
    let doc = paragraphs(&["alpha", "beta", "gamma"]);
    let teammate = doc.fork(Session::new("p-40")).unwrap();
    let mut here = native(&doc);
    let before = ids(&here);
    let mut there = native(&teammate);
    let forked = there.get_heads();
    teammate_writes(&teammate, &mut there);
    if there.get_heads() == forked {
        there = native(&teammate);
    }
    let changes = there.get_changes(&here.get_heads());
    here.apply_changes(changes.clone()).unwrap();
    let after = ids(&here);
    (
        Inspection::new(&here).unwrap().touched(&changes),
        before,
        after,
    )
}

fn edit(
    doc: &Document<Automerge>,
    f: impl FnOnce(&mut proseframe::document::Edit<'_>) -> Result<(), Error>,
) {
    doc.edit(EditOptions::undoable("Teammate"), f).unwrap();
}

fn set(ids: &[&ObjectId]) -> BTreeSet<ObjectId> {
    ids.iter().map(|id| (*id).clone()).collect()
}

#[test]
fn inspection_reads_the_text_blocks_metadata_and_side_objects_the_model_reads() {
    let doc = paragraphs(&["alpha", "beta"]);
    doc.edit(EditOptions::maintenance("Quote"), |w| {
        w.set_block(
            &id(w, 1),
            Block::new(builtin::HEADING).with_attr("level", 2i64),
        )
    })
    .unwrap();
    let (text, blocks, metadata, object, names) = doc
        .with_native(|am| {
            let inspection = Inspection::new(am).unwrap();
            (
                inspection.text().unwrap(),
                inspection.blocks(),
                inspection.metadata(),
                inspection.object("speaker-1"),
                inspection.object_names(),
            )
        })
        .unwrap();
    doc.read(|r| {
        let model: Vec<_> = r
            .blocks()
            .map(|b| {
                let block = b.kind();
                let level = block.int_attr("level").map(Value::from);
                (
                    Value::from(block.type_name.as_str()),
                    level,
                    b.text().to_owned(),
                )
            })
            .collect();
        let read: Vec<_> = blocks
            .iter()
            .map(|b| {
                let level = match b.marker.get("attrs") {
                    Some(Value::Map(attrs)) => attrs.get("level").cloned(),
                    _ => None,
                };
                (b.marker["type"].clone(), level, b.text.clone())
            })
            .collect();
        assert_eq!(read, model);
        let marked: String = blocks
            .iter()
            .map(|b| format!("\u{fffc}{}", b.text))
            .collect();
        assert_eq!(text, marked);
        assert_eq!(metadata.get("title"), Some(&Value::from("Field notes")));
        let name = r.object_get(&["speaker-1", "name"]).unwrap();
        let fields = Map::from([("name".to_owned(), Value::from(name.as_str().unwrap()))]);
        assert_eq!(object, Some(Value::Map(fields)));
        assert_eq!(names, r.object_names());
    })
    .unwrap();
    assert!(matches!(
        Inspection::new(&AutoCommit::new()),
        Err(proseframe::store::StoreError::InvalidData(_))
    ));
}

#[test]
fn an_incoming_changes_summary_names_the_blocks_marks_and_objects_it_touched() {
    let (touched, before, _) = incoming(|t, _| edit(t, |w| w.insert(&at(w, 1, 1), "ta").map(drop)));
    assert_eq!((touched.text, touched.blocks), (true, set(&[&before[1]])));

    let (touched, before, after) = incoming(|t, _| {
        edit(t, |w| {
            w.split(&at(w, 0, 2), Block::new(builtin::PARAGRAPH))
                .map(drop)
        })
    });
    assert_eq!(touched.blocks, set(&[&before[0], &after[1]]));

    let (touched, before, _) = incoming(|t, _| edit(t, |w| w.join(&id(w, 2)).map(drop)));
    assert_eq!(touched.blocks, set(&[&before[1], &before[2]]));

    let (touched, before, _) = incoming(|t, _| edit(t, |w| w.delete(&span(w, 2, 1, 3)).map(drop)));
    assert_eq!(touched.blocks, set(&[&before[2]]));

    let (touched, before, _) = incoming(|t, _| {
        edit(t, |w| {
            w.set_block(
                &id(w, 0),
                Block::new(builtin::HEADING).with_attr("level", 1i64),
            )
        })
    });
    assert_eq!((touched.text, touched.blocks), (true, set(&[&before[0]])));

    let (touched, _, _) = incoming(|t, _| {
        edit(t, |w| {
            w.format(&span(w, 2, 0, 3), &Mark::flag(builtin::BOLD), true)
        })
    });
    assert_eq!(
        touched.marks.into_iter().collect::<Vec<_>>(),
        [builtin::BOLD]
    );
    assert!(!touched.text && touched.blocks.is_empty());

    let (touched, _, _) = incoming(|t, _| {
        edit(t, |w| {
            w.object("speaker-1").put(&["name"], "Inès")?;
            w.set_meta("title", "Notes")
        })
    });
    assert_eq!(
        (
            touched.objects,
            touched.metadata,
            touched.text,
            touched.unknown
        ),
        (
            BTreeSet::from(["speaker-1".to_owned()]),
            BTreeSet::from(["title".to_owned()]),
            false,
            false
        )
    );
}

#[test]
fn an_incoming_change_that_replaces_a_root_is_unknown() {
    for (root, kind) in [
        ("content", ObjType::Text),
        ("objects", ObjType::Map),
        ("meta", ObjType::Map),
    ] {
        let (touched, _, _) = incoming(|_, native| {
            native.put_object(ROOT, root, kind).unwrap();
            native.commit();
        });
        assert!(touched.unknown, "{root}");
    }
}
