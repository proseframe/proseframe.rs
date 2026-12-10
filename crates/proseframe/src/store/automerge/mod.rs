//! The Automerge adapter for the document store socket.
//!
//! [`AutomergeStore`] implements [`crate::store::Store`] over an
//! [`automerge::AutoCommit`] whose text is counted in Unicode code
//! points, so a position on the socket's ruler is a position in
//! Automerge's text. Block markers are the map objects Automerge's
//! `split_block` inserts into the text, one position each; the sequence
//! is the one text object under the root (a document built by the model
//! keeps it at `content`).
//!
//! Everything the socket speaks is translated at this edge: identities
//! are Automerge's own `ctr@actor` strings, values are the socket's
//! `Scalar`/`Value`, patches are the socket's `Patch`. See `convert.rs`
//! and `patches.rs` for the exact mapping, and `seek.rs` for how an
//! element is found by its id.

#![forbid(unsafe_code)]

mod convert;
mod history;
mod inspect;
mod patches;
mod seek;
mod stamp;

pub(crate) use history::{Row, version_of};
pub use inspect::{InspectedBlock, Inspection, Touched};
pub use stamp::ChangeRecord;

use std::any::Any;
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

use crate::store::socket::{BackgroundMergeStore, PersistentStore, ReplicatedStore, Tier};
use crate::store::{
    At, Capabilities, ChangeContext, Cursor, Delivery, Detached, Element, ElementId, Entry, Expand,
    Kind, Map, MarkSet, ObjectId, Patch, PatchAction, PathKey, Receipt, Replaced, Result, Scalar,
    Segment, Side, Store, StoreError, Value, Version,
};
use automerge::legacy::OpType;
use automerge::marks::Mark;
use automerge::transaction::Transactable;
use automerge::{
    ActorId, AutoCommit, Change, ChangeHash, CursorPosition, LoadOptions, ObjId as ExId, ObjType,
    OnPartialLoad, ROOT, ReadDoc, ScalarValue, TextEncoding,
};

use crate::store::read::MAX_NESTING;
use convert::{element_id, entry, exid, object_id};

const SCAN_THRESHOLD: usize = 1024;

const CONTENT: &str = "content";

/// A [`Store`] over an Automerge document. See the crate docs.
#[derive(Debug, Clone)]
pub struct AutomergeStore {
    doc: AutoCommit,
    seq: Option<ExId>,
    logging: bool,
    made: seek::Made,
    places: seek::Places,
    undo_point: Option<Box<AutoCommit>>,
    actor_wrote: Option<bool>,
    context: Option<ChangeContext>,
    waiting: Vec<Waiting>,
    received: u64,
    took_in: bool,
}

#[derive(Debug, Clone)]
struct Waiting {
    seq: u64,
    heads: Vec<ChangeHash>,
    bytes: Vec<u8>,
}

impl Default for AutomergeStore {
    fn default() -> Self {
        AutomergeStore::new()
    }
}

fn is_mark_op(value: &automerge::Value<'_>) -> bool {
    matches!(value, automerge::Value::Scalar(s)
        if matches!(s.as_ref(), ScalarValue::Str(t) if t == "markBegin" || t == "markEnd"))
}

fn nested_too_deep(doc: &AutoCommit) -> bool {
    let mut stack = vec![(ROOT, 0usize)];
    while let Some((obj, depth)) = stack.pop() {
        let children: Vec<ExId> = match doc.object_type(&obj) {
            Ok(ObjType::Map | ObjType::Table) => doc
                .keys(&obj)
                .flat_map(|key| doc.get_all(&obj, key).unwrap_or_default())
                .filter(|(value, _)| value.is_object())
                .map(|(_, id)| id)
                .collect(),
            Ok(ObjType::List | ObjType::Text) => doc
                .values(&obj)
                .filter(|(value, _)| value.is_object())
                .map(|(_, id)| id)
                .collect(),
            Err(_) => Vec::new(),
        };
        if !children.is_empty() && depth >= MAX_NESTING {
            return true;
        }
        stack.extend(children.into_iter().map(|id| (id, depth + 1)));
    }
    false
}

/// The heads a [`Version`] of this store stands for: its bytes are the
/// heads' hashes, 32 bytes each, in the order Automerge reports them.
/// `None` for bytes that are not that shape. For a host that keeps the
/// document's changes somewhere else too and asks it, in Automerge's
/// terms, what a document on this store lacks
/// ([`crate::store::Store::version`], then the other side's
/// `get_changes`).
pub fn heads_of_version(version: &Version) -> Option<Vec<ChangeHash>> {
    let bytes = version.as_bytes();
    if !bytes.len().is_multiple_of(32) {
        return None;
    }
    bytes
        .chunks(32)
        .map(|c| ChangeHash::try_from(c).ok())
        .collect()
}

fn version_of_heads(heads: &[ChangeHash]) -> Version {
    let mut bytes = Vec::with_capacity(heads.len() * 32);
    for h in heads {
        bytes.extend_from_slice(h.as_ref());
    }
    Version::from_bytes(bytes)
}

/// Tell every [`AutomergeStore`] in the process that the Automerge it
/// links was compiled without debug assertions, so that a debug build of
/// this crate finds elements by id with Automerge's fast lookups, as a
/// release build does. Off by default.
///
/// Automerge 0.12, compiled with debug assertions, checks its fast lookup
/// of an element against a slow one and panics when they disagree, which
/// they do for an element deleted with nothing visible after it. So by
/// default a debug build of this crate takes it that Automerge has them
/// too (Cargo's dev profile gives them to every package) and reads
/// positions and block paths through Automerge's slow lookups only: one
/// walk of the text for each cursor an undo or a merge resolves, about
/// what Automerge's own check costs in such a build.
///
/// Turn it on when Automerge is compiled with debug assertions off while
/// this crate has them, as in a workspace whose manifest says
///
/// ```toml
/// [profile.dev.package.automerge]
/// debug-assertions = false
/// ```
///
/// There the slow lookups are pure cost. The setting is process-wide,
/// because it states how the binary was compiled: set it once at startup,
/// before opening a document. It does not affect release builds, which
/// use the fast lookups either way.
///
/// # Panics
///
/// This function does not panic. Set wrongly, where Automerge does have
/// its debug assertions, a debug build panics inside Automerge when a
/// store resolves a cursor on, or finds the path of a block marker of, an
/// element deleted with nothing visible after it.
pub fn set_built_without_debug_assertions(on: bool) {
    seek::set_automerge_unchecked(on);
}

