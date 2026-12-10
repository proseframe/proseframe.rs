use crate::engine::common;

use common::keystroke_script::{KeystrokeScript, Runner};

use std::fs;
use std::path::Path;

use proseframe::engine::Editor;
use proseframe::model::testing;

fn runner(script: &KeystrokeScript) -> Runner {
    let doc = testing::fresh_with_schema(script.schema());
    Runner {
        editor: Editor::with_document(doc, script.config()),
        clipboard: None,
    }
}

#[test]
fn every_keystroke_script_matches() {
    let dir = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("tests/engine/keystroke_scripts");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("keystroke scripts directory")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    files.sort();
    assert!(
        files.len() >= 12,
        "expected at least twelve keystroke scripts, found {}",
        files.len()
    );
    let mut failures = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let script = match KeystrokeScript::parse(&text) {
            Ok(t) => t,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        assert!(
            script.steps.iter().any(|s| s.expected.is_some()),
            "{name} checks nothing"
        );
        if let Err(e) = runner(&script).run_all(&script, |_, _| {}) {
            failures.push(format!("{name}: {e}"));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}
