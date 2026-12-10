//! Test support: one switch deciding which store a test's documents live
//! on, so the same suites run on every store.
//!
//! A test builds its documents with [`fresh`] / [`fresh_with_schema`]
//! rather than naming a constructor. The store is the one the environment
//! variable [`STORE_VAR`] (`PROSEFRAME_STORE`) names: `memory` for the
//! in-memory store, or `automerge` when the crate is built with the
//! Automerge store (which is also the choice when the variable is unset).
//! Without the `automerge` feature `memory` is the only choice.
//!
//! A test that needs something a store may lack asks first and returns
//! early, which passes it, with a line on stderr naming the test, the
//! store and what it lacked (`--nocapture` shows them):
//!
//! ```text
//! if !skip_unless_merge() {
//!     return;
//! }
//! ```
//!
//! A pass that checked nothing must not go unseen, so when the variable
//! [`SKIP_LOG_VAR`] (`PROSEFRAME_SKIP_LOG`) names a file, every skip also
//! appends a line to it: the store, the test as `suite::test`, and what
//! the store lacked, separated by tabs. `ci/checks.sh` sets it, prints
//! what was skipped and fails when the tests that skip are not the ones
//! it expects.
//!
//! Fixtures that fork or save and load a document only to start from an
//! empty undo history use [`without_history`] and [`reload_with_schema`],
//! which do exactly that on a store with the capability and the
//! equivalent copy on one without. A test of saving and loading itself
//! opens the saved bytes with [`reload`], which loads them on this run's
//! store; a fixture written in one store's own format asks
//! [`skip_unless_store`] and loads it with that store's constructor.
//!
//! Compiled for this crate's unit tests, and for anyone else behind the
//! `testing` feature (a dev-dependency turns it on); it is not part of
//! the model's API. The store choice and the skips are `testing`'s; the
//! builders that hand out a model document ([`fresh`], [`reload`] and
//! the others) are public only with `internals`.

use std::sync::{Arc, OnceLock};

use crate::store::{MemoryStore, Store};

use crate::model::default_choice;
use crate::model::document::Document;
use crate::model::schema::Schema;
use crate::store::Capabilities;

/// The environment variable naming the store: `memory`, or the default
/// store's name.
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

/// The name of the store this run's documents live on.
pub fn store_name() -> &'static str {
    match choice() {
        Choice::Default => default_choice::NAME.expect("chosen only in a build that has it"),
        Choice::Memory => MemoryStore::NAME,
        #[cfg(feature = "yrs")]
        Choice::Yrs => crate::store::yrs::YrsStore::NAME,
    }
}

crate::model::pub_for_internals_item! {
    /// A fresh document under the built-in schema on this run's store.
    pub fn fresh() -> Document {
        fresh_with_schema(Schema::builtin())
    }
}