/// What this thread's lookups by id cost since the last
/// [`take_lookup_passes`]: each count is a pass over the whole document,
/// so a test holds them to the size of an edit rather than timing it.
#[cfg(any(test, feature = "testing"))]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LookupPasses {
    /// Walks of the text for the index of a block marker.
    pub walks: usize,
    /// Reads scoped to a clock, each Automerge's slow path: a walk of
    /// the text inside Automerge.
    pub slow_reads: usize,
    /// Changes read to see what an op made, each a scan of the
    /// document's ops inside Automerge.
    pub changes_read: usize,
    /// Reads of the marks on one element, each a walk of the text
    /// inside Automerge from its start.
    pub marks_read: usize,
}

/// This thread's [`LookupPasses`] since the last call, each count set
/// back to zero.
#[cfg(any(test, feature = "testing"))]
#[doc(hidden)]
pub fn take_lookup_passes() -> LookupPasses {
    let [walks, slow_reads, changes_read, marks_read] = seek::take_passes();
    LookupPasses {
        walks,
        slow_reads,
        changes_read,
        marks_read,
    }
}

impl AutomergeStore {
    /// The store's short name, `automerge`: what a host or a test harness
    /// calls it when it lets someone choose a store.
    pub const NAME: &'static str = "automerge";

    /// An empty document counting text in code points: a root map and no
    /// sequence yet (`put_object(root, "content", Kind::Text)` makes it).
    pub fn new() -> AutomergeStore {
        AutomergeStore::from_autocommit(AutoCommit::new_with_encoding(
            TextEncoding::UnicodeCodePoint,
        ))
    }

    /// A document saved with [`PersistentStore::save`] (Automerge's binary format),
    /// read with code point text encoding. Bytes that are not one are
    /// [`StoreError::InvalidData`].
    ///
    /// Automerge checks each chunk's checksum, so damaged bytes are
    /// refused; but crafted bytes with a valid checksum can make Automerge
    /// 0.12 (and its column decoder, hexane) panic while loading rather
    /// than answer an error. Such a panic is caught here and answered as
    /// `InvalidData`; nothing of the half-read document is kept. That
    /// stops a hostile file or peer from taking an app down only where a
    /// panic unwinds: an app built with `panic = "abort"` still aborts,
    /// and the panic hook still reports the panic before it is caught.
    ///
    /// # Errors
    ///
    /// [`StoreError::InvalidData`] for bytes that are not a saved Automerge document.
    pub fn load(bytes: &[u8]) -> Result<AutomergeStore> {
        let options = || LoadOptions::new().text_encoding(TextEncoding::UnicodeCodePoint);
        let loaded = std::panic::catch_unwind(|| AutoCommit::load_with_options(bytes, options()));
        match loaded {
            Ok(Ok(doc)) if nested_too_deep(&doc) => Err(StoreError::InvalidData(format!(
                "objects nested more than {MAX_NESTING} deep"
            ))),
            Ok(Ok(doc)) => Ok(AutomergeStore::from_autocommit(doc)),
            Ok(Err(e)) => Err(StoreError::InvalidData(format!(
                "not an Automerge document: {e}"
            ))),
            Err(_) => Err(StoreError::InvalidData(
                "bytes Automerge could not read: it panicked loading them".into(),
            )),
        }
    }

    /// Wrap an Automerge document. It must count text in code points
    /// (`TextEncoding::UnicodeCodePoint`), or positions will not be the
    /// socket's.
    pub fn from_autocommit(doc: AutoCommit) -> AutomergeStore {
        let mut store = AutomergeStore {
            doc,
            seq: None,
            logging: false,
            made: seek::Made::default(),
            places: seek::Places::default(),
            undo_point: None,
            actor_wrote: None,
            context: None,
            waiting: Vec::new(),
            received: 0,
            took_in: false,
        };
        store.refresh_seq();
        store
    }

    /// The Automerge document inside, for what the store socket does not
    /// cover: Automerge's own sync protocol (`automerge::sync`), which
    /// generates a sync message for a peer from it, and anything else an
    /// app does with Automerge's own API.
    pub fn as_autocommit(&self) -> &AutoCommit {
        &self.doc
    }

