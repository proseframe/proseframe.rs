use proseframe::engine::{Editor, SurfaceConfig};
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{Block, Document, Schema, TableId, builtin, testing};

use super::typography;
pub(crate) use crate::support::paragraphs;

pub fn numbered(n: usize) -> Document {
    let texts: Vec<String> = (0..n).map(|i| format!("block {i}")).collect();
    paragraphs(&texts.iter().map(String::as_str).collect::<Vec<_>>())
}

pub fn document<B: Into<Block> + Clone>(blocks: &[(B, &str)]) -> Document {
    document_of(Schema::builtin(), blocks)
}

pub fn document_of<B: Into<Block> + Clone>(schema: Schema, blocks: &[(B, &str)]) -> Document {
    let mut doc = testing::fresh_with_schema(schema);
    for (i, (block, text)) in blocks.iter().enumerate() {
        if i == 0 {
            doc.set_block_type(0, block.clone()).unwrap();
        } else {
            doc.split_block(doc.len(), block.clone()).unwrap();
        }
        if !text.is_empty() {
            doc.insert(doc.len(), text).unwrap();
        }
    }
    doc.take_changes();
    testing::without_history(&mut doc)
}

pub fn nested<'a>(
    schema: Schema,
    blocks: impl IntoIterator<Item = (&'a str, &'a [&'a str], &'a str)>,
) -> Document {
    let blocks: Vec<(Block, &str)> = blocks
        .into_iter()
        .map(|(type_name, parents, text)| {
            (
                Block::new(type_name).with_parents(parents.iter().copied()),
                text,
            )
        })
        .collect();
    document_of(schema, &blocks)
}

pub fn table_doc(rows: usize, cols: usize) -> (Document, TableId) {
    table_doc_then(rows, cols, "")
}

pub fn table_doc_then(rows: usize, cols: usize, after: &str) -> (Document, TableId) {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), rows, cols).unwrap();
    doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
        .unwrap();
    if !after.is_empty() {
        doc.insert(doc.len(), after).unwrap();
    }
    doc.take_changes();
    (doc, id)
}

pub fn layout_for(doc: &Document, width: f32) -> DocumentLayout {
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(width);
    layout.sync(doc);
    layout
}

pub fn editor_and_layout(texts: &[&str], width: f32) -> (Editor, DocumentLayout) {
    let doc = paragraphs(texts);
    let layout = layout_for(&doc, width);
    (
        Editor::with_document(doc, SurfaceConfig::rich_text()),
        layout,
    )
}
