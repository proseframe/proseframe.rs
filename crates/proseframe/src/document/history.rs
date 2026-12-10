use std::fmt;
use std::marker::PhantomData;

#[cfg(feature = "automerge")]
use automerge::{AutoCommit, ChangeHash};

#[cfg(feature = "automerge")]
use crate::document::Automerge;
use crate::document::{Document, Error, RetainedHistory};
use crate::model::{DocumentId, ModelError};
#[cfg(feature = "automerge")]
use crate::store::automerge::{AutomergeStore, ChangeRecord};
use crate::store::{ChangeKind, Store, Version};

/// A point in a document's history: everything written up to it, on any
/// replica. Equal revisions hold the same changes. It is read-only: a
/// revision names a state of the document and never changes it.
///
/// On Automerge a revision is a set of change hashes, and
/// `Revision::heads` turns it into them, for a query Proseframe does not
/// answer itself.
pub struct Revision<B> {
    version: Version,
    backend: PhantomData<fn() -> B>,
}

impl<B> Revision<B> {
    pub(crate) fn from_version(version: Version) -> Revision<B> {
        Revision {
            version,
            backend: PhantomData,
        }
    }

    /// The store's own bytes for this revision, the same form a
    /// [`crate::document::Received`] report gives its sides and base in.
    pub fn as_version(&self) -> &Version {
        &self.version
    }
}

impl<B> Clone for Revision<B> {
    fn clone(&self) -> Self {
        Revision::from_version(self.version.clone())
    }
}

impl<B> PartialEq for Revision<B> {
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}

impl<B> Eq for Revision<B> {}

impl<B> std::hash::Hash for Revision<B> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.version.hash(state);
    }
}

impl<B> fmt::Debug for Revision<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Revision").field(&self.version).finish()
    }
}

/// Which changes [`Document::history`] answers: the newest first, a page
/// at a time. A page's [`HistoryPage::next`] asks for the page after it,
/// from the same fixed point in the history, on the same document.
pub struct HistoryQuery<B> {
    limit: usize,
    from: Option<(DocumentId, Revision<B>, usize)>,
}

impl<B> HistoryQuery<B> {
    /// The newest `limit` changes of the document as it stands now.
    pub fn newest(limit: usize) -> HistoryQuery<B> {
        HistoryQuery { limit, from: None }
    }

    /// How many changes a page holds at most.
    pub fn limit(&self) -> usize {
        self.limit
    }
}

impl<B> Clone for HistoryQuery<B> {
    fn clone(&self) -> Self {
        HistoryQuery {
            limit: self.limit,
            from: self.from.clone(),
        }
    }
}

impl<B> fmt::Debug for HistoryQuery<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("HistoryQuery");
        s.field("limit", &self.limit);
        if let Some((_, frontier, skip)) = &self.from {
            s.field("frontier", frontier).field("after", skip);
        }
        s.finish()
    }
}

/// One change in a document's history.
///
/// A change made through a [`Document`] carries its author (the person id
/// the [`crate::document::Session`] gave), its kind and its reason. A
/// change written before Proseframe kept that record has only its actor
/// and its native message, and a time if its writer set one: what is
/// missing stays missing.
pub struct HistoryEntry<B> {
    pub(crate) revision: Revision<B>,
    pub(crate) actor: String,
    pub(crate) author: Option<String>,
    pub(crate) kind: Option<ChangeKind>,
    pub(crate) reason: Option<String>,
    pub(crate) time_ms: Option<i64>,
    pub(crate) message: Option<String>,
    pub(crate) legacy: bool,
}

impl<B> HistoryEntry<B> {
    /// The document as this change left it: the change and everything it
    /// was written on top of. It is the change's stable id.
    pub fn revision(&self) -> &Revision<B> {
        &self.revision
    }

    /// The replica that wrote the change, as the store names it (hex on
    /// Automerge). One person can write from many replicas.
    pub fn actor(&self) -> &str {
        &self.actor
    }

    /// The person id of whoever made the change, when it was recorded.
    pub fn author(&self) -> Option<&str> {
        self.author.as_deref()
    }

    /// What kind of change it was, when it was recorded.
    pub fn kind(&self) -> Option<ChangeKind> {
        self.kind
    }