    /// Mutable access to the document inside, for the same purposes:
    /// Automerge's sync protocol receives a peer's sync message through
    /// it. A caller that changes the root's keys through it must not rely
    /// on the store noticing a new sequence; one that writes through it
    /// mid-transaction leaves an `abandon` only what Automerge's own
    /// rollback takes back.
    ///
    /// On Automerge 0.12.0, a replica whose actor has made no change yet
    /// must not commit with nothing pending, or roll back, through it:
    /// either leaves Automerge's mark index renumbered, and a mark a
    /// teammate makes later can then be read under another mark's name
    /// until the document is loaded again. The store's own commits and
    /// `abandon` avoid both.
    pub fn as_autocommit_mut(&mut self) -> &mut AutoCommit {
        self.undo_point = None;
        self.actor_wrote = None;
        &mut self.doc
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn pin_actor(&mut self, actor: &[u8]) {
        self.close_stamped();
        self.undo_point = None;
        self.actor_wrote = None;
        self.doc.set_actor(ActorId::from(actor));
    }

    /// The Automerge document inside, taking it out of the store, for an
    /// app that goes on with Automerge's own API.
    pub fn into_inner(self) -> AutoCommit {
        self.doc
    }

    fn refresh_seq(&mut self) {
        self.seq = seq_of(&self.doc);
    }

    fn seq(&self) -> Result<&ExId> {
        self.seq.as_ref().ok_or(StoreError::Unsupported(
            "the document has no text sequence yet",
        ))
    }

    fn resolve(&self, obj: &ObjectId) -> Result<ExId> {
        exid(obj.as_str()).ok_or_else(|| StoreError::NoSuchObject(obj.clone()))
    }

    fn object(&self, obj: &ObjectId) -> Result<(ExId, ObjType)> {
        let id = self.resolve(obj)?;
        if id == ROOT {
            return Ok((id, ObjType::Map));
        }
        let t = self
            .doc
            .object_type(&id)
            .map_err(|_| StoreError::NoSuchObject(obj.clone()))?;
        Ok((id, t))
    }

    fn map_object(&self, obj: &ObjectId) -> Result<ExId> {
        match self.object(obj)? {
            (id, ObjType::Map | ObjType::Table) => Ok(id),
            _ => Err(StoreError::WrongKind(obj.clone())),
        }
    }

    fn list_object(&self, obj: &ObjectId) -> Result<ExId> {
        match self.object(obj)? {
            (id, ObjType::List) => Ok(id),
            _ => Err(StoreError::WrongKind(obj.clone())),
        }
    }

    fn object_position(
        &self,
        id: &ExId,
        len: usize,
        cursor: &Cursor,
        live: impl FnOnce() -> Vec<ElementId>,
    ) -> Result<usize> {
        let (element, side) = match cursor {
            Cursor::Start => return Ok(0),
            Cursor::End => return Ok(len),
            Cursor::At(element, side) => (element, *side),
        };
        let invalid = || StoreError::InvalidCursor(cursor.to_string());
        let wanted = element;
        let (element, c) = convert::am_cursor(element, side)?;
        let mut seek = seek::Seek::new(&self.doc, &self.made, &self.places);
        if !seek::through_probe() && self.doc.hash_for_opid(&element).is_none() {
            if let Some(at) = live().iter().position(|id| id == wanted) {
                return Ok(at);
            }
            return seek
                .position_of_unsaved(id, &element, &c, side == Side::Before, len)
                .ok_or_else(invalid);
        }
        seek.position(id, &element, &c, side == Side::Before, len)
            .ok_or_else(invalid)
    }

    fn field_object(&self, obj: &ObjectId) -> Result<ExId> {
        match self.object(obj)? {
            (id, ObjType::Text) if self.seq.as_ref() != Some(&id) => Ok(id),
            _ => Err(StoreError::WrongKind(obj.clone())),
        }
    }

    fn after_root_write(&mut self, obj: &ExId) {
        if *obj == ROOT {
            self.refresh_seq();
        }
    }

    fn commit_options(&self) -> automerge::transaction::CommitOptions {
        match &self.context {
            Some(context) => stamp::options(context),
            None => automerge::transaction::CommitOptions::default(),
        }
    }

    fn close_stamped(&mut self) {
        if self.doc.pending_ops() > 0 && self.doc.commit_with(self.commit_options()).is_some() {
            self.actor_wrote = Some(true);
        }
    }

    fn before_write(&mut self) {
        if self.undo_point.is_some() || self.doc.pending_ops() > 0 {
            return;
        }
        let wrote = match self.actor_wrote {
            Some(wrote) => wrote,
            None => *self
                .actor_wrote
                .insert(self.doc.get_last_local_change().is_some()),
        };
        if !wrote {
            self.undo_point = Some(Box::new(self.doc.clone()));
        }
    }

    fn am(e: automerge::AutomergeError) -> StoreError {
        StoreError::Invariant(format!("automerge refused: {e}"))
    }

    fn keep_undo_point(&mut self) {
        if self.undo_point.is_none() && self.doc.pending_ops() > 0 {
            self.undo_point = Some(Box::new(self.doc.clone()));
        }
    }

    fn shares_history_with(&self, other: &AutomergeStore) -> bool {
        share_history(&self.doc, self.seq.as_ref(), &other.doc, other.seq.as_ref())
    }

    fn checked_heads(&self, version: &Version) -> Result<Vec<ChangeHash>> {
        let heads = heads_of_version(version).ok_or(StoreError::Unsupported(
            "a version that is not this store's",
        ))?;
        if heads
            .iter()
            .any(|h| self.doc.get_change_by_hash(h).is_none())
        {
            return Err(StoreError::Unsupported(
                "a version this replica does not hold",
            ));
        }
        Ok(heads)
    }
}

impl Store for AutomergeStore {
    fn len(&self) -> usize {
        match &self.seq {
            Some(seq) => self.doc.length(seq),
            None => 0,
        }
    }

    fn element_at(&self, pos: usize) -> Option<(Element, ElementId)> {
        let seq = self.seq.as_ref()?;
        if pos >= self.doc.length(seq) {
            return None;
        }
        let (value, id) = self.doc.get(seq, pos).ok()??;
        let element = match &value {
            automerge::Value::Object(_) => Element::Block(object_id(&id)),
            automerge::Value::Scalar(s) => match s.as_ref() {
                ScalarValue::Str(t) => Element::Char(t.chars().next()?),
                _ => return None,
            },
        };
        Some((element, element_id(&id)))
    }

