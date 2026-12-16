//! The document handle: one live document an application keeps in its
//! state and shares with everything that works on it.
//!
//! A [`Document`] owns the model and the editor's state: the selection,
//! Undo, the composition in progress and the plugins. Clones share all of
//! it, so a window, a toolbar and code that writes from elsewhere all see
//! and change the same document. It stays on the thread that made it.
//!
//! - [`Document::read`] lends the document for reading.
//! - [`Document::can`] and [`Document::execute`] ask about and run a
//!   command at the selection, as a key or a toolbar button does.
//! - [`Document::edit`] writes from code, through a scoped writer
//!   ([`Edit`]), with a reason, as one Undo entry of its own
//!   ([`EditOptions::undoable`]), as maintenance with none
//!   ([`EditOptions::maintenance`]), or as the person's edit that Undo
//!   skips ([`EditOptions::outside_undo`]). It runs engine commands too
//!   ([`Edit::execute`]).
//! - [`Document::observe`] tells an observer what each operation changed.
//! - [`Document::after_composition`] waits until a composed character is
//!   finished.
//! - [`Field`] binds a document as a field of another: its edits and its
//!   Undo go to the outer document, and the outer value comes back in.
//! - [`Document::receive`] takes in a teammate's [`Packet`], on this
//!   thread ([`Here`]) or on a worker ([`Background`]).
//! - [`Document::deliver`] hands this replica's oldest unconfirmed batch to
//!   an upload, and lets it go only when the upload succeeds.
//! - [`Document::checkpoint`] saves the document with what is still to go
//!   out; [`Document::open`] takes it back.
//!
//! The [`Session`] gives the author of every change made here and one
//! clock, sampled once per operation for both Undo grouping and the
//! change's time. The [`Profile`] gives the schema, the editor's
//! configuration and the application's name for the format. The backend
//! ([`Memory`], `Automerge`, `Yrs`) makes the store, and its traits
//! ([`Persistent`], [`Replicated`], [`BackgroundMerge`],
//! [`RetainedHistory`]) say what else it can do.
//!
//! Calls do not nest. A call made while another is running on the same
//! document (from inside an edit's closure, from a plugin running inside a
//! command, or an edit from inside an observer) answers [`Error::Busy`]
//! and does nothing.
//!
//! ```
//! use proseframe::document::{EditOptions, Initial, Memory, Profile, Session};
//! use proseframe::model::Schema;
//! use proseframe::{Document, SurfaceConfig};
//!
//! let schema = Schema::builtin();
//! let profile = Profile::new("notes", schema, SurfaceConfig::rich_text());
//! let doc = Document::create(Memory, profile, Session::new("p-17"), Initial::new())?;
//! doc.edit(EditOptions::undoable("Write the agenda"), |edit| {
//!     edit.insert(&edit.read().start(), "Agenda")
//! })?;
//! assert_eq!(doc.read(|read| read.plain_text().as_str().to_owned())?, "Agenda");
//! # Ok::<(), proseframe::document::Error>(())
//! ```

pub mod comments;
mod edit;
mod feature;
mod field;
mod history;
pub(crate) mod mount;
mod observe;
mod plugin;
pub mod search;
mod session;
pub mod suggest;
pub(crate) mod sync;
#[cfg(any(test, feature = "testing"))]
#[doc(hidden)]
pub mod testing;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::ops::Deref;
use std::rc::Rc;

pub use crate::store::backend::markers::*;
pub use crate::store::backend::{Backend, Replicated};
pub(crate) use crate::store::backend::{BackgroundMerge, Persistent, RetainedHistory};
pub use crate::view::Look;
pub use edit::{
    AnnotationWriter, AtomWriter, Carried, Edit, EditOptions, FollowUp, InlineWriter, Insertable,
    ObjectWriter, Savable, SchemaOnly, TableWriter, Where, WholeBlocks,
};
pub use feature::{Feature, FeatureError, Kit};
pub use field::Field;
pub use history::{HistoryEntry, HistoryPage, HistoryQuery, Revision};
pub use observe::{Changed, Notice, Subscription, Watch, What};
pub(crate) use plugin::model_error;
pub use plugin::{Plugin, PluginKey};
pub use session::{Initial, Profile, Session};
pub use sync::{
    Background, Checkpoint, Delivered, DeliveryError, DeliveryId, Here, Opening, Outgoing, Packet,
    Received, Worker,
};

pub use crate::engine::plugin::Request;
pub use crate::engine::{Access, Effect, Writes};

