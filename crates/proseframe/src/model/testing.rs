//! Test support: one switch deciding which store a test's documents live
//! on, so the same suites run on every store.

use std::sync::{Arc, OnceLock};

use crate::store::{MemoryStore, Store};

use crate::model::default_choice;
use crate::model::document::Document;
use crate::model::schema::Schema;
use crate::store::Capabilities;

pub const STORE_VAR: &str = "PROSEFRAME_STORE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Default,
    Memory,
    #[cfg(feature = "yrs")]
    Yrs,
}

#[cfg(feature = "yrs")]
const YRS: Option<&str> = Some(crate::store::yrs::YrsStore::NAME);
#[cfg(not(feature = "yrs"))]
const YRS: Option<&str> = None;

fn names() -> Vec<&'static str> {
    default_choice::NAME
        .into_iter()
        .chain([MemoryStore::NAME])
        .chain(YRS)
        .collect()
}

fn choice() -> Choice {
    static CHOICE: OnceLock<Choice> = OnceLock::new();
    *CHOICE.get_or_init(|| {
        let asked = std::env::var(STORE_VAR).unwrap_or_default();
        if asked.is_empty() {
            return match default_choice::NAME {
                Some(_) => Choice::Default,
                None => Choice::Memory,
            };
        }
        if asked == MemoryStore::NAME {
            return Choice::Memory;
        }
        #[cfg(feature = "yrs")]
        if YRS == Some(asked.as_str()) {
            return Choice::Yrs;
        }
        if default_choice::NAME == Some(asked.as_str()) {
            return Choice::Default;
        }
        panic!(
            "{STORE_VAR}={asked}: not a store this build has (it has {:?})",
            names()
        )
    })
}

pub fn store_name() -> &'static str {
    match choice() {
        Choice::Default => default_choice::NAME.expect("chosen only in a build that has it"),
        Choice::Memory => MemoryStore::NAME,
        #[cfg(feature = "yrs")]
        Choice::Yrs => crate::store::yrs::YrsStore::NAME,
    }
}

crate::model::pub_for_internals_item! {
    pub fn fresh() -> Document {
        fresh_with_schema(Schema::builtin())
    }
}

crate::model::pub_for_internals_item! {
    pub fn fresh_with_schema(schema: Schema) -> Document {
        match choice() {
            Choice::Default => {
                default_choice::with_schema(schema).expect("chosen only in a build that has it")
            }
            Choice::Memory => Document::in_memory_with_schema(schema),
            #[cfg(feature = "yrs")]
            Choice::Yrs => Document::with_store(Box::new(crate::store::yrs::YrsStore::new()), schema)
                .expect("a fresh Yrs store takes the document's layout"),
        }
    }
}

pub fn fresh_store() -> Box<dyn Store> {
    match choice() {
        Choice::Default => default_choice::store().expect("chosen only in a build that has it"),
        Choice::Memory => Box::new(MemoryStore::new()),
        #[cfg(feature = "yrs")]
        Choice::Yrs => Box::new(crate::store::yrs::YrsStore::new()),
    }
}

pub fn capabilities() -> Capabilities {
    static CAPS: OnceLock<Capabilities> = OnceLock::new();
    *CAPS.get_or_init(|| fresh().capabilities())
}

pub const SKIP_LOG_VAR: &str = "PROSEFRAME_SKIP_LOG";

fn unless_skipped(has: bool, lacking: &str) -> bool {
    if has {
        return true;
    }
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("a test");
    eprintln!("skipped {test} on {}: {lacking}", store_name());
    if let Some(path) = std::env::var_os(SKIP_LOG_VAR) {
        log_skip(&path, test, lacking);
    }
    false
}

fn log_skip(path: &std::ffi::OsStr, test: &str, lacking: &str) {
    use std::io::Write as _;
    let exe = std::env::current_exe().ok();
    let stem = exe
        .as_deref()
        .and_then(std::path::Path::file_stem)
        .and_then(|s| s.to_str())
        .unwrap_or("a suite");
    let suite = stem.rsplit_once('-').map_or(stem, |(name, _hash)| name);
    let line = format!("{}\t{suite}::{test}\t{lacking}\n", store_name());
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(line.as_bytes()));
    if let Err(e) = written {
        panic!("{SKIP_LOG_VAR}={}: {e}", path.to_string_lossy());
    }
}