    fn element_ids(&self, range: Range<usize>) -> Vec<ElementId> {
        let Some(seq) = &self.seq else {
            return Vec::new();
        };
        let end = range.end.min(self.doc.length(seq));
        if range.start >= end {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(end - range.start);
        if end - range.start <= SCAN_THRESHOLD {
            for i in range.start..end {
                match self.doc.get(seq, i) {
                    Ok(Some((_, id))) => out.push(element_id(&id)),
                    _ => break,
                }
            }
            return out;
        }
        let mut index = 0;
        for (value, id) in self.doc.values(seq) {
            if is_mark_op(&value) {
                continue;
            }
            if index >= end {
                break;
            }
            if index >= range.start {
                out.push(element_id(&id));
            }
            index += 1;
        }
        out
    }

    fn insert_text(&mut self, pos: usize, text: &str) -> Result<Vec<ElementId>> {
        if pos > self.len() {
            return Err(StoreError::InvalidPosition(pos));
        }
        let n = text.chars().count();
        if n == 0 {
            return Ok(Vec::new());
        }
        let seq = self.seq()?.clone();
        self.before_write();
        self.doc.splice_text(&seq, pos, 0, text).map_err(Self::am)?;
        Ok(self.element_ids(pos..pos + n))
    }

    fn delete(&mut self, pos: usize, len: usize) -> Result<()> {
        if pos.checked_add(len).is_none_or(|end| end > self.len()) {
            return Err(StoreError::InvalidRange(pos..pos.saturating_add(len)));
        }
        if len == 0 {
            return Ok(());
        }
        let seq = self.seq()?.clone();
        self.before_write();
        self.doc
            .splice_text(&seq, pos, len as isize, "")
            .map_err(Self::am)
    }

    fn insert_block(
        &mut self,
        pos: usize,
        map: &Map,
    ) -> Result<(ObjectId, Vec<(String, ObjectId)>)> {
        if pos > self.len() {
            return Err(StoreError::InvalidPosition(pos));
        }
        crate::store::read::check_marker_depth(map)?;
        let seq = self.seq()?.clone();
        self.before_write();
        let marker = self.doc.split_block(&seq, pos).map_err(Self::am)?;
        let mut created = Vec::new();
        for (key, value) in map {
            match value {
                Value::Scalar(s) => self
                    .doc
                    .put(&marker, key.as_str(), convert::scalar_value(s))
                    .map_err(Self::am)?,
                other => {
                    let id = self
                        .doc
                        .batch_create_object(
                            &marker,
                            key.as_str(),
                            &convert::hydrate_value(other),
                            false,
                        )
                        .map_err(Self::am)?;
                    created.push((key.clone(), object_id(&id)));
                }
            }
        }
        Ok((object_id(&marker), created))
    }

    fn spans(&self) -> Vec<Segment> {
        let Some(seq) = &self.seq else {
            return Vec::new();
        };
        let Ok(spans) = self.doc.spans(seq) else {
            return Vec::new();
        };
        let mut out: Vec<Segment> = Vec::new();
        let mut markers: Vec<(usize, usize)> = Vec::new();
        let mut pos = 0;
        for span in spans {
            match span {
                automerge::iter::Span::Block(map) => {
                    let id = match self.doc.get(seq, pos) {
                        Ok(Some((_, id))) => object_id(&id),
                        _ => ObjectId::root(),
                    };
                    let map = convert::map_without_texts(&map);
                    markers.push((pos, out.len()));
                    out.push(Segment::Block {
                        id,
                        map,
                        marks: MarkSet::new(),
                    });
                    pos += 1;
                }
                automerge::iter::Span::Text { text, marks } => {
                    pos += text.chars().count();
                    if text.is_empty() {
                        continue;
                    }
                    let marks = convert::mark_set(marks.as_deref());
                    match out.last_mut() {
                        Some(Segment::Text { text: t, marks: m }) if *m == marks => {
                            t.push_str(&text)
                        }
                        _ => out.push(Segment::Text { text, marks }),
                    }
                }
            }
        }
        if !markers.is_empty()
            && let Ok(all) = self.doc.marks(seq)
        {
            for mark in all {
                if matches!(mark.value(), ScalarValue::Null) {
                    continue;
                }
                let first = markers.partition_point(|&(p, _)| p < mark.start);
                for &(p, index) in &markers[first..] {
                    if p >= mark.end {
                        break;
                    }
                    if let Some(Segment::Block { marks, .. }) = out.get_mut(index) {
                        marks.insert(mark.name().to_owned(), convert::scalar(mark.value()));
                    }
                }
            }
        }
        out
    }

    fn mark(
        &mut self,
        range: Range<usize>,
        name: &str,
        value: Option<Scalar>,
        expand: Expand,
    ) -> Result<()> {
        if range.start > range.end || range.end > self.len() {
            return Err(StoreError::InvalidRange(range));
        }
        if range.is_empty() {
            return Ok(());
        }
        let seq = self.seq()?.clone();
        let expand = convert::expand(expand);
        self.before_write();
        match value {
            Some(v) => self.doc.mark(
                &seq,
                Mark::new(
                    name.to_owned(),
                    convert::scalar_value(&v),
                    range.start,
                    range.end,
                ),
                expand,
            ),
            None => self.doc.unmark(&seq, name, range.start, range.end, expand),
        }
        .map_err(Self::am)
    }

    fn marks_at(&self, pos: usize) -> MarkSet {
        let Some(seq) = &self.seq else {
            return MarkSet::new();
        };
        if pos >= self.doc.length(seq) {
            return MarkSet::new();
        }
        seek::marks_read();
        match self.doc.get_marks(seq, pos, None) {
            Ok(marks) => convert::mark_set(Some(&marks)),
            Err(_) => MarkSet::new(),
        }
    }

    fn object_kind(&self, obj: &ObjectId) -> Option<Kind> {
        self.object(obj).ok().map(|(_, t)| convert::kind(t))
    }

    fn path_of(&self, obj: &ObjectId) -> Option<Vec<(ObjectId, PathKey)>> {
        let (id, _) = self.object(obj).ok()?;
        if id == ROOT {
            return Some(Vec::new());
        }
        let path = seek::Seek::new(&self.doc, &self.made, &self.places).path(&id)?;
        Some(convert::path(&path))
    }

    fn get(&self, obj: &ObjectId, key: At<'_>) -> Option<Entry> {
        let (id, prop) = self.prop(obj, key)?;
        let (value, vid) = self.doc.get(&id, prop).ok()??;
        Some(entry(&value, &vid))
    }

    fn get_all(&self, obj: &ObjectId, key: At<'_>) -> Vec<Entry> {
        let Some((id, prop)) = self.prop(obj, key) else {
            return Vec::new();
        };
        let Ok(all) = self.doc.get_all(&id, prop.clone()) else {
            return Vec::new();
        };
        let winner = match self.doc.get(&id, prop) {
            Ok(Some((_, w))) => Some(w),
            _ => None,
        };
        let mut out = Vec::with_capacity(all.len());
        let mut rest = Vec::with_capacity(all.len());
        for (value, vid) in &all {
            if Some(vid) == winner.as_ref() {
                out.push(entry(value, vid));
            } else {
                rest.push(entry(value, vid));
            }
        }
        out.extend(rest);
        out
    }

    fn put(&mut self, obj: &ObjectId, key: &str, value: Scalar) -> Result<()> {
        let id = self.map_object(obj)?;
        self.before_write();
        self.doc
            .put(&id, key, convert::scalar_value(&value))
            .map_err(Self::am)?;
        self.after_root_write(&id);
        Ok(())
    }

    fn put_object(&mut self, obj: &ObjectId, key: &str, kind: Kind) -> Result<ObjectId> {
        let id = self.map_object(obj)?;
        if kind != Kind::Text {
            crate::store::read::check_depth(crate::store::read::depth_of(self, obj), 1)?;
        }
        if kind == Kind::Text && id != ROOT {
            return Err(StoreError::Unsupported(
                "a text sequence under a map other than the root",
            ));
        }
        if kind == Kind::Text && self.seq.is_some() {
            return Err(StoreError::Unsupported(
                "a second text sequence; a document has one",
            ));
        }
        self.before_write();
        let new = self
            .doc
            .put_object(&id, key, convert::obj_type(kind))
            .map_err(Self::am)?;
        if kind == Kind::Text && self.seq.is_none() {
            self.seq = Some(new.clone());
        } else {
            self.after_root_write(&id);
        }
        Ok(object_id(&new))
    }

    fn put_tree(&mut self, obj: &ObjectId, key: &str, value: &Value) -> Result<ObjectId> {
        if matches!(value, Value::Scalar(_)) {
            return Err(StoreError::NotAnObject);
        }
        if convert::text_in_list(value) {
            return Err(StoreError::Unsupported(
                "a field text in a list; field texts sit in maps",
            ));
        }
        let depth = crate::store::read::depth_of(self, obj);
        crate::store::read::check_depth(depth, crate::store::read::nesting(value))?;
        let id = self.map_object(obj)?;
        if id == ROOT && matches!(value, Value::Text(_)) {
            return Err(StoreError::Unsupported(
                "a field text at a key of the root, where the sequence goes",
            ));
        }
        self.before_write();
        let new = self
            .doc
            .batch_create_object(&id, key, &convert::hydrate_value(value), false)
            .map_err(Self::am)?;
        self.after_root_write(&id);
        Ok(object_id(&new))
    }

    fn delete_key(&mut self, obj: &ObjectId, key: At<'_>) -> Result<()> {
        let key = match key {
            At::Key(key) => key,
            At::Index(index) => return self.list_delete(obj, index),
        };
        let id = self.map_object(obj)?;
        if matches!(self.doc.get(&id, key), Ok(None)) {
            return Ok(());
        }
        self.before_write();
        self.doc.delete(&id, key).map_err(Self::am)?;
        self.after_root_write(&id);
        Ok(())
    }

    fn keys(&self, obj: &ObjectId) -> Vec<String> {
        let Ok(id) = self.map_object(obj) else {
            return Vec::new();
        };
        let mut keys: Vec<String> = self.doc.keys(&id).collect();
        keys.sort_unstable();
        keys
    }

    fn hydrate(&self, obj: &ObjectId) -> Result<Value> {
        let (id, t) = self.object(obj)?;
        if t == ObjType::Text {
            if self.seq.as_ref() == Some(&id) {
                return Err(StoreError::Unsupported(
                    "hydrating the text sequence; read it with spans()",
                ));
            }
            return self.text_object_read(obj).map(Value::Text);
        }
        let value = self.doc.hydrate(&id, None).map_err(Self::am)?;
        convert::value(&value)
    }

    fn list_insert(&mut self, obj: &ObjectId, index: usize, value: Scalar) -> Result<ElementId> {
        let id = self.list_object(obj)?;
        if index > self.doc.length(&id) {
            return Err(StoreError::InvalidIndex(index));
        }
        self.before_write();
        self.doc
            .insert(&id, index, convert::scalar_value(&value))
            .map_err(Self::am)?;
        match self.doc.get(&id, index) {
            Ok(Some((_, vid))) => Ok(element_id(&vid)),
            _ => Err(StoreError::Invariant(
                "the element just inserted is not there".into(),
            )),
        }
    }

    fn list_insert_object(&mut self, obj: &ObjectId, index: usize, kind: Kind) -> Result<ObjectId> {
        if kind == Kind::Text {
            return Err(StoreError::Unsupported("a text in a list"));
        }
        let id = self.list_object(obj)?;
        if index > self.doc.length(&id) {
            return Err(StoreError::InvalidIndex(index));
        }
        crate::store::read::check_depth(crate::store::read::depth_of(self, obj), 1)?;
        self.before_write();
        let new = self
            .doc
            .insert_object(&id, index, convert::obj_type(kind))
            .map_err(Self::am)?;
        Ok(object_id(&new))
    }

    fn list_ids(&self, obj: &ObjectId) -> Vec<ElementId> {
        let Ok(id) = self.list_object(obj) else {
            return Vec::new();
        };
        (0..self.doc.length(&id))
            .map_while(|i| match self.doc.get(&id, i) {
                Ok(Some((_, vid))) => Some(element_id(&vid)),
                _ => None,
            })
            .collect()
    }

    fn text_object_create(&mut self, obj: &ObjectId, key: &str) -> Result<ObjectId> {
        let id = self.map_object(obj)?;
        if id == ROOT {
            return Err(StoreError::Unsupported(
                "a field text at a key of the root, where the sequence goes",
            ));
        }
        crate::store::read::check_depth(crate::store::read::depth_of(self, obj), 1)?;
        self.before_write();
        let new = self
            .doc
            .put_object(&id, key, ObjType::Text)
            .map_err(Self::am)?;
        Ok(object_id(&new))
    }

    fn text_object_read(&self, text: &ObjectId) -> Result<String> {
        let id = self.field_object(text)?;
        self.doc.text(&id).map_err(Self::am)
    }

    fn text_object_splice(
        &mut self,
        text: &ObjectId,
        at: usize,
        delete: usize,
        insert: &str,
    ) -> Result<Vec<ElementId>> {
        let id = self.field_object(text)?;
        let len = self.doc.length(&id);
        if at.checked_add(delete).is_none_or(|end| end > len) {
            return Err(StoreError::InvalidRange(at..at.saturating_add(delete)));
        }
        if delete == 0 && insert.is_empty() {
            return Ok(Vec::new());
        }
        self.before_write();
        self.doc
            .splice_text(&id, at, delete as isize, insert)
            .map_err(Self::am)?;
        let n = insert.chars().count();
        Ok(self.text_object_ids(text, at..at + n))
    }

    fn text_object_ids(&self, text: &ObjectId, range: Range<usize>) -> Vec<ElementId> {
        let Ok(id) = self.field_object(text) else {
            return Vec::new();
        };
        let end = range.end.min(self.doc.length(&id));
        (range.start.min(end)..end)
            .map_while(|i| match self.doc.get(&id, i) {
                Ok(Some((_, vid))) => Some(element_id(&vid)),
                _ => None,
            })
            .collect()
    }

    fn text_object_position(&self, text: &ObjectId, cursor: &Cursor) -> Result<usize> {
        let id = self.field_object(text)?;
        let len = self.doc.length(&id);
        self.object_position(&id, len, cursor, || self.text_object_ids(text, 0..len))
    }

    fn list_position(&self, obj: &ObjectId, cursor: &Cursor) -> Result<usize> {
        let id = self.list_object(obj)?;
        let len = self.doc.length(&id);
        self.object_position(&id, len, cursor, || self.list_ids(obj))
    }

    fn cursor_at(&self, pos: usize, side: Side) -> Result<Cursor> {
        let len = self.len();
        if pos > len {
            return Err(StoreError::InvalidPosition(pos));
        }
        if let Some(seq) = &self.seq
            && let Ok(Some((_, id))) = self.doc.get(seq, pos)
        {
            return Ok(Cursor::At(element_id(&id), side));
        }
        if pos == len {
            return Ok(Cursor::End);
        }
        Err(StoreError::InvalidPosition(pos))
    }

    fn cursor_at_version(&self, pos: usize, side: Side, version: &Version) -> Result<Cursor> {
        let heads = self.checked_heads(version)?;
        let len = match &self.seq {
            Some(seq) => self.doc.length_at(seq, &heads),
            None => 0,
        };
        if pos > len {
            return Err(StoreError::InvalidPosition(pos));
        }
        if pos == len {
            return Ok(Cursor::End);
        }
        let seq = self.seq()?;
        let c = self
            .doc
            .get_cursor_moving(
                seq,
                CursorPosition::Index(pos),
                Some(&heads),
                convert::move_cursor(side),
            )
            .map_err(Self::am)?;
        convert::cursor(&c)
    }

    fn position(&self, cursor: &Cursor) -> Result<usize> {
        let (id, side) = match cursor {
            Cursor::Start => return Ok(0),
            Cursor::End => return Ok(self.len()),
            Cursor::At(id, side) => (id, *side),
        };
        let invalid = || StoreError::InvalidCursor(cursor.to_string());
        let (element, c) = convert::am_cursor(id, side)?;
        let seq = self.seq.as_ref().ok_or_else(invalid)?;
        seek::Seek::new(&self.doc, &self.made, &self.places)
            .position(seq, &element, &c, side == Side::Before, self.len())
            .ok_or_else(invalid)
    }

    fn position_at_version(&self, cursor: &Cursor, version: &Version) -> Result<usize> {
        let heads = self.checked_heads(version)?;
        let len_then = match &self.seq {
            Some(seq) => self.doc.length_at(seq, &heads),
            None => 0,
        };
        let (id, side) = match cursor {
            Cursor::Start => return Ok(0),
            Cursor::End => return Ok(len_then),
            Cursor::At(id, side) => (id, *side),
        };
        let invalid = || StoreError::InvalidCursor(cursor.to_string());
        let (element, c) = convert::am_cursor(id, side)?;
        let seq = self.seq.as_ref().ok_or_else(invalid)?;
        seek::Seek::new(&self.doc, &self.made, &self.places)
            .position_at(seq, &element, &c, &heads, len_then)
            .ok_or_else(invalid)
    }

    fn version(&mut self) -> Version {
        self.close_stamped();
        let heads = self.doc.get_heads();
        self.undo_point = None;
        version_of_heads(&heads)
    }

    fn actor(&self) -> String {
        self.doc.get_actor().to_hex_string()
    }

    fn set_commit_context(&mut self, context: Option<&ChangeContext>) {
        self.close_stamped();
        self.context = context.cloned();
    }

    fn set_store_author(&mut self, author: Option<&[u8]>) {
        self.close_stamped();
        self.undo_point = None;
        self.actor_wrote = None;
        self.doc.set_author(None);
        self.doc
            .set_author(author.map(|bytes| automerge::Author::from(bytes.to_vec())));
    }

    fn commit(&mut self) {
        self.close_stamped();
        self.undo_point = None;
    }

    fn abandon(&mut self) -> Vec<Replaced> {
        if let Some(point) = self.undo_point.take() {
            self.doc = *point;
            self.actor_wrote = None;
        }
        self.doc.rollback();
        self.doc.reset_diff_cursor();
        self.logging = false;
        self.refresh_seq();
        Vec::new()
    }

    fn begin_log(&mut self) {
        if self.logging {
            return;
        }
        self.keep_undo_point();
        self.close_stamped();
        self.doc.update_diff_cursor();
        self.logging = true;
        self.took_in = false;
    }

    fn take_patches(&mut self) -> Vec<Patch> {
        if !self.logging {
            return Vec::new();
        }
        self.keep_undo_point();
        self.close_stamped();
        let since = std::mem::take(&mut self.took_in).then(|| self.doc.diff_cursor());
        let patches = self.doc.diff_incremental();
        let mut patches = patches::translate(&self.doc, patches);
        if let Some(since) = since {
            let removed = self.keys_removed_within(&since, &patches);
            patches.extend(removed);
        }
        self.doc.reset_diff_cursor();
        self.logging = false;
        patches
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::NONE
            .with_merge(true)
            .with_persist(true)
            .with_history(true)
            .with_field_texts(true)
            .with_delivery(Delivery::Changes)
    }

    fn clone_with_new_actor(&self) -> Box<dyn Store> {
        let mut doc = self.doc.clone();
        if doc.pending_ops() > 0 {
            doc.commit_with(self.commit_options());
        }
        doc.set_actor(ActorId::random());
        Box::new(AutomergeStore {
            doc,
            seq: self.seq.clone(),
            logging: self.logging,
            made: self.made.clone(),
            places: seek::Places::default(),
            undo_point: None,
            actor_wrote: None,
            context: None,
            waiting: Vec::new(),
            received: 0,
            took_in: self.took_in,
        })
    }

    fn tier(&mut self) -> Tier<'_> {
        Tier::BackgroundMerge(self)
    }
}

impl AutomergeStore {
    fn prop(&self, obj: &ObjectId, key: At<'_>) -> Option<(ExId, automerge::Prop)> {
        match key {
            At::Key(key) => Some((self.map_object(obj).ok()?, key.into())),
            At::Index(index) => {
                let id = self.list_object(obj).ok()?;
                (index < self.doc.length(&id)).then(|| (id, index.into()))
            }
        }
    }