use crate::engine::plugin::PluginError;
use crate::engine::{Command, Editor, Outcome, Selection};
use crate::model::{self, ChangeMark, ModelError, Range};
use crate::store::{ChangeContext, ChangeKind};
use edit::Door;
use observe::Observers;

/// Why a document call did nothing, or failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// Another call on this document is running: the call was made from
    /// inside an edit's closure, from code a command runs, or as an edit
    /// from inside an observer. Nothing was done. Code running inside a
    /// view's callback reaches the document through that callback's own
    /// arguments, not a captured handle.
    Busy,
    /// The document is read-only ([`Access::ReadOnly`]): an edit from code
    /// was refused, and nothing was written.
    ReadOnly,
    /// The model or the store refused or failed.
    Model(ModelError),
    /// A plugin could not be installed: its key's name is taken.
    Plugin(PluginError),
    /// A feature could not be put on the document.
    Feature(FeatureError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Busy => f.write_str("the document is busy with another call"),
            Error::ReadOnly => f.write_str("the document is read-only"),
            Error::Model(e) => e.fmt(f),
            Error::Plugin(e) => e.fmt(f),
            Error::Feature(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Busy | Error::ReadOnly => None,
            Error::Model(e) => Some(e),
            Error::Plugin(e) => Some(e),
            Error::Feature(e) => Some(e),
        }
    }
}

impl From<FeatureError> for Error {
    fn from(e: FeatureError) -> Error {
        Error::Feature(e)
    }
}

impl From<ModelError> for Error {
    fn from(e: ModelError) -> Error {
        Error::Model(e)
    }
}

impl From<crate::model::PlaceError> for Error {
    fn from(e: crate::model::PlaceError) -> Error {
        Error::Model(ModelError::Place(e))
    }
}

impl From<crate::store::StoreError> for Error {
    fn from(e: crate::store::StoreError) -> Error {
        Error::Model(e.into())
    }
}

const REFUSED_BY_THE_CLOSURE: &str = "the edit's closure refused";

type Queued<B> = Box<dyn FnOnce(&Document<B>)>;

struct Shared<B: Backend> {
    backend: B,
    profile: Profile,
    session: Session,
    editor: RefCell<Editor>,
    observers: Rc<RefCell<Observers>>,
    queued: RefCell<Vec<Queued<B>>>,
    publishing: Cell<bool>,
    draining: Cell<bool>,
    generation: Cell<u64>,
    composer: Cell<Option<u64>>,
    bindings: Cell<u64>,
    features: RefCell<Vec<feature::Placed>>,
    features_changed: Cell<u64>,
    sync: sync::State,
}

/// One live document: a cloneable handle on the thread that made it. See
/// the [module docs](self).
pub struct Document<B: Backend> {
    shared: Rc<Shared<B>>,
}

impl<B: Backend> Clone for Document<B> {
    fn clone(&self) -> Self {
        Document {
            shared: self.shared.clone(),
        }
    }
}

impl<B: Backend> fmt::Debug for Document<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("Document");
        s.field("format", &self.shared.profile.format())
            .field("author", &self.shared.session.author());
        match self.shared.editor.try_borrow() {
            Ok(editor) => s.field("editor", &*editor),
            Err(_) => s.field("editor", &"busy"),
        };
        s.finish()
    }
}

#[derive(PartialEq)]
struct Seen {
    mark: ChangeMark,
    selection: Selection,
    composition: Option<Range>,
    access: Access,
}

impl Seen {
    fn of(editor: &Editor) -> Seen {
        Seen {
            mark: editor.document().change_mark(),
            selection: editor.selection(),
            composition: editor.composition_range(),
            access: editor.access(),
        }
    }
}

struct Publishing<'a>(&'a Cell<bool>);

impl Drop for Publishing<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl<B: Backend> Document<B> {
    /// A new document on a fresh store from `backend`, under `profile`,
    /// edited by `session`'s author. Its first change holds its id, the
    /// metadata `initial` gives and the root block. It has no Undo
    /// history.
    ///
    /// # Errors
    ///
    /// The store's error.
    pub fn create(
        backend: B,
        profile: Profile,
        session: Session,
        initial: Initial,
    ) -> Result<Document<B>, Error> {
        let mut store = backend.create_store()?;
        session::give_store(&mut *store, &session);
        let now = session.sample();
        let created = context(&session, ChangeKind::Create, None, now);
        store.set_commit_context(Some(&created));
        let (id, meta, content) = initial.into_parts();
        let mut doc = model::Document::create(store, profile.schema.clone(), id, &meta)?;
        doc.set_commit_context(None);
        let document = Document::wrap(backend, profile, session, doc, now, sync::State::fresh())?;
        if let Some(content) = content {
            let mut editor = document.shared.editor.borrow_mut();
            editor.doc.set_commit_context(Some(&created));
            let built =
                editor.write_unrecorded(|ed| ed.insert_whole_blocks(1, Some(0), &content, true));
            editor.doc.set_commit_context(None);
            built?;
            editor.doc.take_changes();
        }
        Ok(document)
    }