    /// Why: the edit's reason, the profile's reason for typing, or a
    /// legacy change's whole message.
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    /// When, in milliseconds since the Unix epoch, at the store's
    /// precision: Automerge keeps whole seconds. `None` for a change
    /// written with no time.
    pub fn time_ms(&self) -> Option<i64> {
        self.time_ms
    }

    /// The store's own message for the change, as written.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// True for a change written before Proseframe kept a record with it.
    pub fn is_legacy(&self) -> bool {
        self.legacy
    }
}

impl<B> fmt::Debug for HistoryEntry<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryEntry")
            .field("revision", &self.revision)
            .field("actor", &self.actor)
            .field("author", &self.author)
            .field("kind", &self.kind)
            .field("reason", &self.reason)
            .field("time_ms", &self.time_ms)
            .field("legacy", &self.legacy)
            .finish()
    }
}

/// A page of a document's history ([`Document::history`]), the newest
/// change first.
pub struct HistoryPage<B> {
    entries: Vec<HistoryEntry<B>>,
    frontier: Revision<B>,
    next: Option<HistoryQuery<B>>,
}

impl<B> HistoryPage<B> {
    /// The changes on this page, the newest first. A change comes before
    /// every change it was written on top of.
    pub fn entries(&self) -> &[HistoryEntry<B>] {
        &self.entries
    }

    /// The point in the history this page and the pages after it read
    /// from. Changes written after it are not on them.
    pub fn frontier(&self) -> &Revision<B> {
        &self.frontier
    }

    /// The query for the page after this one, or `None` on the last page.
    pub fn next(&self) -> Option<HistoryQuery<B>> {
        self.next.clone()
    }
}

impl<B> fmt::Debug for HistoryPage<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryPage")
            .field("entries", &self.entries)
            .field("frontier", &self.frontier)
            .field("more", &self.next.is_some())
            .finish()
    }
}

impl<B: RetainedHistory> Document<B> {
    /// The document's revision now.
    ///
    /// A bench that measures what an edit adds reads the revision before
    /// it and the store's own bytes after it. On Automerge that is
    /// `doc.with_native(|am| am.clone().save_after(&before.heads()))`, and
    /// `am.stats().num_ops` counts the operations. On any store that hands
    /// changes on, the batch the next [`crate::Document::deliver`] sends
    /// holds what this replica wrote since the last one.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when called from inside a read or another call.
    pub fn revision(&self) -> Result<Revision<B>, Error> {
        self.with_store_mut(|store| Revision::from_version(store.version()))
    }

    /// A page of the document's history, the newest change first. The
    /// first page fixes the point it reads from, and the pages after it
    /// ([`HistoryPage::next`]) read from the same point, so writes made
    /// between pages, here or received from a teammate, neither shift
    /// nor repeat an entry. It reads each change's record, not its
    /// content. Nothing reads history unless asked.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when called from inside a read or another call.
    /// [`ModelError::Unsupported`] for a query another document's page
    /// gave, a store that keeps no history (memory and Yrs), or a
    /// frontier this replica no longer holds.
    pub fn history(&self, query: HistoryQuery<B>) -> Result<HistoryPage<B>, Error> {
        let id = self.read(|r| r.id())?;
        self.with_store_mut(|store| {
            let (frontier, skip) = match query.from {
                Some((from, _, _)) if from != id => {
                    return Err(ModelError::Unsupported(
                        "a history query from another document",
                    ));
                }
                Some((_, frontier, skip)) => (frontier, skip),
                None => (Revision::from_version(store.version()), 0),
            };
            let (entries, more) = page::<B>(store, &frontier, skip, query.limit)?;
            let taken = entries.len();
            let next = more.then(|| HistoryQuery {
                limit: query.limit,
                from: Some((id.clone(), frontier.clone(), skip + taken)),
            });
            Ok(HistoryPage {
                entries,
                frontier,
                next,
            })
        })?
        .map_err(Error::Model)
    }
}

