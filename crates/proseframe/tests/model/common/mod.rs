#![allow(dead_code)]
#![allow(unreachable_pub)]

use crate::support::schema_with_annotations;
use proseframe::engine::{Case, Command, Editor, Platform, Selection, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{
    Annotated, Annotation, BlockType, Document, InstanceId, InstanceKind, Mark, MarkSpec, Range,
    Schema, Span, TextRun, builtin,
};

pub const TAG: &str = "tag";

pub fn schema() -> Schema {
    schema_with_annotations(&[TAG])
}

pub fn doc_with(text: &str) -> Document {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, text).unwrap();
    testing::without_history(&mut d)
}

pub fn recased(how: &str) -> Document {
    recased_with(how, |_| {})
}

pub fn recased_with(how: &str, before: impl FnOnce(&mut Document)) -> Document {
    let mut schema = schema();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "the abcde word").unwrap();
    d.set_mark(5..10, &Mark::flag(builtin::BOLD), true).unwrap();
    before(&mut d);
    let mut d = testing::without_history(&mut d);
    if how == "respell" {
        d.respell(5..10, "ABCDE").unwrap();
        return d;
    }
    if how == "respell twice in a group" {
        d.begin_undo_group();
        d.respell(5..10, "Abcde").unwrap();
        d.respell(5..10, "ABCDE").unwrap();
        assert!(d.end_undo_group());
        return d;
    }
    let mut ed = Editor::with_document(d, SurfaceConfig::rich_text_for(Platform::Mac));
    ed.set_selection(Selection::new(5, 10)).unwrap();
    assert!(
        ed.execute(Command::TransformCase(Case::Upper))
            .unwrap()
            .is_applied()
    );
    ed.into_document()
}

pub fn meta(label: &str, author: &str) -> Annotation {
    Annotation::of_kind(TAG)
        .with("label", label)
        .with("author", author)
        .with("created_at_ms", 1_700_000_000_000_i64)
}

pub fn tags(d: &Document) -> Vec<Annotated> {
    d.annotations()
        .into_iter()
        .filter(|a| a.kind() == TAG)
        .collect()
}

pub fn tagged(s: &str, ids: &[&InstanceId]) -> Span {
    let mut run = TextRun::plain(s);
    run.instances = ids
        .iter()
        .map(|id| ((*id).clone(), InstanceKind::Range))
        .collect();
    Span::Text(run)
}

pub fn sync(a: &mut Document, b: &mut Document) {
    a.merge(b).unwrap();
    b.merge(a).unwrap();
    assert_eq!(a.spans(), b.spans(), "replicas diverged after sync");
}

pub fn para() -> Span {
    Span::block(BlockType::Paragraph)
}

pub fn heading(level: u8) -> Span {
    Span::block(BlockType::Heading { level })
}

pub fn r(start: usize, end: usize) -> Range {
    Range::new(start, end)
}

pub fn show(d: &Document) -> String {
    d.text().replace('\u{fffc}', "|")
}

pub fn show_atoms(d: &Document) -> String {
    let mut out = String::new();
    for block in d.blocks() {
        out.push('|');
        out.push_str(&d.block_text(block.index).unwrap_or_default());
    }
    out
}

pub fn layout(doc: &Document) -> String {
    let short = |name: &str| match name {
        builtin::PARAGRAPH => "p",
        builtin::HORIZONTAL_RULE => "hr",
        builtin::BULLET_ITEM => "ul",
        builtin::HEADING => "h",
        builtin::TABLE => "t",
        other => panic!("no short name for {other}"),
    };
    let block = |b: proseframe::model::PositionedBlock| {
        let mut path: Vec<&str> = b.block.parents.iter().map(|p| short(p)).collect();
        path.push(short(&b.block.type_name));
        format!(
            "{}:{}",
            path.join("/"),
            doc.block_text(b.index).unwrap_or_default()
        )
    };
    doc.blocks().map(block).collect::<Vec<_>>().join(" ")
}

pub fn check_cache(d: &Document) {
    assert_eq!(
        d.spans(),
        d.spans_uncached().unwrap(),
        "span cache out of sync"
    );
    d.verify_cache().unwrap();
    assert_eq!(
        d.atoms(),
        d.atoms_uncached().unwrap(),
        "atom cache out of sync"
    );
    assert_eq!(
        d.annotations(),
        d.annotations_uncached().unwrap(),
        "annotation payload cache out of sync"
    );
    let cached = d.table_maps();
    let fresh = d.table_maps_uncached();
    assert_eq!(
        cached.keys().collect::<Vec<_>>(),
        fresh.keys().collect::<Vec<_>>(),
        "table cache holds different tables"
    );
    for (id, map) in &fresh {
        assert_eq!(
            cached.get(id).map(|m| &**m),
            Some(&**map),
            "table cache out of sync for {id}"
        );
    }
}

pub mod failing;
#[cfg(feature = "automerge")]
pub mod golden;
pub mod inline;
pub mod tables;
