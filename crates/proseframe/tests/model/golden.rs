use crate::model::common;

use std::path::{Path, PathBuf};

use proseframe::model::Document;
use proseframe::model::testing;

fn golden_dir() -> PathBuf {
    Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("tests/model/golden")
}

const SAVED: &[&str] = &["article"];

fn saved_fixtures() -> Vec<PathBuf> {
    let dir =
        Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../fixtures/documents");
    SAVED
        .iter()
        .map(|name| dir.join(format!("{name}.automerge")))
        .collect()
}

#[test]
fn saved_documents_yield_what_they_did() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    let fixtures = saved_fixtures();
    assert!(!fixtures.is_empty());
    for path in fixtures {
        let bytes =
            std::fs::read(&path).unwrap_or_else(|e| panic!("the fixture {} ({e})", path.display()));
        let doc = Document::load(&bytes).unwrap();
        doc.verify_cache().unwrap();
        assert_eq!(doc.spans(), doc.spans_uncached().unwrap());
        let name = path.file_stem().unwrap().to_string_lossy();
        common::golden::check(&format!("saved-{name}"), &golden_dir(), &doc);
        let mut doc = doc;
        let reloaded = Document::load(&doc.save().unwrap()).unwrap();
        assert_eq!(reloaded.spans(), doc.spans(), "{name}: round trip");
        assert_eq!(reloaded.annotations(), doc.annotations());
    }
}