    /// A model document under a handle, for suites that build one through
    /// the model (`internals`). The handle keeps `doc` as it stands: its
    /// text, marks, metadata and selection, and its Undo history, closed,
    /// so one Undo after the first change made through the handle takes
    /// back only that change. On a backend that delivers, everything `doc`
    /// holds goes out with the first delivery, as for a created document.
    ///
    /// # Errors
    ///
    /// [`crate::store::StoreError::Mismatch`] when `doc` is kept in
    /// another kind of store than `backend` makes, or is read under
    /// another schema than `profile`'s.
    #[cfg(feature = "internals")]
    pub fn adopt(
        backend: B,
        mut doc: model::Document,
        profile: Profile,
        session: Session,
    ) -> Result<Document<B>, Error> {
        let made = backend.create_store()?;
        let kept: &dyn std::any::Any = doc.store();
        let wanted: &dyn std::any::Any = made.as_ref();
        if kept.type_id() != wanted.type_id() {
            return Err(crate::store::StoreError::Mismatch(
                "a document adopted from another kind of store than its backend makes".into(),
            )
            .into());
        }
        if doc.schema() != profile.schema() {
            return Err(crate::store::StoreError::Mismatch(
                "a document adopted under another schema than its profile's".into(),
            )
            .into());
        }
        session::give_store(doc.store_mut(), &session);
        doc.close_history();
        let now = session.sample();
        Document::wrap(backend, profile, session, doc, now, sync::State::fresh())
    }

    fn wrap(
        backend: B,
        profile: Profile,
        session: Session,
        doc: model::Document,
        now: u64,
        sync: sync::State,
    ) -> Result<Document<B>, Error> {
        let mut editor = Editor::with_document(doc, profile.config().clone());
        if !session.keeps_undo() {
            editor.doc.set_history_enabled(false);
        }
        editor.set_time_ms(now);
        editor.access = session.access();
        session.author().clone_into(&mut editor.author);
        let mut placed = Vec::new();
        for (serial, feature) in (1..).zip(&profile.features) {
            placed.push(feature::Placed::place(
                &mut editor,
                feature.clone(),
                serial,
            )?);
        }
        let serial = placed.len() as u64;
        Ok(Document {
            shared: Rc::new(Shared {
                backend,
                profile,
                session,
                editor: RefCell::new(editor),
                observers: Rc::default(),
                queued: RefCell::new(Vec::new()),
                publishing: Cell::new(false),
                draining: Cell::new(false),
                generation: Cell::new(0),
                composer: Cell::new(None),
                bindings: Cell::new(0),
                features: RefCell::new(placed),
                features_changed: Cell::new(serial),
                sync,
            }),
        })
    }