crate::model::pub_for_internals_item! {
    /// A fresh document under `schema` on this run's store.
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

/// A fresh, empty store of this run's kind, for a test that builds its
/// document on a store it wraps or keeps ([`Document::with_store`]).
pub fn fresh_store() -> Box<dyn Store> {
    match choice() {
        Choice::Default => default_choice::store().expect("chosen only in a build that has it"),
        Choice::Memory => Box::new(MemoryStore::new()),
        #[cfg(feature = "yrs")]
        Choice::Yrs => Box::new(crate::store::yrs::YrsStore::new()),
    }
}

/// What this run's store can do.
pub fn capabilities() -> Capabilities {
    static CAPS: OnceLock<Capabilities> = OnceLock::new();
    *CAPS.get_or_init(|| fresh().capabilities())
}

/// The environment variable naming the file every skip is appended to.
pub const SKIP_LOG_VAR: &str = "PROSEFRAME_SKIP_LOG";

fn skipped(lacking: &str) {
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("a test");
    eprintln!("skipped {test} on {}: {lacking}", store_name());
    if let Some(path) = std::env::var_os(SKIP_LOG_VAR) {
        log_skip(&path, test, lacking);
    }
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

/// True when this run's store can merge and fork; otherwise notes the
/// skip on stderr and answers false, and the test returns.
pub fn skip_unless_merge() -> bool {
    let has = capabilities().merge;
    if !has {
        skipped("no merge");
    }
    has
}

/// True when this run's store can read at an earlier version
/// (`cursor_at_version`, `position_at_version`); otherwise notes the
/// skip on stderr and answers false, and the test returns.
pub fn skip_unless_history() -> bool {
    let has = capabilities().history;
    if !has {
        skipped("no history");
    }
    has
}

/// True when this run's store can save and load; otherwise notes the
/// skip on stderr and answers false, and the test returns.
pub fn skip_unless_persist() -> bool {
    let has = capabilities().persist;
    if !has {
        skipped("no persist");
    }
    has
}

/// True when this run's store takes saved changes: it saves the changes
/// since a version ([`Document::save_since`]) and merges them, or a whole
/// save, into a replica ([`Document::merge_saved`]). Otherwise notes the
/// skip and answers false.
///
/// No [`Capabilities`] field says this, so the answer is what a fresh
/// document of this run's store does when asked: a store that answers
/// `Unsupported` lacks it, and any other error fails the test.
pub fn skip_unless_saved_changes() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    let has = *HAS.get_or_init(takes_saved_changes);
    if !has {
        skipped("no saved changes");
    }
    has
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

/// True when this run's store takes saved changes into a detached copy
/// ([`Document::detach_for_merge`]) and puts the copy back
/// ([`Document::attach_merged`]). Otherwise notes the skip and answers
/// false. Asked as [`skip_unless_saved_changes`] is.
pub fn skip_unless_detached_merge() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    let has = *HAS.get_or_init(merges_detached);
    if !has {
        skipped("no detached merge");
    }
    has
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

/// True when this run's store is the one named `name`; otherwise notes
/// the skip and answers false. For a test whose fixture is written in
/// that store's own format.
pub fn skip_unless_store(name: &str) -> bool {
    let is = store_name() == name;
    if !is {
        skipped(&format!("the fixture is {name}'s own format"));
    }
    is
}

crate::model::pub_for_internals_item! {
    /// A copy of `doc` with an empty undo history, for a fixture that builds
    /// a document with edits that must not be on its history.
    ///
    /// On a store that can merge this is [`Document::fork`], exactly. On one
    /// that cannot it is what a fork would be: the store copied under a new
    /// actor ([`crate::store::Store::clone_with_new_actor`]), read afresh,
    /// with the expansion configuration, clock, group window and history
    /// depth carried over as `fork` carries them.
    pub fn without_history(doc: &mut Document) -> Document {
        if doc.capabilities().merge {
            return doc.fork().expect("a store that merges forks");
        }
        doc.store.commit();
        let store = doc.store.clone_with_new_actor();
        let mut copy = Document::wrap(store, Arc::clone(&doc.schema))
            .expect("a copy of a document's store is a document");
        copy.expansion = doc.expansion.clone();
        copy.group_window_ms = doc.group_window_ms;
        copy.history_depth = doc.history_depth;
        copy.undo.off = doc.undo.off;
        copy.now_ms = doc.now_ms;
        copy
    }
}

crate::model::pub_for_internals_item! {
    /// `doc` read afresh under `schema`, as a fixture that saves and loads a
    /// document to drop its history and settings.
    ///
    /// On a store that persists this is [`Document::save`] then
    /// `Document::load_with_schema`, exactly. On one that does not it is
    /// what a load would be: the store copied under a new actor and read
    /// afresh with default settings.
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
    /// Open `bytes` saved by this run's store (`Document::save`) under
    /// `schema`: the store's own `load`, then [`Document::open`]. What
    /// `Document::load_with_schema` is on the Automerge store, for any store
    /// that persists, so a save-and-load test runs on each of them. A store
    /// without the `persist` capability answers
    /// [`ModelError::Unsupported`](crate::model::ModelError::Unsupported); a test
    /// asks [`skip_unless_persist`] first.
    pub fn reload(bytes: &[u8], schema: Schema) -> crate::model::Result<Document> {
        Document::open(load_store(bytes)?, schema)
    }
}

/// The store `bytes` saved by this run's store hold, loaded by that
/// store's own `load`, with no document on top: for a test that edits
/// the store the way another writer of the same Automerge or Yjs
/// document would, through the [`Store`] trait alone. The in-memory
/// store answers [`ModelError::Unsupported`](crate::model::ModelError::Unsupported).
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
