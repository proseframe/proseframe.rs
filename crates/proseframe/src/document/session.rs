use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use crate::document::Feature;
use crate::engine::{Access, SurfaceConfig};
use crate::model::{DocumentId, Fragment, Schema};
use crate::store::{Store, Value};
use crate::view::clock::{Clock, SystemClock};

/// Who is editing, and their clock: what every change a document makes
/// on this replica is stamped with.
///
/// The author is the id the application gives the person, not a name. The
/// clock is sampled once per operation (a command, an edit, a key): the
/// same sample groups Undo and stamps the change's time. A running
/// application keeps the default, the wall clock
/// ([`SystemClock`]); a test gives a [`crate::view::clock::ManualClock`].
///
/// A session also says whether the person may write
/// ([`Session::with_access`]): a document starts with its session's
/// access, and can give the store an author of its own
/// ([`Session::with_store_author`]). A session can keep no Undo history
/// at all ([`Session::without_undo`]).
///
/// Clones share the clock.
#[derive(Clone)]
pub struct Session {
    author: String,
    clock: Rc<dyn Clock>,
    access: Access,
    store_author: Option<Rc<[u8]>>,
    keeps_undo: bool,
}

impl Session {
    /// A session for the person with the id `author`, on the wall clock,
    /// who may write.
    pub fn new(author: impl Into<String>) -> Session {
        Session {
            author: author.into(),
            clock: Rc::new(SystemClock::new()),
            access: Access::Writable,
            store_author: None,
            keeps_undo: true,
        }
    }

    /// This session, giving each store it creates, opens or forks the
    /// author `author` in the store's own format, where the store keeps
    /// one: Automerge records it on every change, beside the change's
    /// actor. It is not the person's id ([`Self::author`]), which goes
    /// in the change's record. A store that keeps no author of its own
    /// (memory, Yrs) ignores it. Each document this session works on gets
    /// a fresh Automerge actor for it.
    #[must_use]
    pub fn with_store_author(self, author: impl Into<Vec<u8>>) -> Session {
        Session {
            store_author: Some(author.into().into()),
            ..self
        }
    }

    /// The author the store records, if this session gives one
    /// ([`Self::with_store_author`]).
    pub fn store_author(&self) -> Option<&[u8]> {
        self.store_author.as_deref()
    }

    /// This session, opening documents with `access`: a viewer's session
    /// opens them read-only. [`crate::Document::set_access`] changes it
    /// later.
    #[must_use]
    pub fn with_access(self, access: Access) -> Session {
        Session { access, ..self }
    }

    /// Whether documents opened in this session start writable.
    pub fn access(&self) -> Access {
        self.access
    }

    /// This session, keeping no Undo history for the documents it creates
    /// and opens: typing, commands and edits from code make no Undo entry,
    /// so Undo and Redo find nothing to take back. For a document whose
    /// edits nobody takes back where it is shown, such as a page shown
    /// beside its earlier versions. Everything else is recorded as in any
    /// session: the changes, their author and their time.
    #[must_use]
    pub fn without_undo(self) -> Session {
        Session {
            keeps_undo: false,
            ..self
        }
    }

    pub(crate) fn keeps_undo(&self) -> bool {
        self.keeps_undo
    }

    /// This session, reading `clock` for the time of each operation: its
    /// milliseconds group Undo, and stamp each change as milliseconds
    /// since the Unix epoch.
    #[must_use]
    pub fn with_clock(self, clock: impl Clock + 'static) -> Session {
        Session {
            clock: Rc::new(clock),
            ..self
        }
    }

    /// The author's id.
    pub fn author(&self) -> &str {
        &self.author
    }

    /// The session's clock.
    pub fn clock(&self) -> Rc<dyn Clock> {
        self.clock.clone()
    }

    pub(crate) fn sample(&self) -> u64 {
        self.clock.now_ms()
    }
}