    fn list_delete(&mut self, obj: &ObjectId, index: usize) -> Result<()> {
        let id = self.list_object(obj)?;
        if index >= self.doc.length(&id) {
            return Err(StoreError::InvalidIndex(index));
        }
        self.before_write();
        self.doc.delete(&id, index).map_err(Self::am)
    }
}

impl PersistentStore for AutomergeStore {
    fn save(&mut self) -> Result<Vec<u8>> {
        self.close_stamped();
        let bytes = self.doc.save();
        self.undo_point = None;
        Ok(bytes)
    }

    /// Automerge's `save_after` the heads `version` names: each change
    /// since, as Automerge's change chunks.
    fn save_since(&mut self, version: &Version) -> Result<Vec<u8>> {
        let heads = heads_of_version(version).ok_or_else(|| {
            StoreError::InvalidData("a version this store did not hand out".into())
        })?;
        self.close_stamped();
        self.undo_point = None;
        Ok(self.doc.save_after(&heads))
    }
}

impl ReplicatedStore for AutomergeStore {
    fn merge(&mut self, other: &mut dyn Store) -> Result<()> {
        let Some(other) = (other as &mut dyn Any).downcast_mut::<AutomergeStore>() else {
            return Err(StoreError::Mismatch(
                "merging a store that is not an AutomergeStore".into(),
            ));
        };
        self.commit();
        other.commit();
        if !self.shares_history_with(other) {
            return Err(StoreError::Mismatch(
                "another document: neither store holds the change that made the other's \
                 text sequence"
                    .into(),
            ));
        }
        let merged = self.doc.merge(&mut other.doc);
        self.took_in = true;
        self.refresh_seq();
        merged.map(|_| ()).map_err(Self::am)
    }

