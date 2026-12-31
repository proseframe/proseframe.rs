use std::fmt;
use std::sync::Arc;

use crate::document::sync::{self, Opening, QueueStart};
use crate::document::{Document, Error, Persistent, Profile, Session, context, session};
use crate::model::{self, Schema};
use crate::store::{ChangeKind, StoreError, Version};

/// The slow part of [`Document::open`], for a worker thread: reading the
/// saved bytes, checking them and building the model of the text. A loader
/// is made on the thread that holds the documents, loads on any, and what
/// it answers is finished by [`Loaded::open`] back where the document will
/// live.
///
/// ```
/// # #[cfg(feature = "automerge")] {
/// use proseframe::Document;
/// use proseframe::document::{Automerge, Initial, Loader, Opening, Profile, Session};
/// use proseframe::engine::SurfaceConfig;
/// use proseframe::model::Schema;
///
/// let profile = Profile::new("note", Schema::builtin(), SurfaceConfig::rich_text());
/// let session = Session::new("ana");
/// let note =
///     Document::create(Automerge, profile.clone(), session.clone(), Initial::new()).unwrap();
/// let saved = note.checkpoint().unwrap().snapshot().to_vec();
///
/// let loader = Loader::new(Automerge, &profile, &session);
/// let loaded = std::thread::spawn(move || loader.load(Opening::Saved(&saved)))
///     .join()
///     .unwrap()
///     .unwrap();
/// let note = loaded.open(profile, session).unwrap();
/// assert_eq!(note.read(|read| read.block_count()).unwrap(), 1);
/// # }
/// ```
pub struct Loader<B> {
    backend: B,
    format: String,
    schema: Arc<Schema>,
    author: String,
    store_author: Option<Vec<u8>>,
    now: u64,
}

impl<B> fmt::Debug for Loader<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Loader")
            .field("format", &self.format)
            .field("author", &self.author)
            .finish_non_exhaustive()
    }
}

impl<B: Persistent> Loader<B> {
    /// A loader of documents saved by a store of `backend`'s, under
    /// `profile` for `session`'s author. Opening repairs what the bytes
    /// need, stamped with the session's time now.
    pub fn new(backend: B, profile: &Profile, session: &Session) -> Loader<B> {
        Loader {
            backend,
            format: profile.format().to_owned(),
            schema: profile.schema.clone(),
            author: session.author().to_owned(),
            store_author: session.store_author().map(<[u8]>::to_vec),
            now: session.sample(),
        }
    }

    /// Load the document `opening` holds, as [`Document::open`] does.
    ///
    /// # Errors
    ///
    /// The errors of [`Document::open`].
    pub fn load<'a>(self, opening: impl Into<Opening<'a, B>>) -> Result<Loaded<B>, Error> {
        let (mut store, start) = sync::load(&self.backend, &self.format, opening.into())?;
        session::give_store_author(&mut *store, self.store_author.as_deref());
        let version = store.version();
        store.set_commit_context(Some(&context(
            &self.author,
            ChangeKind::Repair,
            None,
            self.now,
        )));
        let mut document = model::Document::wrap(store, self.schema)?;
        document.set_commit_context(None);
        Ok(Loaded {
            backend: self.backend,
            format: self.format,
            document,
            version,
            start,
            now: self.now,
        })
    }
}

/// A document a [`Loader`] loaded, on its way to the thread that will hold
/// it.
pub struct Loaded<B> {
    backend: B,
    format: String,
    document: model::Document,
    version: Version,
    start: QueueStart,
    now: u64,
}

impl<B> fmt::Debug for Loaded<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Loaded")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl<B: Persistent> Loaded<B> {
    /// The document, opened under the profile and in the session its
    /// loader was made with.
    ///
    /// # Errors
    ///
    /// A mismatch for a profile of another format, and the errors of the
    /// profile's features.
    pub fn open(mut self, profile: Profile, session: Session) -> Result<Document<B>, Error> {
        if profile.format() != self.format {
            return Err(StoreError::Mismatch(format!(
                "a document loaded under the format {:?} opened under the format {:?}",
                self.format,
                profile.format()
            ))
            .into());
        }
        let sync = Document::<B>::opening_queue(&mut self.document, &self.version, self.start);
        Document::wrap(
            self.backend,
            profile,
            session,
            self.document,
            self.now,
            sync,
        )
    }
}
