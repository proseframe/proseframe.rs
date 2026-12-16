use proseframe::engine::{ClipboardPayload, Command, Editor, Platform, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{Block, Document, Schema, builtin};

pub fn editor() -> Editor {
    Editor::with_document(
        testing::fresh(),
        SurfaceConfig::rich_text_for(Platform::Mac),
    )
}

pub fn every_block(schema: &Schema) -> SurfaceConfig {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(schema);
    config
}

pub fn editor_for(schema: Schema) -> Editor {
    let config = every_block(&schema);
    Editor::with_document(testing::fresh_with_schema(schema), config)
}

pub fn document_of(schema: Schema, blocks: &[(Block, &str)]) -> Document {
    let mut doc = testing::fresh_with_schema(schema);
    for (i, (block, text)) in blocks.iter().enumerate() {
        if i == 0 {
            doc.set_block_type(0, block.clone()).unwrap();
        } else {
            let end = doc.len();
            doc.split_block(end, block.clone()).unwrap();
        }
        let end = doc.len();
        doc.insert(end, text).unwrap();
    }
    testing::without_history(&mut doc)
}

pub fn editor_of(schema: Schema, blocks: &[(Block, &str)]) -> Editor {
    let config = every_block(&schema);
    Editor::with_document(document_of(schema, blocks), config)
}

pub fn type_str(ed: &mut Editor, text: &str) {
    for c in text.chars() {
        ed.execute(Command::InsertText(c.to_string())).unwrap();
    }
}

pub fn caret(ed: &mut Editor, pos: usize) {
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
}

pub fn valid(ed: &Editor) {
    let problems = ed.document().validate();
    assert!(problems.is_empty(), "{problems:?}");
}

pub fn para(parents: &[&str]) -> Block {
    Block::new(builtin::PARAGRAPH).with_parents(parents.iter().copied())
}

pub fn texts(doc: &Document) -> Vec<String> {
    (0..doc.block_count())
        .map(|i| doc.block_text(i).unwrap_or_default())
        .collect()
}

pub fn html_payload(html: &str) -> ClipboardPayload {
    ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some(html.to_owned()),
    }
}

pub fn paste_html(ed: &mut Editor, html: &str) {
    ed.execute(Command::Paste(html_payload(html)))
        .unwrap_or_else(|e| panic!("{html}: {e}"));
}