pub fn skip_unless_merge() -> bool {
    unless_skipped(capabilities().merge, "no merge")
}

pub fn skip_unless_history() -> bool {
    unless_skipped(capabilities().history, "no history")
}

pub fn skip_unless_persist() -> bool {
    unless_skipped(capabilities().persist, "no persist")
}

pub fn skip_unless_saved_changes() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    unless_skipped(*HAS.get_or_init(takes_saved_changes), "no saved changes")
}

fn takes_saved_changes() -> bool {
    let caps = capabilities();
    if !caps.merge || !caps.persist {
        return false;
    }
    let mut doc = fresh();
    let mut peer = doc.fork().expect("a store that merges forks");
    let since = peer.version();
    peer.insert(1, "a")
        .expect("an insert into a fresh document");
    let taken = peer
        .save_since(&since)
        .and_then(|bytes| doc.merge_saved(&bytes));
    match taken {
        Ok(()) => {
            assert_eq!(doc.text(), peer.text(), "merged saved changes");
            true
        }
        Err(crate::model::ModelError::Unsupported(_)) => false,
        Err(e) => panic!("{} failed to take saved changes: {e}", store_name()),
    }
}

pub fn skip_unless_detached_merge() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    unless_skipped(*HAS.get_or_init(merges_detached), "no detached merge")
}

fn merges_detached() -> bool {
    if !capabilities().merge {
        return false;
    }
    let mut doc = fresh();
    match doc.detach_for_merge() {
        Ok(copy) => {
            assert!(
                doc.attach_merged(copy).expect("a copy of its own store"),
                "an unchanged document takes its copy back"
            );
            true
        }
        Err(crate::model::ModelError::Unsupported(_)) => false,
        Err(e) => panic!("{} failed to detach a copy: {e}", store_name()),
    }
}

pub fn skip_unless_store(name: &str) -> bool {
    unless_skipped(
        store_name() == name,
        &format!("the fixture is {name}'s own format"),
    )
}

crate::model::pub_for_internals_item! {
    pub fn without_history(doc: &mut Document) -> Document {
        if doc.capabilities().merge {
            return doc.fork().expect("a store that merges forks");
        }
        doc.store.commit();
        let store = doc.store.clone_with_new_actor();
        let mut copy = doc
            .wrap_like(store)
            .expect("a copy of a document's store is a document");
        copy.undo.off = doc.undo.off;
        copy
    }
}

crate::model::pub_for_internals_item! {
    pub fn reload_with_schema(doc: &mut Document, schema: Schema) -> Document {
        if doc.capabilities().persist {
            return reload(&doc.save().expect("a store that persists saves"), schema).expect("reload");
        }
        doc.store.commit();
        let store = doc.store.clone_with_new_actor();
        Document::wrap(store, Arc::new(schema)).expect("a copy of a document's store is a document")
    }
}

crate::model::pub_for_internals_item! {
    pub fn reload(bytes: &[u8], schema: Schema) -> crate::model::Result<Document> {
        Document::open(load_store(bytes)?, schema)
    }
}

pub fn load_store(bytes: &[u8]) -> crate::model::Result<Box<dyn Store>> {
    Ok(match choice() {
        Choice::Default => {
            default_choice::load(bytes).expect("chosen only in a build that has it")?
        }
        Choice::Memory => {
            return Err(crate::model::ModelError::Unsupported(
                "loading; the in-memory store has no persistent form",
            ));
        }
        #[cfg(feature = "yrs")]
        Choice::Yrs => Box::new(crate::store::yrs::YrsStore::load(bytes)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_without_history_has_the_text_and_no_undo() {
        let mut doc = fresh();
        doc.insert(1, "abc").unwrap();
        assert!(doc.can_undo());
        let mut copy = without_history(&mut doc);
        assert_eq!(copy.text(), doc.text());
        assert_eq!(copy.id(), doc.id());
        assert_ne!(copy.actor_id(), doc.actor_id());
        assert!(!copy.can_undo());
        copy.insert(4, "d").unwrap();
        assert_eq!(doc.text(), "\u{fffc}abc", "the original is untouched");
        let reloaded = reload_with_schema(&mut doc, Schema::builtin());
        assert_eq!(reloaded.text(), doc.text());
        assert!(!reloaded.can_undo());
    }
}
