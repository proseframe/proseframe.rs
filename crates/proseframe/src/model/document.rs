//! The document: a [`Store`] plus the caches and bookkeeping that make it
//! an editor model.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;

use crate::store::{
    At, Capabilities, ChangeContext, Cursor, ElementId, Entry, Kind, MemoryStore, ObjectId, Scalar,
    Store, Value, Version,
};

use crate::model::blocks::Block;
use crate::model::error::{ModelError, Result};
use crate::model::instances::InstanceId;
use crate::model::patches::Pending;
use crate::model::range::Range;
use crate::model::repair::{Scope, drop_a_block_given_twice, give_leading_text_a_block};
use crate::model::schema::Schema;
use crate::model::spans::SpanCache;
use crate::model::undo::{Step, StepMap, UndoState};

pub(crate) const DEFAULT_NEW_GROUP_DELAY_MS: u64 = 500;

pub(crate) const DEFAULT_HISTORY_DEPTH: usize = 100;

/// Identity of a document, shared by all its replicas and stable across
/// save and load. A UUID string.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentId(String);

impl DocumentId {
    /// A fresh random (v4) id.
    pub fn new() -> DocumentId {
        DocumentId(uuid::Uuid::new_v4().to_string())
    }

    /// The id as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Wrap an existing id string.
    pub fn from_string(s: impl Into<String>) -> DocumentId {
        DocumentId(s.into())
    }
}

impl Default for DocumentId {
    fn default() -> Self {
        DocumentId::new()
    }
}

impl fmt::Display for DocumentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What one mutation, merge, undo or redo did to the document, for a view
/// that wants to invalidate only what changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The blocks whose content or attributes changed, as a half-open range
    /// of block indices in the numbering *after* the change. Empty when only
    /// something beside the text changed.
    pub blocks: Range,
    /// True when blocks were added or removed, so every block from
    /// `blocks.start` onward may have a new index.
    pub structure_changed: bool,
    /// The instances whose marks this change put, took off, moved or
    /// stretched: an annotation's or inline atom's text typed into,
    /// deleted from, marked or unmarked.
    pub annotations: Touched<InstanceId>,
    /// The side objects ([`crate::model::objects`]) this change wrote, so
    /// a plugin mirroring one table re-reads only the table that moved and
    /// a cache reading one object keeps its answers when another is
    /// written. A mark's move writes none.
    pub objects: Touched<String>,
    /// How many blocks the document had once this change was made. A
    /// reader taking several records at once needs it to tell how far
    /// each one moved the blocks after it: `blocks` is in the numbering
    /// after *this* change, not after the last one.
    pub block_count: usize,
}

/// What a [`Change`] says it touched of one kind of named thing
/// ([`Change::annotations`], [`Change::objects`]): these names, or that the
/// names are not known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Touched<T> {
    /// These, sorted, each once; none when the list is empty.
    Named(Vec<T>),
    /// Any of them may have changed: the document was read again whole
    /// (a merge it could not follow), so a reader that must not miss one
    /// reads every one again.
    Unknown,
}

impl<T> Default for Touched<T> {
    fn default() -> Touched<T> {
        Touched::Named(Vec::new())
    }
}

impl<T> Touched<T> {
    /// Nothing of this kind touched.
    pub fn none() -> Touched<T> {
        Touched::default()
    }

    /// True when nothing of this kind was touched: no names, and not
    /// [`Touched::Unknown`].
    pub fn is_empty(&self) -> bool {
        matches!(self, Touched::Named(names) if names.is_empty())
    }

    /// True when the names are not known.
    pub fn is_unknown(&self) -> bool {
        matches!(self, Touched::Unknown)
    }

    /// The names given: none when they are [`Touched::Unknown`].
    pub fn named(&self) -> &[T] {
        match self {
            Touched::Named(names) => names,
            Touched::Unknown => &[],
        }
    }

    /// True when `name` may have changed: it is named, or the names are
    /// not known.
    pub fn includes<Q>(&self, name: &Q) -> bool
    where
        T: std::borrow::Borrow<Q>,
        Q: PartialEq + ?Sized,
    {
        match self {
            Touched::Named(names) => names.iter().any(|n| n.borrow() == name),
            Touched::Unknown => true,
        }
    }
}

/// A place in a document's record of [`Change`]s, for a reader that takes
/// them at its own pace rather than draining them: a view keeps one, so
/// every change reaches
/// it however the change was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeMark {
    log: u64,
    count: u64,
}

/// Which state a document is in ([`Contents::stamp`](crate::model::Contents::stamp)): an opaque key
/// for an answer kept beside the document, equal only for the same document in the same state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    log: u64,
    count: u64,
    writes: u64,
}

const CHANGES_KEPT: usize = 1024;

