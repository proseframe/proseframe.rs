#![allow(dead_code, reason = "each binary uses its own part of the fixtures")]

use std::collections::BTreeMap;

use proseframe::adapter::store::Store;
use proseframe::document::Backend;
use proseframe::model::{AttrValue, BlockSpec, BlockType, Document, MarkSpec, Schema, testing};
use proseframe::store::StoreError;

pub(crate) fn paragraphs(texts: &[&str]) -> Document {
    let mut doc = testing::fresh();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        if !text.is_empty() {
            doc.insert(doc.len(), text).unwrap();
        }
    }
    doc.take_changes();
    doc
}

pub(crate) fn schema_with_aside() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside").instanced())
        .unwrap();
    schema
}

pub(crate) fn schema_with_annotations(marks: &[&str]) -> Schema {
    let mut schema = Schema::builtin();
    for mark in marks {
        schema.add_mark(MarkSpec::flag(*mark).annotated()).unwrap();
    }
    schema
}

pub(crate) fn schema_with_atoms(marks: &[&str]) -> Schema {
    let mut schema = Schema::builtin();
    for mark in marks {
        schema.add_mark(MarkSpec::flag(*mark).atomic()).unwrap();
    }
    schema
}

pub(crate) fn no_attrs() -> BTreeMap<String, AttrValue> {
    BTreeMap::new()
}

pub(crate) fn attrs(pairs: &[(&str, &str)]) -> BTreeMap<String, AttrValue> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), AttrValue::from(*v)))
        .collect()
}

pub(crate) struct Same(Box<dyn Store>);

impl Same {
    pub(crate) fn as_in(document: &Document) -> Same {
        Same(document.store().clone_with_new_actor())
    }
}

impl Backend for Same {
    fn create_store(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(self.0.clone_with_new_actor())
    }
}