    fn fork(&mut self) -> Result<Box<dyn Store>> {
        self.close_stamped();
        let doc = self.doc.fork();
        self.undo_point = None;
        Ok(Box::new(AutomergeStore {
            doc,
            seq: self.seq.clone(),
            logging: false,
            made: self.made.clone(),
            places: seek::Places::default(),
            undo_point: None,
            actor_wrote: None,
            context: None,
            waiting: Vec::new(),
            received: 0,
            took_in: false,
        }))
    }

    /// Automerge's `load_incremental`. Automerge parses every chunk
    /// before it applies any, and keeps the chunks before the first it
    /// cannot read (logging a warning), so bytes that are no changes at all
    /// change nothing. Crafted bytes that make Automerge panic while it
    /// parses them are answered as `InvalidData`, as
    /// [`AutomergeStore::load`] answers them, and nothing of them is kept.
    fn merge_saved(&mut self, bytes: &[u8]) -> Result<()> {
        self.commit();
        let loaded = load_incremental(&mut self.doc, bytes);
        self.took_in = true;
        self.refresh_seq();
        self.keep_what_waits(bytes);
        loaded
    }

    /// Every chunk is read, and every change in it checked against its
    /// checksum, before any is applied; a whole save's document chunk is
    /// loaded on its own and must hold the change that made this replica's
    /// text sequence (or this replica the one that made its). The counts
    /// are of changes, each counted once.
    fn receive(&mut self, bytes: &[u8]) -> Result<Receipt> {
        let pieces = read_packet(bytes)?;
        check_lineage(&self.doc, self.seq.as_ref(), &pieces)?;
        self.commit();
        let receipt = take_packet(&mut self.doc, pieces);
        self.took_in = true;
        self.refresh_seq();
        self.keep_what_waits(bytes);
        receipt
    }