#[cfg(feature = "automerge")]
fn page<B>(
    store: &mut dyn Store,
    frontier: &Revision<B>,
    skip: usize,
    limit: usize,
) -> Result<(Vec<HistoryEntry<B>>, bool), ModelError> {
    let store: &mut dyn std::any::Any = store;
    let Some(store) = store.downcast_mut::<AutomergeStore>() else {
        return Err(no_history());
    };
    let (rows, more) = store.history_page(frontier.as_version(), skip, limit)?;
    Ok((rows.into_iter().map(entry).collect(), more))
}

#[cfg(feature = "automerge")]
fn entry<B>(row: crate::store::automerge::Row) -> HistoryEntry<B> {
    let record = ChangeRecord::decode(row.message.as_deref());
    HistoryEntry {
        revision: Revision::from_version(row.version),
        actor: row.actor,
        author: record.author,
        kind: record.kind,
        reason: record.reason,
        time_ms: (row.timestamp != 0).then(|| row.timestamp.saturating_mul(1000)),
        message: row.message,
        legacy: record.version == 0,
    }
}

#[cfg(not(feature = "automerge"))]
fn page<B>(
    _: &mut dyn Store,
    _: &Revision<B>,
    _: usize,
    _: usize,
) -> Result<(Vec<HistoryEntry<B>>, bool), ModelError> {
    Err(no_history())
}

fn no_history() -> ModelError {
    ModelError::Unsupported("history; this document's store keeps none")
}

#[cfg(feature = "automerge")]
#[cfg_attr(docsrs, doc(cfg(feature = "automerge")))]
impl Revision<Automerge> {
    /// The change hashes this revision stands for: its heads, for a
    /// query in Automerge's own terms (`get_all_at`, `marks_at`,
    /// `fork_at`).
    pub fn heads(&self) -> Vec<ChangeHash> {
        crate::store::automerge::heads_of_version(&self.version).unwrap_or_default()
    }

    /// The revision `heads` stand for: the document with those changes
    /// and everything they were written on top of.
    pub fn from_heads(heads: &[ChangeHash]) -> Revision<Automerge> {
        Revision::from_version(crate::store::automerge::version_of(heads))
    }
}

#[cfg(feature = "automerge")]
#[cfg_attr(docsrs, doc(cfg(feature = "automerge")))]
impl Document<Automerge> {
    /// Read the Automerge document inside, for a provenance query
    /// Proseframe does not answer itself (which change made an object,
    /// what a key held at a revision). `f` gets it read-only: every write
    /// still goes through the document.
    /// [`Inspection`](crate::store::automerge::Inspection) reads
    /// Proseframe's layout from it.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when called from inside an edit's closure or from
    /// code a command runs.
    pub fn with_native<T>(&self, f: impl FnOnce(&AutoCommit) -> T) -> Result<T, Error> {
        let editor = self.shared.editor.try_borrow().map_err(|_| Error::Busy)?;
        let store: &dyn std::any::Any = editor.document().store();
        let store = store.downcast_ref::<AutomergeStore>().ok_or_else(|| {
            Error::Model(ModelError::Invariant(
                "an Automerge document keeps an Automerge store".into(),
            ))
        })?;
        Ok(f(store.as_autocommit()))
    }
}

#[cfg(feature = "automerge")]
#[cfg_attr(docsrs, doc(cfg(feature = "automerge")))]
impl crate::model::Contents {
    /// Read the Automerge document these contents are kept in, for a
    /// provenance query made where [`Document::with_native`] answers
    /// [`Error::Busy`]: inside a read ([`Document::read`]), inside an edit
    /// (with its writes so far), and in a provider the engine hands the
    /// contents to. `f` gets it read-only: every write still goes through
    /// the document.
    ///
    /// `None` when the contents are not kept on Automerge.
    pub fn with_native<T>(&self, f: impl FnOnce(&AutoCommit) -> T) -> Option<T> {
        let store: &dyn std::any::Any = self.store();
        store
            .downcast_ref::<AutomergeStore>()
            .map(|store| f(store.as_autocommit()))
    }
}

impl<B: crate::document::Backend> Document<B> {
    pub(crate) fn with_store_mut<T>(
        &self,
        f: impl FnOnce(&mut dyn Store) -> T,
    ) -> Result<T, Error> {
        let mut editor = self
            .shared
            .editor
            .try_borrow_mut()
            .map_err(|_| Error::Busy)?;
        Ok(f(editor.doc.store_mut()))
    }
}