pub(crate) fn give_store(store: &mut dyn Store, session: &Session) {
    store.set_store_author(session.store_author());
    #[cfg(all(any(test, feature = "testing"), feature = "automerge"))]
    super::testing::pin_store_actor(store);
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("author", &self.author)
            .field("access", &self.access)
            .field("store_author", &self.store_author)
            .field("keeps_undo", &self.keeps_undo)
            .finish_non_exhaustive()
    }
}

/// What kind of document this is to the application: its schema, the
/// editor's configuration, and the application's own name for the
/// format. A document is created and opened under a profile.
#[derive(Clone, Debug)]
pub struct Profile {
    format: String,
    pub(crate) schema: Arc<Schema>,
    config: SurfaceConfig,
    typing_reason: Option<String>,
    pub(crate) features: Vec<Rc<Feature>>,
}

impl Profile {
    /// A profile the application names `format`, editing under `schema`
    /// with `config`.
    pub fn new(format: impl Into<String>, schema: Schema, config: SurfaceConfig) -> Profile {
        Profile {
            format: format.into(),
            schema: Arc::new(schema),
            config,
            typing_reason: None,
            features: Vec::new(),
        }
    }

    pub(crate) fn with_features(self, features: Vec<Rc<Feature>>) -> Profile {
        Profile { features, ..self }
    }

    /// The features every document under this profile starts with, in
    /// the order its [`crate::document::Kit`] lists them.
    pub fn features(&self) -> Vec<&str> {
        self.features.iter().map(|f| f.name()).collect()
    }

    /// This profile, giving `reason` to every change a person's input
    /// makes: typing, keys and commands ([`crate::Document::execute`]).
    #[must_use]
    pub fn with_typing_reason(self, reason: impl Into<String>) -> Profile {
        Profile {
            typing_reason: Some(reason.into()),
            ..self
        }
    }

    /// The application's name for the format.
    pub fn format(&self) -> &str {
        &self.format
    }

    /// The schema.
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// The editor's configuration.
    pub fn config(&self) -> &SurfaceConfig {
        &self.config
    }

    /// The reason a person's input is given, if any.
    pub fn typing_reason(&self) -> Option<&str> {
        self.typing_reason.as_deref()
    }
}

/// What a new document starts with: its id, its first metadata and its
/// content. [`crate::Document::create`] writes them in the document's
/// first change.
#[derive(Clone, Debug, Default)]
pub struct Initial {
    id: Option<DocumentId>,
    meta: Vec<(String, Value)>,
    content: Option<Fragment>,
}

impl Initial {
    /// A fresh random id and no metadata.
    pub fn new() -> Initial {
        Initial::default()
    }

    /// This start, with the id `id`.
    #[must_use]
    pub fn with_id(self, id: DocumentId) -> Initial {
        Initial {
            id: Some(id),
            ..self
        }
    }

    /// This start, with the metadata `key` set to `value`: a string or
    /// another scalar, or a whole map or list of them
    /// ([`Value`]), written as the store keeps that value.
    #[must_use]
    pub fn with_meta(mut self, key: impl Into<String>, value: impl Into<Value>) -> Initial {
        let key = key.into();
        self.meta.retain(|(k, _)| *k != key);
        self.meta.push((key, value.into()));
        self
    }

    /// The document starts with `content`'s blocks, each with its own
    /// type, instead of one empty paragraph. What it starts with is not an
    /// edit anyone made: it leaves no Undo entry and no change to observe.
    /// Content the profile's schema or surface does not take makes
    /// [`crate::Document::create`] fail, where a paste of it would be made
    /// to fit.
    #[must_use]
    pub fn content(self, content: Fragment) -> Initial {
        Initial {
            content: Some(content),
            ..self
        }
    }

    pub(crate) fn into_parts(self) -> (DocumentId, Vec<(String, Value)>, Option<Fragment>) {
        (self.id.unwrap_or_default(), self.meta, self.content)
    }
}