    fn waiting(&mut self) -> bool {
        !self.doc.get_missing_deps(&[]).is_empty()
    }
}

impl BackgroundMergeStore for AutomergeStore {
    /// A clone of the Automerge document (cheap: Automerge shares what it
    /// can), its diff cursor at its heads, so what [`Detached::merge_saved`]
    /// adds is read as patches once it is attached.
    fn detach(&mut self) -> Result<Box<dyn Detached>> {
        self.commit();
        let mut doc = self.doc.clone();
        doc.update_diff_cursor();
        let base = doc.get_heads();
        Ok(Box::new(DetachedDoc {
            doc,
            base,
            received: self.received,
            waiting: Vec::new(),
        }))
    }

    /// The merged clone becomes this store's document, with this replica's
    /// actor (the clone's own), and its diff cursor where the copy was
    /// made: the patch log open across the call reads the merge's changes,
    /// as it reads [`ReplicatedStore::merge_saved`]'s. Changes this store took in
    /// after the copy was made that still wait for their dependencies are
    /// taken into the clone first, so none is lost. Changes the copy took in
    /// that still wait are kept the same way, so another copy made before
    /// this one was put back takes them in as it is put back.
    fn attach(&mut self, detached: Box<dyn Detached>) -> Result<()> {
        let Ok(detached) = (detached as Box<dyn Any>).downcast::<DetachedDoc>() else {
            return Err(StoreError::Mismatch(
                "attaching a copy that is not an Automerge store's".into(),
            ));
        };
        self.close_stamped();
        if self.doc.get_heads() != detached.base {
            return Err(StoreError::Mismatch(
                "the document changed since the copy was detached".into(),
            ));
        }
        if detached.doc.get_actor() != self.doc.get_actor() {
            return Err(StoreError::Mismatch("a copy of another replica".into()));
        }
        let DetachedDoc {
            mut doc,
            received,
            waiting: received_by_the_copy,
            ..
        } = *detached;
        for waiting in &self.waiting {
            if waiting.seq >= received {
                let _ = load_incremental(&mut doc, &waiting.bytes);
            }
        }
        self.doc = doc;
        self.undo_point = None;
        self.took_in = true;
        self.refresh_seq();
        for waiting in received_by_the_copy {
            self.keep_what_waits(&waiting.bytes);
        }
        let heads = self.doc.get_heads();
        self.waiting.retain(|waiting| waiting.heads == heads);
        Ok(())
    }
}

impl AutomergeStore {
    fn keys_removed_within(&mut self, since: &[ChangeHash], reported: &[Patch]) -> Vec<Patch> {
        let reported: HashSet<(&ObjectId, &str)> = reported
            .iter()
            .filter_map(|p| match &p.action {
                PatchAction::PutMap { key, .. }
                | PatchAction::DeleteMap { key }
                | PatchAction::Conflict { key } => Some((&p.obj, key.as_str())),
                _ => None,
            })
            .collect();
        let mut written: BTreeSet<(String, String)> = BTreeSet::new();
        for change in self.doc.get_changes(since) {
            for op in change.decode().operations {
                let writes = matches!(op.action, OpType::Put(_) | OpType::Make(_));
                if let (true, automerge::legacy::Key::Map(key)) = (writes, op.key) {
                    written.insert((op.obj.to_string(), key.to_string()));
                }
            }
        }
        written
            .into_iter()
            .filter_map(|(obj, key)| {
                let obj = ObjectId::from(obj.as_str());
                if reported.contains(&(&obj, key.as_str())) {
                    return None;
                }
                let id = self.map_object(&obj).ok()?;
                if self.doc.get(&id, &key).ok()?.is_some() {
                    return None;
                }
                let path = self.path_of(&obj)?;
                Some(Patch {
                    obj,
                    path,
                    action: PatchAction::DeleteMap { key },
                })
            })
            .collect()
    }

    fn keep_what_waits(&mut self, bytes: &[u8]) {
        let mut seq = self.received;
        if keep_what_waits(&mut self.doc, &mut self.waiting, bytes, &mut seq) {
            self.received = seq;
        }
    }
}

fn keep_what_waits(
    doc: &mut AutoCommit,
    waiting: &mut Vec<Waiting>,
    bytes: &[u8],
    seq: &mut u64,
) -> bool {
    let heads = doc.get_heads();
    waiting.retain(|waiting| waiting.heads == heads);
    if doc.get_missing_deps(&[]).is_empty() {
        waiting.clear();
        return false;
    }
    if waiting.iter().any(|waiting| waiting.bytes == bytes) {
        return false;
    }
    waiting.push(Waiting {
        seq: *seq,
        heads,
        bytes: bytes.to_vec(),
    });
    *seq += 1;
    true
}

struct DetachedDoc {
    doc: AutoCommit,
    base: Vec<ChangeHash>,
    received: u64,
    waiting: Vec<Waiting>,
}

impl Detached for DetachedDoc {
    fn base(&self) -> Version {
        version_of_heads(&self.base)
    }

    fn merge_saved(&mut self, bytes: &[u8]) -> Result<()> {
        let loaded = load_incremental(&mut self.doc, bytes);
        let mut seq = 0;
        keep_what_waits(&mut self.doc, &mut self.waiting, bytes, &mut seq);
        loaded
    }