static NEXT_CHANGE_LOG: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn new_change_log() -> u64 {
    NEXT_CHANGE_LOG.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A rich-text document. See the crate docs for the model.
pub struct Document {
    pub(crate) store: Box<dyn Store>,
    pub(crate) content: ObjectId,
    pub(crate) meta: ObjectId,
    id: DocumentId,
    pub(crate) schema: Arc<Schema>,
    pub(crate) cache: SpanCache,
    pub(crate) tables_memo: std::cell::RefCell<Option<crate::model::tables::TableMemo>>,
    pub(crate) payloads:
        BTreeMap<crate::model::instances::InstanceId, crate::model::instances::Payload>,
    pub(crate) payloads_dirty: bool,
    pub(crate) written_payloads: Vec<(
        crate::model::instances::InstanceId,
        crate::model::instances::Payload,
    )>,
    pub(crate) expansion: HashMap<String, crate::model::marks::Expansion>,
    pub(crate) selection: crate::model::cursor::KeptSelection,
    pub(crate) undo: UndoState,
    pub(crate) journal: Vec<Step>,
    pub(crate) step_maps: Vec<StepMap>,
    pub(crate) new_markers: std::collections::HashSet<ObjectId>,
    pub(crate) now_ms: u64,
    pub(crate) group_window_ms: u64,
    pub(crate) history_depth: usize,
    pub(crate) pending: Pending,
    changes: Vec<Change>,
    touches: Vec<crate::model::changes::Touches>,
    written_in: Vec<Option<u64>>,
    changes_first: u64,
    changes_taken: u64,
    change_log: u64,
    scratch_of: Option<ChangeMark>,
    commands: Commands,
    asking: std::cell::RefCell<Asking>,
    pub(crate) snapshot: Option<SpanCache>,
    pub(crate) queued: Vec<crate::model::patches::CacheOp>,
    pub(crate) inserted: bool,
    pub(crate) typed: Vec<Typed>,
    pub(crate) merged_marks: BTreeSet<String>,
    pub(crate) listed_letters_arrived: Vec<(ElementId, String)>,
    pub(crate) checked: Option<ChangeMark>,
    pub(crate) repaired: Option<(ChangeMark, usize)>,
    merged_version: Option<Version>,
    through_queue: bool,
    text_waits_for_a_block: bool,
    pub(crate) splices: Option<SpliceLog>,
    pub(crate) inline_splits: Vec<crate::model::InstanceId>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Commands {
    depth: u32,
    last: u64,
}

#[derive(Debug, Default)]
struct Asking {
    first: Option<Vec<std::ops::Range<usize>>>,
    left: Vec<usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct Typed {
    pub(crate) first: ElementId,
    pub(crate) last: ElementId,
    pub(crate) at: usize,
    pub(crate) len: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SpliceLog {
    pub(crate) edits: Vec<crate::model::fields::Splice>,
    pub(crate) mark: usize,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("id", &self.id)
            .field("actor", &self.actor_id())
            .field("len", &self.len())
            .field("blocks", &self.cache.block_count())
            .field("annotations", &self.payloads.len())
            .finish_non_exhaustive()
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Map => "map",
        Kind::List => "list",
        Kind::Text => "text",
    }
}

impl Document {
    pub_for_internals_item! {
        fn in_memory() -> Document {
            Document::in_memory_with_schema(Schema::builtin())
        }
    }

    pub_for_internals_item! {
        fn in_memory_with_schema(schema: Schema) -> Document {
            Document::with_store(Box::new(MemoryStore::new()), schema)
                .expect("a fresh in-memory store takes the document's layout")
        }
    }

    pub_for_internals_item! {
        fn with_store(mut store: Box<dyn Store>, schema: Schema) -> Result<Document> {
            if store.keys(&ObjectId::root()).is_empty() {
                Document::write_layout(store.as_mut(), &schema, DocumentId::new(), &[])?;
            }
            Document::wrap(store, Arc::new(schema))
        }
    }

    pub(crate) fn create(
        mut store: Box<dyn Store>,
        schema: Arc<Schema>,
        id: DocumentId,
        meta: &[(String, Value)],
    ) -> Result<Document> {
        if !store.keys(&ObjectId::root()).is_empty() {
            return Err(ModelError::Invariant(
                "a document is created on an empty store".into(),
            ));
        }
        Document::write_layout(store.as_mut(), &schema, id, meta)?;
        Document::wrap(store, schema)
    }

    pub(crate) fn set_commit_context(&mut self, context: Option<&ChangeContext>) {
        self.store.set_commit_context(context);
    }

    pub_for_internals_item! {
        fn open(store: Box<dyn Store>, schema: Schema) -> Result<Document> {
            Document::wrap(store, Arc::new(schema))
        }
    }

    fn write_layout(
        store: &mut dyn Store,
        schema: &Schema,
        id: DocumentId,
        meta: &[(String, Value)],
    ) -> Result<()> {
        let root = ObjectId::root();
        store.put(&root, "id", Scalar::from(id.as_str()))?;
        store.put_object(&root, "content", Kind::Text)?;
        let meta_map = store.put_object(&root, "meta", Kind::Map)?;
        for (key, value) in meta {
            put_meta(store, &meta_map, key, value)?;
        }
        store.put_object(&root, "objects", Kind::Map)?;
        store.insert_block(0, &Block::new(schema.default_block_name()).to_map())?;
        store.commit();
        Ok(())
    }

    pub(crate) fn wrap_like(&self, store: Box<dyn Store>) -> Result<Document> {
        self.like(Document::wrap(store, Arc::clone(&self.schema))?)
    }

    fn like(&self, mut d: Document) -> Result<Document> {
        d.expansion = self.expansion.clone();
        d.group_window_ms = self.group_window_ms;
        d.history_depth = self.history_depth;
        d.now_ms = self.now_ms;
        Ok(d)
    }

    pub(crate) fn wrap(store: Box<dyn Store>, schema: Arc<Schema>) -> Result<Document> {
        Document::wrap_with(store, schema, None)
    }

    fn wrap_with(
        mut store: Box<dyn Store>,
        schema: Arc<Schema>,
        cache: Option<SpanCache>,
    ) -> Result<Document> {
        let root = ObjectId::root();
        let id = match store.get(&root, At::Key("id")) {
            Some(Entry::Scalar(Scalar::Str(s))) => DocumentId::from_string(s),
            _ => return Err(ModelError::Invariant("document has no id".into())),
        };
        let object = |key: &str, kind: Kind| -> Result<ObjectId> {
            match store.get(&root, At::Key(key)) {
                Some(Entry::Object(obj, k)) if k == kind => Ok(obj),
                _ => Err(ModelError::Invariant(format!(
                    "document has no `{key}` {}",
                    kind_name(kind)
                ))),
            }
        };
        let content = object("content", Kind::Text)?;
        let meta = object("meta", Kind::Map)?;
        if schema.has_text_attrs() && !store.capabilities().field_texts {
            return Err(ModelError::Unsupported(
                "text attributes; this document's store has no field_texts capability",
            ));
        }
        let gave = give_leading_text_a_block(store.as_mut(), &schema)?;
        if gave {
            store.commit();
        }
        let cache = match cache {
            Some(cache) if !gave => cache,
            _ => SpanCache::rebuild(store.as_ref(), &schema)?,
        };
        let mut document = Document {
            store,
            content,
            meta,
            id,
            schema,
            cache,
            tables_memo: std::cell::RefCell::new(None),
            payloads: BTreeMap::new(),
            payloads_dirty: false,
            written_payloads: Vec::new(),
            expansion: HashMap::new(),
            selection: Default::default(),
            undo: UndoState::default(),
            journal: Vec::new(),
            step_maps: Vec::new(),
            new_markers: Default::default(),
            now_ms: 0,
            group_window_ms: DEFAULT_NEW_GROUP_DELAY_MS,
            history_depth: DEFAULT_HISTORY_DEPTH,
            pending: Pending::default(),
            changes: Vec::new(),
            touches: Vec::new(),
            written_in: Vec::new(),
            changes_first: 0,
            changes_taken: 0,
            change_log: new_change_log(),
            scratch_of: None,
            commands: Commands::default(),
            asking: std::cell::RefCell::new(Asking::default()),
            snapshot: None,
            queued: Vec::new(),
            inserted: false,
            typed: Vec::new(),
            merged_marks: BTreeSet::new(),
            listed_letters_arrived: Vec::new(),
            checked: None,
            repaired: None,
            merged_version: None,
            through_queue: false,
            text_waits_for_a_block: false,
            splices: None,
            inline_splits: Vec::new(),
        };
        document.load_payloads();
        document.repair_merged_structure(Some(Scope::Everywhere), true);
        document.changes.clear();
        document.touches.clear();
        document.written_in.clear();
        if document.checked.is_some() {
            document.checked = Some(document.change_mark());
        }
        Ok(document)
    }

    /// What this document's store can do beyond editing: whether
    /// `Self::merge` and `Self::fork` work (`merge`), whether
    /// `Self::save` does (`persist`), and whether
    /// [`Self::cursor_at_version`] and [`Self::position_at_version`] do
    /// (`history`).
    pub fn capabilities(&self) -> Capabilities {
        self.store.capabilities()
    }

    /// The store this document is kept in, to read from it.
    pub fn store(&self) -> &dyn Store {
        self.store.as_ref()
    }

    pub_for_internals_item! {
        fn fork(&mut self) -> Result<Document> {
            if !self.store.capabilities().merge {
                return Err(ModelError::Unsupported(
                    "forking a replica; this document's store has no merge capability",
                ));
            }
            self.ensure_mirrored();
            let store = self.store.replicated()?.fork()?;
            let copy = Document::wrap_with(
                store,
                Arc::clone(&self.schema),
                Some(self.cache.clone()),
            )?;
            let mut d = self.like(copy)?;
            d.undo.off = self.undo.off;
            Ok(d)
        }
    }

    pub_for_internals_item! {
        #[must_use]
        fn scratch_copy(&self) -> Document {
            Document {
                store: self.store.clone_with_new_actor(),
                content: self.content.clone(),
                meta: self.meta.clone(),
                id: self.id.clone(),
                schema: Arc::clone(&self.schema),
                cache: self.cache.clone(),
                tables_memo: std::cell::RefCell::new(None),
                payloads: self.payloads.clone(),
                payloads_dirty: self.payloads_dirty,
                written_payloads: Vec::new(),
                expansion: self.expansion.clone(),
                selection: self.selection.clone(),
                undo: self.undo.clone(),
                journal: Vec::new(),
                step_maps: Vec::new(),
                new_markers: Default::default(),
                now_ms: self.now_ms,
                group_window_ms: self.group_window_ms,
                history_depth: self.history_depth,
                pending: Pending::default(),
                changes: Vec::new(),
                touches: Vec::new(),
                written_in: Vec::new(),
                changes_first: 0,
                changes_taken: 0,
                change_log: new_change_log(),
                scratch_of: Some(if self.pending.is_empty() {
                    self.change_mark()
                } else {
                    ChangeMark {
                        log: new_change_log(),
                        count: 0,
                    }
                }),
                commands: Commands::default(),
                asking: std::cell::RefCell::new(Asking::default()),
                snapshot: None,
                queued: Vec::new(),
                inserted: false,
                typed: Vec::new(),
                merged_marks: BTreeSet::new(),
                listed_letters_arrived: Vec::new(),
                checked: None,
                repaired: None,
                merged_version: self.merged_version.clone(),
                through_queue: self.through_queue,
                text_waits_for_a_block: self.text_waits_for_a_block,
                splices: self.splices.as_ref().map(|_| SpliceLog::default()),
                inline_splits: Vec::new(),
            }
        }
    }

    pub_for_internals_item! {
        fn merge(&mut self, other: &mut Document) -> Result<()> {
            if other.id != self.id {
                return Err(ModelError::DocumentMismatch {
                    expected: self.id.to_string(),
                    actual: other.id.to_string(),
                });
            }
            self.refuse_beside_the_queue()?;
            if !self.store.capabilities().merge {
                return Err(ModelError::Unsupported(
                    "merging replicas; this document's store has no merge capability",
                ));
            }
            self.merge_with(|store| store.replicated()?.merge(other.store.as_mut()))
        }
    }

    pub(crate) fn hand_on_through_the_queue(&mut self) {
        self.through_queue = true;
    }

    fn refuse_beside_the_queue(&self) -> Result<()> {
        if self.through_queue {
            return Err(ModelError::Unsupported(
                "the old sync calls on a document whose handle's queue hands on its changes \
                 (`Document::deliver`, `Document::receive`)",
            ));
        }
        Ok(())
    }

    pub_for_internals_item! {
        fn save_since(&mut self, version: &Version) -> Result<Vec<u8>> {
            self.refuse_beside_the_queue()?;
            if !self.store.capabilities().persist {
                return Err(ModelError::Unsupported(
                    "saving changes; this document's store has no persist capability",
                ));
            }
            Ok(self.store.persistent()?.save_since(version)?)
        }
    }

    pub_for_internals_item! {
        fn merge_saved(&mut self, bytes: &[u8]) -> Result<()> {
            self.refuse_beside_the_queue()?;
            if !self.store.capabilities().merge {
                return Err(ModelError::Unsupported(
                    "merging saved changes; this document's store has no merge capability",
                ));
            }
            self.merge_with(|store| store.replicated()?.merge_saved(bytes))
        }
    }

    pub_for_internals_item! {
        fn detach_for_merge(&mut self) -> Result<Box<dyn crate::store::Detached>> {
            self.refuse_beside_the_queue()?;
            if !self.store.capabilities().merge {
                return Err(ModelError::Unsupported(
                    "merging saved changes; this document's store has no merge capability",
                ));
            }
            Ok(self.store.background_merge()?.detach()?)
        }
    }

    pub_for_internals_item! {
        fn attach_merged(&mut self, merged: Box<dyn crate::store::Detached>) -> Result<bool> {
            self.refuse_beside_the_queue()?;
            if !self.store.capabilities().merge {
                return Err(ModelError::Unsupported(
                    "merging saved changes; this document's store has no merge capability",
                ));
            }
            if self.store.version() != merged.base() {
                return Ok(false);
            }
            self.merge_with(|store| store.background_merge()?.attach(merged))?;
            Ok(true)
        }
    }

    /// The version the last merge reached before this replica wrote
    /// anything after it: every change that merge took in, and every change
    /// this replica had made before it, but none of the repair
    /// `Self::merge` writes.
    pub fn merged_version(&self) -> Option<Version> {
        self.merged_version.clone()
    }

    fn merge_with(
        &mut self,
        take: impl FnOnce(&mut dyn Store) -> crate::store::Result<()>,
    ) -> Result<()> {
        self.take_in(take).1
    }

    pub(crate) fn take_in<T>(
        &mut self,
        take: impl FnOnce(&mut dyn Store) -> crate::store::Result<T>,
    ) -> (Option<T>, Result<()>) {
        let before = self.store.version();
        self.begin_edit();
        self.activate_log();
        let (taken, merged) = match take(self.store.as_mut()) {
            Ok(taken) => (Some(taken), Ok(())),
            Err(e) => (None, Err(ModelError::from(e))),
        };
        let after = self.store.version();
        if after != before {
            self.note_store_write();
        }
        self.note_store_commit();
        if taken.is_some() {
            self.merged_version = Some(after);
        }
        self.undo.taking_in = true;
        let settled = self.settle_merge(merged);
        if std::mem::take(&mut self.undo.taking_in) && taken.is_some() {
            self.note_everything_written();
        }
        (taken, settled)
    }

    pub(crate) fn detach_copy(&mut self) -> Result<Box<dyn crate::store::Detached>> {
        Ok(self.store.background_merge()?.detach()?)
    }

    pub(crate) fn store_mut(&mut self) -> &mut dyn Store {
        self.store.as_mut()
    }

    pub(crate) fn owes_leading_block(&self) -> bool {
        self.text_waits_for_a_block
    }

    pub(crate) fn give_waiting_text_its_block(&mut self) -> Result<()> {
        if !self.text_waits_for_a_block {
            return Ok(());
        }
        self.begin_edit();
        self.activate_log();
        self.settle_merge(Ok(()))
    }

    fn settle_merge(&mut self, merged: Result<()>) -> Result<()> {
        let store = self.store.as_mut();
        let settled = store
            .tier()
            .replicated()
            .map_or(Ok(false), |store| store.settle_marks());
        let given = settled
            .map_err(ModelError::from)
            .and_then(|wrote| Ok(give_leading_text_a_block(store, &self.schema)? | wrote))
            .and_then(|wrote| Ok(drop_a_block_given_twice(store, &self.schema)? | wrote));
        if given.as_ref().is_ok_and(|wrote| *wrote) {
            self.note_store_write();
        }
        if let Err(refused) = given {
            self.drop_merge_patches();
            self.rebuild_cache();
            self.keep_new_aliases();
            self.flush_pending();
            self.checked = None;
            self.text_waits_for_a_block = true;
            if merged.is_ok() {
                self.undo.merges += 1;
            }
            return Err(refused);
        }
        if std::mem::take(&mut self.text_waits_for_a_block) {
            self.drop_merge_patches();
            self.rebuild_cache();
            self.keep_new_aliases();
            self.flush_pending();
        } else {
            self.commit_edit();
        }
        if merged.is_err() {
            self.checked = None;
        }
        merged?;
        self.undo.merges += 1;
        self.separate_restored_copies();
        self.take_marks_off_letters_not_listed();
        self.repair_merged_structure(self.scope_to_check(), true);
        Ok(())
    }

    fn drop_merge_patches(&mut self) {
        self.store.take_patches();
        self.inserted = false;
        self.snapshot = None;
        self.queued.clear();
        self.store.commit();
        self.note_store_commit();
    }

    pub(crate) fn begin_edit(&mut self) {
        self.inserted = false;
        self.typed.clear();
        if let Some(log) = &mut self.splices {
            log.mark = log.edits.len();
        }
    }

    pub_for_internals_item! {
        fn record_splices(&mut self, on: bool) {
            self.splices = on.then(SpliceLog::default);
        }
    }

    pub_for_internals_item! {
        fn take_recorded_splices(&mut self) -> Vec<crate::model::fields::Splice> {
            match &mut self.splices {
                Some(log) => {
                    log.mark = 0;
                    std::mem::take(&mut log.edits)
                }
                None => Vec::new(),
            }
        }
    }

    pub(crate) fn note_splice(&mut self, pos: usize, delete: usize, insert: &str) {
        if let Some(log) = &mut self.splices {
            log.edits.push(crate::model::fields::Splice {
                at: pos.saturating_sub(1),
                delete,
                insert: insert.to_owned(),
            });
        }
    }

    pub(crate) fn activate_log(&mut self) {
        if self.inserted {
            return;
        }
        self.ensure_mirrored();
        self.store.begin_log();
        self.inserted = true;
    }

    pub(crate) fn settle_cache(&mut self) {
        if self.inserted {
            let patches = self.store.take_patches();
            if std::mem::take(&mut self.undo.taking_in) {
                let cleared = self.store.tier().replicated();
                let cleared = cleared.map_or_else(Vec::new, |store| store.marks_cleared());
                self.note_merged_writes(&patches, cleared);
                self.note_merged_marks(&patches);
                self.note_listed_letters_arrived(&patches);
            }
            if let Some(snapshot) = self.snapshot.take() {
                self.cache = snapshot;
            }
            self.queued.clear();
            if !patches.is_empty() && self.apply_patches(&patches).is_err() {
                self.rebuild_cache();
            }
            let typed = std::mem::take(&mut self.typed);
            self.take_bodyless_marks_off(&typed, &patches);
            #[cfg(debug_assertions)]
            self.check_typed_marks(&typed);
        } else {
            for op in std::mem::take(&mut self.queued) {
                self.apply_queued(op);
            }
        }
        self.inserted = false;
    }

    fn note_merged_marks(&mut self, patches: &[crate::store::Patch]) {
        for patch in patches {
            let names: Vec<&String> = match &patch.action {
                crate::store::PatchAction::Mark { ranges } => {
                    ranges.iter().map(|(_, name, _)| name).collect()
                }
                crate::store::PatchAction::SpliceText { marks, .. } => marks.keys().collect(),
                _ => continue,
            };
            for name in names {
                if self.schema.instance_id_of(name).is_some() {
                    self.merged_marks.insert(name.clone());
                }
            }
        }
    }

    fn take_bodyless_marks_off(&mut self, typed: &[Typed], patches: &[crate::store::Patch]) {
        let bodyless: BTreeSet<String> = patches
            .iter()
            .filter(|patch| patch.obj == self.content)
            .filter_map(|patch| match &patch.action {
                crate::store::PatchAction::SpliceText { marks, .. } => Some(marks.keys()),
                _ => None,
            })
            .flatten()
            .filter(|name| self.is_bodyless_annotation(name))
            .cloned()
            .collect();
        if bodyless.is_empty() {
            return;
        }
        for typed in typed {
            let (Some(first), Some(last)) = (
                self.typed_position(&typed.first, typed.at),
                self.typed_position(&typed.last, typed.at + typed.len - 1),
            ) else {
                continue;
            };
            let carried: Vec<String> = self
                .cache
                .run_at(first)
                .map(|run| run.instances.keys().map(|id| id.stored_name()).collect())
                .unwrap_or_default();
            for name in carried.into_iter().filter(|name| bodyless.contains(name)) {
                let range = Range::new(first, last.max(first) + 1);
                let expand = self.expand_for(&name);
                if self
                    .store
                    .mark(range.start..range.end, &name, None, expand)
                    .is_err()
                {
                    self.rebuild_cache();
                    continue;
                }
                self.note_store_write();
                self.apply_queued(crate::model::patches::CacheOp::Mark {
                    range,
                    name,
                    value: None,
                });
            }
        }
    }

    fn is_bodyless_annotation(&self, name: &str) -> bool {
        self.schema
            .instance_id_of(name)
            .is_some_and(|id| self.schema.annotation_mark(id.family()).is_some())
            && !self.has_object(name)
    }

    fn typed_position(&self, id: &ElementId, at: usize) -> Option<usize> {
        let here = |at: usize| self.store.element_at(at).is_some_and(|(_, at)| at == *id);
        if here(at) {
            return Some(at);
        }
        self.store
            .position(&Cursor::after(id))
            .ok()
            .filter(|&at| here(at))
    }

    #[cfg(debug_assertions)]
    fn check_typed_marks(&mut self, typed: &[Typed]) {
        let Some(at) = self.repair_typed_marks(typed) else {
            return;
        };
        #[cfg(any(test, feature = "internals"))]
        panic!("the patch for the letter typed at {at} gave it other marks than the store reads");
        #[cfg(not(any(test, feature = "internals")))]
        tracing::error!(
            document = %self.id,
            at,
            "the patch for a typed letter gave it other marks than the store reads; the cache was read again"
        );
    }

    #[cfg(debug_assertions)]
    fn repair_typed_marks(&mut self, typed: &[Typed]) -> Option<usize> {
        use crate::model::spans::TextRun;
        let differs = crate::store::outside_the_pass_count(|| {
            typed.iter().find_map(|typed| {
                let at = self.typed_position(&typed.first, typed.at)?;
                let stored =
                    TextRun::from_markset(String::new(), &self.store.marks_at(at), &self.schema);
                (self.cache.run_at(at).map(TextRun::marks) != Some(stored.marks())).then_some(at)
            })
        });
        if differs.is_some() {
            self.rebuild_cache();
        }
        differs
    }

    pub(crate) fn commit_edit(&mut self) {
        self.settle_cache();
        self.store.commit();
        self.note_store_commit();
        self.keep_new_aliases();
        self.flush_pending();
    }

    /// The document's identity.
    pub fn id(&self) -> DocumentId {
        self.id.clone()
    }

    /// The schema this document is edited under.
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    pub_for_internals_item! {
        fn version(&mut self) -> Version {
            let version = self.store.version();
            self.note_store_commit();
            version
        }
    }

    /// This replica's actor id, as the store writes it (hex for an
    /// Automerge store).
    pub fn actor_id(&self) -> String {
        self.store.actor()
    }

    pub_for_internals_item! {
        fn save(&mut self) -> Result<Vec<u8>> {
            if !self.store.capabilities().persist {
                return Err(ModelError::Unsupported(
                    "saving; this document's store has no persist capability",
                ));
            }
            Ok(self.store.persistent()?.save()?)
        }
    }

    pub_for_internals_item! {
        fn set_time_ms(&mut self, now_ms: u64) {
            self.now_ms = now_ms;
        }
    }

    pub_for_internals_item! {
        fn set_group_window_ms(&mut self, window_ms: u64) {
            self.group_window_ms = window_ms;
        }
    }

    pub_for_internals_item! {
        fn set_history_depth(&mut self, depth: usize) {
            self.history_depth = depth;
        }
    }

    pub_for_internals_item! {
        fn take_changes(&mut self) -> Vec<Change> {
            let from = (self.changes_taken - self.changes_first) as usize;
            let taken = self.changes[from..].to_vec();
            self.changes_taken = self.change_mark().count;
            self.trim_changes();
            taken
        }
    }

    /// True when changes are waiting to be taken.
    #[cfg(feature = "internals")]
    pub fn has_changes(&self) -> bool {
        self.changes_taken < self.change_mark().count
    }

    pub_for_internals_item! {
        fn change_mark(&self) -> ChangeMark {
            ChangeMark {
                log: self.change_log,
                count: self.changes_first + self.changes.len() as u64,
            }
        }
    }

    pub_for_internals_item! {
        fn changes_since(&self, mark: ChangeMark) -> Option<&[Change]> {
            let from = self.record_index(mark)?;
            self.changes.get(from..)
        }
    }

    /// Which state the document is in.
    pub fn stamp(&self) -> Stamp {
        let mark = self.change_mark();
        Stamp {
            log: mark.log,
            count: mark.count,
            writes: self.undo.writes,
        }
    }

    pub(crate) fn touches_since(
        &self,
        mark: ChangeMark,
    ) -> Option<&[crate::model::changes::Touches]> {
        let from = self.record_index(mark)?;
        self.touches.get(from..)
    }

    pub(crate) fn begin_command(&mut self) {
        if self.commands.depth == 0 {
            self.commands.last += 1;
        }
        self.commands.depth += 1;
    }

    pub(crate) fn end_command(&mut self) {
        self.commands.depth = self.commands.depth.saturating_sub(1);
    }

    pub(crate) fn running_command(&self) -> Option<u64> {
        (self.commands.depth > 0).then_some(self.commands.last)
    }

    pub(crate) fn asking_first<T>(
        &self,
        first: Option<&[std::ops::Range<usize>]>,
        ask: impl FnOnce() -> T,
    ) -> (T, Vec<usize>) {
        let outer = std::mem::replace(
            &mut *self.asking.borrow_mut(),
            Asking {
                first: first.map(<[std::ops::Range<usize>]>::to_vec),
                left: Vec::new(),
            },
        );
        let answer = ask();
        let mut left = std::mem::replace(&mut *self.asking.borrow_mut(), outer).left;
        left.sort_unstable();
        left.dedup();
        (answer, left)
    }

    pub(crate) fn wanted_first(&self, block: usize) -> bool {
        self.asking
            .borrow()
            .first
            .as_ref()
            .is_none_or(|first| first.iter().any(|blocks| blocks.contains(&block)))
    }

    pub(crate) fn leave_for_later(&self, blocks: impl IntoIterator<Item = usize>) {
        let mut asking = self.asking.borrow_mut();
        if asking.first.is_some() {
            asking.left.extend(blocks);
        }
    }

    pub(crate) fn written_beside_text_in(&self, command: u64, mark: ChangeMark) -> bool {
        let Some(from) = self.record_index(mark) else {
            return true;
        };
        let written = self.written_in.get(from..).unwrap_or_default();
        self.changes
            .get(from..)
            .unwrap_or_default()
            .iter()
            .zip(written)
            .any(|(change, &written)| {
                written == Some(command)
                    && !(change.objects.is_empty() && change.annotations.is_empty())
            })
    }

    pub(crate) fn is_scratch(&self) -> bool {
        self.scratch_of.is_some()
    }

    fn record_index(&self, mark: ChangeMark) -> Option<usize> {
        if self.scratch_of == Some(mark) {
            return (self.changes_first == 0).then_some(0);
        }
        if mark.log != self.change_log || mark.count < self.changes_first {
            return None;
        }
        Some((mark.count - self.changes_first) as usize)
    }

    pub(crate) fn record_change(
        &mut self,
        change: Change,
        touches: crate::model::changes::Touches,
    ) {
        self.changes.push(change);
        self.touches.push(touches);
        self.written_in.push(self.running_command());
        self.trim_changes();
    }

    fn trim_changes(&mut self) {
        let end = self.change_mark().count;
        let keep_from = self
            .changes_taken
            .min(end.saturating_sub(CHANGES_KEPT as u64));
        let forget = (keep_from.saturating_sub(self.changes_first)) as usize;
        if forget >= CHANGES_KEPT {
            self.changes.drain(..forget);
            self.touches.drain(..forget);
            self.written_in.drain(..forget);
            self.changes_first = keep_from;
        }
    }

    /// Total length in positions (block markers count as one).
    pub fn len(&self) -> usize {
        self.cache.total_len()
    }

    /// True when the document holds no text (only the root marker).
    pub fn is_empty(&self) -> bool {
        self.len() <= 1
    }

    pub_for_internals_item! {
        fn set_meta(&mut self, key: &str, value: impl Into<Value>) -> Result<()> {
            let value = value.into();
            let held = matches!(
                (&value, self.store.get(&self.meta, At::Key(key))),
                (Value::Scalar(new), Some(Entry::Scalar(old))) if *new == old
            ) && self.store.get_all(&self.meta, At::Key(key)).len() == 1;
            put_meta(self.store.as_mut(), &self.meta, key, &value)?;
            if !held {
                self.note_store_write();
            }
            self.store.commit();
            self.note_store_commit();
            Ok(())
        }
    }

    /// Read a string from the `meta` map.
    pub fn meta(&self, key: &str) -> Option<String> {
        match self.store.get(&self.meta, At::Key(key))? {
            Entry::Scalar(Scalar::Str(s)) => Some(s),
            _ => None,
        }
    }

    /// Read any value from the `meta` map, a map or list read whole.
    pub fn meta_value(&self, key: &str) -> Option<Value> {
        match self.store.get(&self.meta, At::Key(key))? {
            Entry::Scalar(scalar) => Some(Value::Scalar(scalar)),
            Entry::Object(id, _) => self.store.hydrate(&id).ok(),
        }
    }

    pub(crate) fn check_pos(&self, pos: usize) -> Result<()> {
        if pos == 0 || pos > self.len() {
            return Err(ModelError::InvalidPosition(pos));
        }
        Ok(())
    }

    pub(crate) fn check_range(&self, range: &Range) -> Result<()> {
        if range.start == 0 || range.start > range.end || range.end > self.len() {
            return Err(ModelError::InvalidRange(*range));
        }
        Ok(())
    }

    pub(crate) fn check_mark_range(&self, range: &Range) -> Result<()> {
        self.check_range(range)?;
        if range.is_empty() {
            return Err(ModelError::InvalidRange(*range));
        }
        Ok(())
    }

    pub_for_internals_item! {
        fn insert(&mut self, pos: usize, s: &str) -> Result<()> {
            self.check_pos(pos)?;
            let n = s.chars().count();
            if n == 0 {
                return Ok(());
            }
            self.check_text_allowed(pos.saturating_sub(1))?;
            self.check_text_edit(Range::new(pos, pos), s)?;
            self.record(|d| {
                d.p_insert_text(pos, s)?;
                d.take_typed_letters_off_lists(pos, n)
            })
        }
    }

    pub_for_internals_item! {
        fn delete(&mut self, range: impl Into<Range>) -> Result<()> {
            let range = range.into();
            self.check_range(&range)?;
            if range.is_empty() {
                return Ok(());
            }
            self.check_join_allowed(&range)?;
            self.check_text_edit(range, "")?;
            self.record(|d| d.p_delete(range.start, range.len()))
        }
    }

    pub_for_internals_item! {
        fn replace(&mut self, range: impl Into<Range>, s: &str) -> Result<()> {
            let range = range.into();
            self.check_range(&range)?;
            if !s.is_empty() {
                self.check_text_allowed(range.start.saturating_sub(1))?;
            }
            self.check_join_allowed(&range)?;
            if range.is_empty() && s.is_empty() {
                return Ok(());
            }
            self.check_text_edit(range, s)?;
            self.record(|d| {
                let gone = if s.is_empty() {
                    Vec::new()
                } else {
                    d.text_elements(range)
                };
                d.p_delete(range.start, range.len())?;
                d.expect_replacement(range.start, gone);
                d.p_insert_text(range.start, s)?;
                d.take_typed_letters_off_lists(range.start, s.chars().count())
            })
        }
    }
}

fn put_meta(store: &mut dyn Store, meta: &ObjectId, key: &str, value: &Value) -> Result<()> {
    match value {
        Value::Scalar(scalar) => store.put(meta, key, scalar.clone())?,
        tree => {
            store.put_tree(meta, key, tree)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(debug_assertions)]
    #[test]
    fn a_typed_letter_whose_cached_marks_differ_from_the_store_is_read_again() {
        let mut d = Document::in_memory();
        d.insert(1, "bold").unwrap();
        let bold = crate::model::marks::Mark::flag(crate::model::builtin::BOLD);
        d.set_mark(Range::new(1, 5), &bold, true).unwrap();
        d.apply_queued(crate::model::patches::CacheOp::Mark {
            range: Range::new(3, 4),
            name: crate::model::builtin::BOLD.to_owned(),
            value: None,
        });
        let id = d.store.element_at(3).unwrap().1;
        let typed = Typed {
            first: id.clone(),
            last: id,
            at: 3,
            len: 1,
        };
        assert_eq!(d.repair_typed_marks(std::slice::from_ref(&typed)), Some(3));
        assert!(d.marks_at(3).contains(&bold));
        assert_eq!(d.repair_typed_marks(&[typed]), None);
    }

    #[test]
    fn a_store_without_the_capabilities_answers_unsupported() {
        let mut d = Document::in_memory();
        d.insert(1, "kept").unwrap();
        let before = d.text();
        assert_eq!(d.capabilities(), Capabilities::NONE.with_field_texts(true));
        let version = d.version();
        assert!(matches!(
            d.cursor_at_version(1, &version),
            Err(ModelError::Unsupported(_))
        ));
        let cursor = d.cursor_at(1).unwrap();
        assert!(matches!(
            d.position_at_version(&cursor, &version),
            Err(ModelError::Unsupported(_))
        ));
        assert!(matches!(d.save(), Err(ModelError::Unsupported(_))));
        assert!(matches!(d.fork(), Err(ModelError::Unsupported(_))));
        let mut copy = d.scratch_copy();
        assert!(matches!(
            d.merge(&mut copy),
            Err(ModelError::Unsupported(_))
        ));
        assert_eq!(d.text(), before);
    }
}