    /// Read the document: `f` gets it as it stands, with the selection and
    /// any composition in progress.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when called from inside an edit's closure or from
    /// code a command runs.
    pub fn read<T>(&self, f: impl FnOnce(Read<'_>) -> T) -> Result<T, Error> {
        let editor = self.shared.editor.try_borrow().map_err(|_| Error::Busy)?;
        Ok(f(Read { editor: &editor }))
    }

    /// Whether `command` would apply at the selection now: what a toolbar
    /// asks to enable its button. Nothing is changed.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] as [`Self::read`] answers it.
    pub fn can(&self, command: &Command) -> Result<bool, Error> {
        let editor = self.shared.editor.try_borrow().map_err(|_| Error::Busy)?;
        Ok(editor.can(command))
    }

    /// Run `command` at the selection, as a key or a toolbar button does.
    /// A composition in progress is finished first. Its changes carry the
    /// session's author and, for anything but Undo and Redo, the profile's
    /// reason for typing ([`Profile::with_typing_reason`]).
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running; the engine's or the
    /// store's error as [`Error::Model`]. A refused command is
    /// `Ok(Outcome::Rejected(..))`.
    pub fn execute(&self, command: impl Into<Command>) -> Result<Outcome, Error> {
        let command = command.into();
        let (kind, reason) = match command {
            Command::Undo => (ChangeKind::Undo, None),
            Command::Redo => (ChangeKind::Redo, None),
            _ => (ChangeKind::Input, self.shared.profile.typing_reason()),
        };
        Ok(self.run(kind, reason, |editor| editor.execute(command))??)
    }

    /// Write from code: `f` gets a writer ([`Edit`]) and its writes are
    /// recorded as `options` says, with its reason. An undoable edit is one
    /// Undo entry of its own; a maintenance or outside-Undo edit makes no
    /// Undo entry. Whatever the door, a closure that fails rolls the edit
    /// back whole. Afterwards
    /// the selection and any composition in progress follow the text they
    /// were on. The writer also runs engine commands ([`Edit::execute`]),
    /// so a command made with a reason of its own, or joining the step
    /// before it ([`EditOptions::joining`]), is one edit.
    ///
    /// # Errors
    ///
    /// `f`'s error; [`Error::Busy`] when another call is running; the
    /// model's error when it could not roll a failed edit back.
    pub fn edit<T, E: From<Error>>(
        &self,
        options: EditOptions,
        f: impl FnOnce(&mut Edit<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        if !self.access()?.is_writable() {
            return Err(E::from(Error::ReadOnly));
        }
        let (written, failed) = self
            .run(options.kind(), Some(options.reason()), |editor| {
                let mut failed = None;
                let write = |editor: &mut Editor| match f(&mut Edit::new(editor)) {
                    Ok(value) => Ok(value),
                    Err(e) => {
                        failed = Some(e);
                        Err(ModelError::Invariant(REFUSED_BY_THE_CLOSURE.into()))
                    }
                };
                let written = match options.door {
                    Door::Undoable => editor.write_undoable(write),
                    Door::Joining => editor.write_joining(write),
                    Door::Maintenance | Door::OutsideUndo => editor.write_with_no_undo_entry(write),
                };
                (written, failed)
            })
            .map_err(E::from)?;
        match (written, failed) {
            (Ok(value), _) => Ok(value),
            (Err(ModelError::Invariant(why)), Some(e)) if why == REFUSED_BY_THE_CLOSURE => Err(e),
            (Err(e), _) => Err(E::from(Error::Model(e))),
        }
    }

    /// Install `plugin` under `key`, after the plugins already installed.
    /// It is asked about every command and composition from now on
    /// ([`crate::engine::plugin`]).
    ///
    /// # Errors
    ///
    /// [`Error::Plugin`] when a plugin of that name is installed;
    /// [`Error::Busy`] when another call is running.
    pub fn add_plugin<P: Plugin>(&self, key: &PluginKey<P>, plugin: P) -> Result<(), Error> {
        let mut editor = self
            .shared
            .editor
            .try_borrow_mut()
            .map_err(|_| Error::Busy)?;
        editor.install(key, plugin).map_err(Error::Plugin)
    }

    /// Take the plugin installed under `key` off, and hand it back.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running.
    pub fn remove_plugin<P: Plugin>(&self, key: &PluginKey<P>) -> Result<Option<P>, Error> {
        let mut editor = self
            .shared
            .editor
            .try_borrow_mut()
            .map_err(|_| Error::Busy)?;
        Ok(editor.uninstall(key))
    }

    /// Put `feature` on the document, after its features: its plugin,
    /// commands, keys, typing rules, hidden and drawn text, codecs and the
    /// blocks and kinds it allows, and in every view of the document its
    /// extension, renderers and looks. Every view is told
    /// ([`Notice::Plugin`]).
    ///
    /// # Errors
    ///
    /// [`Error::Feature`]: a name taken by another of its features or by
    /// the editor ([`FeatureError::NameTaken`]), blocks or marks the
    /// document's schema lacks ([`FeatureError::NotInSchema`]), and the
    /// refusals of [`Kit::with`]; nothing is put on.
    /// [`Error::Busy`] when another call is running.
    pub fn add_feature(&self, feature: impl Into<Feature>) -> Result<(), Error> {
        let feature = feature.into();
        let shared = &*self.shared;
        if shared.publishing.get() {
            return Err(Error::Busy);
        }
        let mut editor = shared.editor.try_borrow_mut().map_err(|_| Error::Busy)?;
        let mut features = shared.features.try_borrow_mut().map_err(|_| Error::Busy)?;
        feature::Placed::check_new(&feature, &features, &editor)?;
        let serial = shared.features_changed.get() + 1;
        let placed = feature::Placed::place(&mut editor, Rc::new(feature), serial)?;
        features.push(placed);
        shared.features_changed.set(serial);
        drop(features);
        self.tell_plugin_change(editor);
        Ok(())
    }

    /// Take the feature named `name` off: everything
    /// [`Self::add_feature`] puts on, from the document and from every
    /// view. The document keeps its blocks and marks, which still open
    /// and merge. Answers whether a feature of that name was on.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running.
    pub fn remove_feature(&self, name: &str) -> Result<bool, Error> {
        let shared = &*self.shared;
        if shared.publishing.get() {
            return Err(Error::Busy);
        }
        let mut editor = shared.editor.try_borrow_mut().map_err(|_| Error::Busy)?;
        let mut features = shared.features.try_borrow_mut().map_err(|_| Error::Busy)?;
        let Some(i) = features.iter().position(|p| p.name() == name) else {
            return Ok(false);
        };
        let placed = features.remove(i);
        placed.take_off(&mut editor);
        shared
            .features_changed
            .set(shared.features_changed.get() + 1);
        drop(features);
        self.tell_plugin_change(editor);
        Ok(true)
    }

    /// The names of the features on the document, in order.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is changing them.
    pub fn features(&self) -> Result<Vec<String>, Error> {
        let features = self.shared.features.try_borrow().map_err(|_| Error::Busy)?;
        Ok(features.iter().map(|p| p.name().to_owned()).collect())
    }

    pub(crate) fn placed_features(&self) -> Vec<(u64, Rc<Feature>)> {
        self.shared
            .features
            .try_borrow()
            .map(|placed| {
                placed
                    .iter()
                    .map(|p| (p.serial, p.feature.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn tell_plugin_change(&self, editor: std::cell::RefMut<'_, Editor>) {
        let shared = &*self.shared;
        let mark = editor.document().change_mark();
        drop(editor);
        let generation = shared.generation.get() + 1;
        shared.generation.set(generation);
        let notices = match shared.observers.try_borrow_mut() {
            Ok(mut observers) => observers.notices(mark, mark, |_| Notice::Plugin { generation }),
            Err(_) => Vec::new(),
        };
        self.publish(notices);
    }

    /// Read the plugin installed under `key`: `f`'s answer, or `None` when
    /// no plugin is installed under it.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] as [`Self::read`] answers it.
    pub fn plugin<P: Plugin, T>(
        &self,
        key: &PluginKey<P>,
        f: impl FnOnce(&P) -> T,
    ) -> Result<Option<T>, Error> {
        let editor = self.shared.editor.try_borrow().map_err(|_| Error::Busy)?;
        Ok(editor.plugin(key).map(f))
    }

    /// Change the plugin installed under `key`: `f`'s answer, or `None`
    /// when no plugin is installed under it. Every view of the document is
    /// told ([`Notice::Plugin`]), so what it draws from the plugin's state
    /// is drawn again.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running.
    pub fn plugin_mut<P: Plugin, T>(
        &self,
        key: &PluginKey<P>,
        f: impl FnOnce(&mut P) -> T,
    ) -> Result<Option<T>, Error> {
        let shared = &*self.shared;
        if shared.publishing.get() {
            return Err(Error::Busy);
        }
        let mut editor = shared.editor.try_borrow_mut().map_err(|_| Error::Busy)?;
        let Some(plugin) = editor.plugin_mut(key) else {
            return Ok(None);
        };
        let out = f(plugin);
        self.tell_plugin_change(editor);
        Ok(Some(out))
    }

    /// Whether the document may be written: what a view reads to show a
    /// caret and take typing, and what every command, edit and composition
    /// is held to ([`Access`]).
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] as [`Self::read`] answers it.
    pub fn access(&self) -> Result<Access, Error> {
        let editor = self.shared.editor.try_borrow().map_err(|_| Error::Busy)?;
        Ok(editor.access())
    }

    /// Make the document writable or read-only. Made read-only, a
    /// composition in progress is canceled. Every view of the document is told, as for a
    /// move of the selection, and shows or hides its caret.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running; the engine's or the
    /// store's error, canceling the composition, as [`Error::Model`].
    pub fn set_access(&self, access: Access) -> Result<Outcome, Error> {
        let reason = self.shared.profile.typing_reason();
        Ok(self.run(ChangeKind::Input, reason, |editor| {
            editor.set_access(access)
        })??)
    }

    /// Call `f` after every operation that changed the document or moved
    /// the selection, with what changed since its last call, until the
    /// returned [`Subscription`] is dropped. An edit made from inside `f`
    /// answers [`Error::Busy`]; reads work.
    pub fn observe(&self, f: impl FnMut(&Notice) + 'static) -> Subscription {
        let mark = self
            .shared
            .editor
            .try_borrow()
            .ok()
            .map(|editor| editor.document().change_mark());
        let id = self
            .shared
            .observers
            .borrow_mut()
            .add(mark, Rc::new(RefCell::new(f)));
        Subscription::new(&self.shared.observers, id)
    }

    /// A new reader's place in the record of changes, after every change
    /// made so far. [`Self::changed`] answers what changed since.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when called from inside an edit.
    pub fn watch(&self) -> Result<Watch, Error> {
        let editor = self.shared.editor.try_borrow().map_err(|_| Error::Busy)?;
        Ok(Watch {
            mark: editor.document().record_mark(),
        })
    }

    /// What changed since `watch` last looked, by block id, and move
    /// `watch` on to now. It reads only the records made since, so a
    /// reader that looks every frame pays for one change at a time.
    ///
    /// [`Changed::TooLongAgo`] when those records are gone: the watch
    /// looked too long ago (the document keeps the last 1024 changes) or
    /// was made on another document. Read the document again; the watch
    /// is moved on all the same.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when called from inside an edit.
    pub fn changed(&self, watch: &mut Watch) -> Result<Changed, Error> {
        let editor = self.shared.editor.try_borrow().map_err(|_| Error::Busy)?;
        let doc = editor.document();
        let changed = observe::changed_since(doc, watch.mark);
        watch.mark = doc.record_mark();
        Ok(changed)
    }

    /// Run `f` once no composition is open: at once when none is, or when
    /// the one in progress is committed, canceled or rolled back. `f` gets
    /// this document as the composition left it, with nothing borrowed, so
    /// it can read and edit. Called from inside another call, `f` waits for
    /// that call to end.
    pub fn after_composition(&self, f: impl FnOnce(&Document<B>) + 'static) {
        self.shared.queued.borrow_mut().push(Box::new(f));
        let idle = !self.shared.publishing.get()
            && self
                .shared
                .editor
                .try_borrow()
                .is_ok_and(|editor| !editor.is_composing());
        if idle {
            self.run_queued();
        }
    }

    /// How many notices this document has published: it grows by one for
    /// each operation that changed the document or moved the selection.
    pub fn generation(&self) -> u64 {
        self.shared.generation.get()
    }

    /// How many observers are subscribed now, views included.
    #[doc(hidden)]
    pub fn observer_count(&self) -> usize {
        self.shared.observers.try_borrow().map_or(0, |o| o.len())
    }

    /// The profile the document was created or opened under.
    pub fn profile(&self) -> &Profile {
        &self.shared.profile
    }

    /// The session editing it.
    pub fn session(&self) -> &Session {
        &self.shared.session
    }

    /// The editor inside, for suites that drive the engine (`internals`).
    /// The call samples the session's clock, stamps
    /// what `f` writes as input, and tells observers afterwards, as
    /// [`Self::execute`] does.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running.
    #[cfg(feature = "internals")]
    pub fn with_editor<T>(&self, f: impl FnOnce(&mut Editor) -> T) -> Result<T, Error> {
        let reason = self.shared.profile.typing_reason();
        self.run(ChangeKind::Input, reason, f)
    }

    fn run<T>(
        &self,
        kind: ChangeKind,
        reason: Option<&str>,
        f: impl FnOnce(&mut Editor) -> T,
    ) -> Result<T, Error> {
        let shared = &*self.shared;
        if shared.publishing.get() {
            return Err(Error::Busy);
        }
        let mut editor = shared.editor.try_borrow_mut().map_err(|_| Error::Busy)?;
        let now = shared.session.sample();
        editor.set_time_ms(now);
        let before = Seen::of(&editor);
        let context = context(&shared.session, kind, reason, now);
        editor.doc.set_commit_context(Some(&context));
        let out = f(&mut editor);
        editor.doc.set_commit_context(None);
        if editor.document().change_mark() != before.mark {
            shared.sync.note_local_write();
        }
        let notices = self.notices(&editor, before);
        let composing = editor.is_composing();
        drop(editor);
        if !composing {
            shared.composer.set(None);
        }
        self.publish(notices);
        if !composing {
            self.run_queued();
        }
        Ok(out)
    }

    fn notices(&self, editor: &Editor, before: Seen) -> Vec<(observe::Observer, Notice)> {
        let after = Seen::of(editor);
        if after == before {
            return Vec::new();
        }
        let generation = self.shared.generation.get() + 1;
        self.shared.generation.set(generation);
        let Ok(mut observers) = self.shared.observers.try_borrow_mut() else {
            return Vec::new();
        };
        if observers.is_empty() {
            return Vec::new();
        }
        let doc = editor.document();
        observers.notices(before.mark, after.mark, |from| {
            match doc.touches_since(from) {
                None => Notice::Reset { generation },
                Some([]) => Notice::Selection { generation },
                Some(records) => Notice::Content {
                    generation,
                    what: observe::What::of(records),
                },
            }
        })
    }

    fn publish(&self, notices: Vec<(observe::Observer, Notice)>) {
        if notices.is_empty() {
            return;
        }
        self.shared.publishing.set(true);
        let _publishing = Publishing(&self.shared.publishing);
        for (observer, notice) in notices {
            if let Ok(mut observer) = observer.try_borrow_mut() {
                observer(&notice);
            }
        }
    }

    fn run_queued(&self) {
        if self.shared.draining.replace(true) {
            return;
        }
        loop {
            let composing = self
                .shared
                .editor
                .try_borrow()
                .map_or(true, |editor| editor.is_composing());
            if composing {
                break;
            }
            let next = {
                let mut queued = self.shared.queued.borrow_mut();
                if queued.is_empty() {
                    break;
                }
                queued.remove(0)
            };
            next(self);
        }
        self.shared.draining.set(false);
    }
}

impl<B: Persistent> Document<B> {
    /// The document `opening` holds, saved by a store of `backend`'s,
    /// opened under `profile` for `session`'s author: a store's own saved
    /// bytes, or a [`Checkpoint`], whose batches no upload confirmed go out
    /// again ([`Opening`]). Any repair opening makes is stamped with the
    /// session before it is written, and goes out as this replica's own
    /// change. The document opens with no Undo history.
    ///
    /// # Errors
    ///
    /// The store's error for bytes it cannot read, a mismatch for a
    /// checkpoint saved under another format, and
    /// [`ModelError::Invariant`] for a store that holds no document.
    pub fn open<'a>(
        backend: B,
        profile: Profile,
        session: Session,
        opening: impl Into<Opening<'a, B>>,
    ) -> Result<Document<B>, Error> {
        let (mut store, start) = sync::load(&backend, profile.format(), opening.into())?;
        session::give_store(&mut *store, &session);
        let loaded = store.version();
        let now = session.sample();
        store.set_commit_context(Some(&context(&session, ChangeKind::Repair, None, now)));
        let mut doc = model::Document::wrap(store, profile.schema.clone())?;
        doc.set_commit_context(None);
        let sync = Document::<B>::opening_queue(&mut doc, &loaded, start);
        Document::wrap(backend, profile, session, doc, now, sync)
    }
}

fn context(session: &Session, kind: ChangeKind, reason: Option<&str>, now: u64) -> ChangeContext {
    ChangeContext {
        author: Some(session.author().to_owned()),
        kind: Some(kind),
        reason: reason.map(str::to_owned),
        time_ms: i64::try_from(now).ok(),
    }
}

/// The document lent for reading ([`Document::read`]): every read of the
/// model, and the selection and composition.
pub struct Read<'a> {
    editor: &'a Editor,
}

impl<'a> Read<'a> {
    pub(crate) fn new(editor: &'a Editor) -> Read<'a> {
        Read { editor }
    }

    /// The selection.
    pub fn selection(&self) -> Selection {
        self.editor.selection()
    }

    /// What copying `selection` writes to the clipboard: its plain text,
    /// its HTML and its fragment, as [`Command::Copy`] writes them with
    /// `selection` selected, before the plugins'
    /// [`Plugin::on_copy`] hooks. Copy and this read make the payload in
    /// one place, so its HTML is the clipboard's byte for byte: what is
    /// hidden is left out and a selected container's level is dropped,
    /// where [`Self::fragment`] keeps both. `None` for a collapsed
    /// selection with nothing drawn at it. The document's own selection
    /// does not move.
    ///
    /// [`Selection::All`] with the document's length
    /// ([`crate::model::Contents::len`]) copies everything, as Select All
    /// then Copy does.
    pub fn copied(&self, selection: &Selection) -> Option<crate::engine::ClipboardPayload> {
        self.editor.copy_of(selection)
    }

    /// The grid of the table `id`: its row and column ids in order, and
    /// the cell over each slot. `None` when the document has no such
    /// table.
    pub fn table(
        &self,
        id: &crate::model::TableId,
    ) -> Option<std::sync::Arc<crate::model::TableMap>> {
        self.editor.document().table(id)
    }

    /// What `command` does to the document ([`Command::effect`]), and for a
    /// [`Command::Custom`] command the effect it was registered with.
    pub fn effect(&self, command: &Command) -> Effect {
        self.editor.effect(command)
    }

    /// Who the document is edited by: the session's author
    /// ([`Session::author`]), whose id every change made here carries.
    pub fn author(&self) -> &str {
        &self.editor.author
    }

    /// The session's clock, in milliseconds, as it was read for the
    /// operation under way ([`Session::clock`]).
    pub fn time_ms(&self) -> u64 {
        self.editor.time_ms()
    }

    /// True while a composition is in progress.
    pub fn is_composing(&self) -> bool {
        self.editor.is_composing()
    }

    /// The composed text's range, while a composition is in progress.
    pub fn composition_range(&self) -> Option<Range> {
        self.editor.composition_range()
    }

    /// What is drawn in the document as it stands
    /// ([`crate::engine::drawn`]): every drawn-text provider's answer and
    /// the preview, as the views draw them. Empty when no provider is
    /// registered and no preview is set. A plugin's hooks read it here,
    /// and a feature's command through [`Edit::read`], where it is the
    /// document as the command's writes so far left it.
    pub fn drawn(&self) -> Rc<crate::engine::drawn::Drawn> {
        self.editor.drawn()
    }

    /// What is hidden in the document as it stands
    /// ([`crate::engine::hidden`]): every hidden-text provider's answer,
    /// resolved ([`crate::engine::hidden::Hidden::spans`]). It asks no
    /// drawn-text provider, so a reader that needs only what is hidden
    /// does not pay for what is drawn; [`Self::drawn`] holds the same
    /// spans beside the drawn runs.
    pub fn hidden(&self) -> Rc<crate::engine::hidden::Hidden> {
        self.editor.hidden()
    }

    /// The marks the next typed text carries at a caret: the formatting
    /// toggled on there since the caret last moved, else the marks at the
    /// caret. Over a range, the marks that cover all of the selected text,
    /// which [`Command::ToggleFormat`] would take off. A feature's command
    /// reads it through [`Edit::read`], to toggle a mark only when the
    /// caret does not already carry it.
    pub fn active_marks(&self) -> std::collections::BTreeSet<crate::model::Mark> {
        self.editor.active_marks()
    }

    /// The HTML codecs of the document's atom families, as its features
    /// registered them ([`crate::document::Feature::codec`]). A plugin's
    /// [`Plugin::on_copy`] that rewrites the copied fragment writes its
    /// HTML and plain text again with these, as the copy itself did
    /// ([`crate::engine::html::to_html_fragment`]), so its atoms keep
    /// their registered spelling.
    pub fn atom_codecs(&self) -> &crate::engine::AtomCodecs {
        self.editor.atom_codecs()
    }
}

impl crate::view::extension::Host<'_> {
    /// The document as [`crate::Document::read`] lends it to an
    /// application: the model's reads ([`crate::model::Contents`], through
    /// `Deref`), the selection, whether a composition is in progress
    /// ([`crate::document::Read::is_composing`]), and what is drawn and
    /// hidden ([`crate::document::Read::drawn`], whose
    /// [`crate::engine::drawn::Drawn::stamp`] keys a look to the drawn
    /// text). An extension reads the document here, not through the
    /// engine.
    pub fn read(&self) -> Read<'_> {
        Read::new(self.editor())
    }

    /// The plugin installed under `key`, by a feature or by
    /// [`crate::Document::add_plugin`], for reading its state: what a
    /// feature's extension asks of the plugin beside it. `None` when no
    /// such plugin is installed.
    pub fn plugin<P: Plugin>(&self, key: &PluginKey<P>) -> Option<&P> {
        self.editor().plugin(key)
    }
}

impl Deref for Read<'_> {
    type Target = model::Contents;

    fn deref(&self) -> &model::Contents {
        self.editor.document()
    }
}

impl fmt::Debug for Read<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Read").field("editor", self.editor).finish()
    }
}