    fn receive(&mut self, bytes: &[u8]) -> Result<Receipt> {
        let pieces = read_packet(bytes)?;
        check_lineage(&self.doc, seq_of(&self.doc).as_ref(), &pieces)?;
        let receipt = take_packet(&mut self.doc, pieces);
        let mut seq = 0;
        keep_what_waits(&mut self.doc, &mut self.waiting, bytes, &mut seq);
        receipt
    }
}

fn seq_of(doc: &AutoCommit) -> Option<ExId> {
    let text_at = |key: &str| match doc.get(ROOT, key) {
        Ok(Some((automerge::Value::Object(ObjType::Text), id))) => Some(id),
        _ => None,
    };
    text_at(CONTENT).or_else(|| doc.keys(ROOT).find_map(|k| text_at(&k)))
}

fn share_history(
    mine: &AutoCommit,
    my_seq: Option<&ExId>,
    theirs: &AutoCommit,
    their_seq: Option<&ExId>,
) -> bool {
    match (my_seq, their_seq) {
        (Some(my_seq), Some(their_seq)) => {
            my_seq == their_seq
                || theirs.hash_for_opid(my_seq).is_some()
                || mine.hash_for_opid(their_seq).is_some()
        }
        _ => true,
    }
}

const CHUNK_MAGIC: [u8; 4] = [0x85, 0x6f, 0x4a, 0x83];
const CHUNK_HEADER: usize = 9;

#[derive(Default)]
struct Pieces {
    changes: Vec<Change>,
    replicas: Vec<AutoCommit>,
}

fn read_packet(bytes: &[u8]) -> Result<Pieces> {
    let mut pieces = Pieces::default();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (chunk, after) = split_chunk(rest).ok_or_else(|| {
            StoreError::InvalidData("bytes that are not whole Automerge chunks".into())
        })?;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            read_chunk(chunk, &mut pieces)
        }))
        .unwrap_or_else(|_| {
            Err(StoreError::InvalidData(
                "bytes Automerge could not read: it panicked reading them".into(),
            ))
        })?;
        rest = after;
    }
    Ok(pieces)
}

fn split_chunk(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    if bytes.len() < CHUNK_HEADER || bytes[..4] != CHUNK_MAGIC {
        return None;
    }
    let (len, width) = uleb(&bytes[CHUNK_HEADER..])?;
    let end = CHUNK_HEADER
        .checked_add(width)?
        .checked_add(usize::try_from(len).ok()?)?;
    (end <= bytes.len()).then(|| bytes.split_at(end))
}

fn uleb(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0u64;
    for (i, byte) in bytes.iter().enumerate().take(10) {
        value |= u64::from(byte & 0x7f).checked_shl(7 * u32::try_from(i).ok()?)?;
        if byte & 0x80 == 0 {
            return Some((value, i + 1));
        }
    }
    None
}

fn read_chunk(chunk: &[u8], pieces: &mut Pieces) -> Result<()> {
    let invalid = |why: String| StoreError::InvalidData(why);
    match chunk[8] {
        0 => {
            let options = LoadOptions::new()
                .text_encoding(TextEncoding::UnicodeCodePoint)
                .on_partial_load(OnPartialLoad::Error);
            let doc = AutoCommit::load_with_options(chunk, options)
                .map_err(|e| invalid(format!("not an Automerge document: {e}")))?;
            if nested_too_deep(&doc) {
                return Err(invalid(format!(
                    "objects nested more than {MAX_NESTING} deep"
                )));
            }
            pieces.replicas.push(doc);
            Ok(())
        }
        1 | 2 => {
            let change = Change::try_from(chunk)
                .map_err(|e| invalid(format!("not an Automerge change: {e}")))?;
            if change.hash().as_ref()[..4] != chunk[4..8] {
                return Err(invalid(
                    "a damaged Automerge change: its checksum does not match".into(),
                ));
            }
            pieces.changes.push(change);
            Ok(())
        }
        kind => Err(invalid(format!(
            "an Automerge chunk of kind {kind}, which a packet does not hold"
        ))),
    }
}

fn check_lineage(doc: &AutoCommit, seq: Option<&ExId>, pieces: &Pieces) -> Result<()> {
    for theirs in &pieces.replicas {
        if !share_history(doc, seq, theirs, seq_of(theirs).as_ref()) {
            return Err(StoreError::Mismatch(
                "another document: neither replica holds the change that made the other's \
                 text sequence"
                    .into(),
            ));
        }
    }
    Ok(())
}

fn take_packet(doc: &mut AutoCommit, pieces: Pieces) -> Result<Receipt> {
    let Pieces {
        mut changes,
        replicas,
    } = pieces;
    for mut replica in replicas {
        changes.extend(replica.get_changes(&[]));
    }
    let mut seen = HashSet::new();
    changes.retain(|change| seen.insert(change.hash()));
    let held_before: HashSet<ChangeHash> = changes
        .iter()
        .map(Change::hash)
        .filter(|hash| doc.get_change_meta_by_hash(hash).is_some())
        .collect();
    let built_on: Vec<(ChangeHash, Vec<ChangeHash>)> = changes
        .iter()
        .filter(|change| !held_before.contains(&change.hash()))
        .map(|change| (change.hash(), change.deps().to_vec()))
        .collect();
    let before = doc.get_heads();
    let applied =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| doc.apply_changes(changes)));
    match applied {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            return Err(StoreError::InvalidData(format!(
                "Automerge refused the changes: {e}"
            )));
        }
        Err(_) => {
            return Err(StoreError::InvalidData(
                "changes Automerge could not apply: it panicked applying them".into(),
            ));
        }
    }
    let after = doc.get_heads();
    let new: HashSet<ChangeHash> = built_on
        .iter()
        .map(|(hash, _)| *hash)
        .filter(|hash| doc.get_change_meta_by_hash(hash).is_some())
        .collect();
    let mut base: Vec<ChangeHash> = Vec::new();
    for (hash, deps) in &built_on {
        if !new.contains(hash) {
            continue;
        }
        for dep in deps {
            if !new.contains(dep) && !base.contains(dep) {
                base.push(*dep);
            }
        }
    }
    let kept = before.iter().any(|head| after.contains(head));
    let theirs: Vec<ChangeHash> = after
        .iter()
        .filter(|head| !before.contains(head))
        .copied()
        .collect();
    let concurrent = kept && !theirs.is_empty();
    Ok(Receipt {
        applied: new.len(),
        already_held: held_before.len(),
        waiting: built_on.len() - new.len(),
        concurrent: Some(concurrent),
        sides: concurrent.then(|| (version_of_heads(&before), version_of_heads(&theirs))),
        base: (!new.is_empty()).then(|| version_of_heads(&base)),
    })
}

fn load_incremental(doc: &mut AutoCommit, bytes: &[u8]) -> Result<()> {
    let loaded =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| doc.load_incremental(bytes)));
    match loaded {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(StoreError::InvalidData(format!(
            "not Automerge changes of this document: {e}"
        ))),
        Err(_) => Err(StoreError::InvalidData(
            "bytes Automerge could not read: it panicked loading them".into(),
        )),
    }
}
