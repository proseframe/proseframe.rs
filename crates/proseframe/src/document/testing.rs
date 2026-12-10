//! Test support for the handle: [`Chosen`], the backend whose store the
//! environment variable `PROSEFRAME_STORE` names
//! ([`crate::model::testing`]), so the same suites run on every store with
//! a typed handle; and the doors the layer suites drive with no view: a
//! key through the keymap ([`crate::Document::press`]), an input method's
//! composition ([`crate::Document::compose`]), and, with `internals`, a
//! feature on an editor with no handle (`Editor::add_feature`). Also a chosen
//! Automerge actor for the documents a closure opens
//! ([`with_store_actor`]).

use std::cell::RefCell;

use crate::document::{Backend, BackgroundMerge, Error, Persistent, Replicated, RetainedHistory};
use crate::engine::{Keystroke, Outcome};
use crate::store::{ChangeKind, Store, StoreError};

thread_local! {
    static STORE_ACTOR: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// Runs `f`, giving every Automerge store a document creates, opens,
/// adopts or forks on this thread meanwhile the actor `actor` instead of
/// a fresh one, for a test that replays edits made at once. Automerge
/// breaks a tie between concurrent writes by actor, so replicas whose
/// actors are chosen settle every tie the same way on every run. Two
/// replicas must never write under one actor: open each in its own call.
/// The memory and Yrs stores ignore it.
pub fn with_store_actor<T>(actor: impl Into<Vec<u8>>, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Vec<u8>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            STORE_ACTOR.with(|a| *a.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(STORE_ACTOR.with(|a| a.borrow_mut().replace(actor.into())));
    f()
}

#[cfg(feature = "automerge")]
pub(crate) fn pin_store_actor(store: &mut dyn Store) {
    STORE_ACTOR.with(|actor| {
        let Some(actor) = actor.borrow().clone() else {
            return;
        };
        let store: &mut dyn std::any::Any = store;
        if let Some(store) = store.downcast_mut::<crate::store::automerge::AutomergeStore>() {
            store.pin_actor(&actor);
        }
    });
}

/// The store this run's documents live on, as a backend. It claims every
/// capability; a call its store lacks answers as that store does, so a
/// test asks [`crate::model::testing::skip_unless_merge`] and the others
/// first.
#[derive(Clone, Copy, Debug, Default)]
pub struct Chosen;

impl Backend for Chosen {
    fn create_store(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(crate::model::testing::fresh_store())
    }
}

impl Persistent for Chosen {
    fn load_store(&self, bytes: &[u8]) -> Result<Box<dyn Store>, StoreError> {
        crate::model::testing::load_store(bytes).map_err(|e| match e {
            crate::model::ModelError::Store(e) => e,
            other => StoreError::InvalidData(other.to_string()),
        })
    }
}

impl Replicated for Chosen {}

impl BackgroundMerge for Chosen {}

impl RetainedHistory for Chosen {}

/// What an input method does next, delivered with [`crate::Document::compose`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compose<'a> {
    /// Start a composition at the selection.
    Begin,
    /// Show `text` as the composition so far, with the input method's
    /// caret `caret` characters into it.
    Update {
        /// The composed text so far.
        text: &'a str,
        /// Where the input method's caret is in it, in characters.
        caret: usize,
    },
    /// Keep the composed text.
    End,
    /// Take the composed text back out.
    Cancel,
}

impl<B: Backend> crate::Document<B> {
    /// Deliver `key` through the keymap, as a view's key handler does: the
    /// command it is bound to runs at the selection, recorded as typing.
    /// For the handle's own suites, which have no view.
    ///
    /// # Errors
    ///
    /// As [`crate::Document::execute`]; a key bound to nothing is
    /// `Ok(Outcome::Rejected(..))`.
    pub fn press(&self, key: &Keystroke) -> Result<Outcome, Error> {
        let reason = self.shared.profile.typing_reason();
        Ok(self.run(ChangeKind::Input, reason, |editor| editor.handle_key(key))??)
    }

    /// Deliver one step of an input method's composition, as a view's
    /// input method does, recorded as typing. For the handle's own suites,
    /// which have no view.
    ///
    /// # Errors
    ///
    /// As [`crate::Document::execute`]; a step with no composition to
    /// apply to is `Ok(Outcome::Rejected(..))`.
    pub fn compose(&self, step: Compose<'_>) -> Result<Outcome, Error> {
        let reason = self.shared.profile.typing_reason();
        Ok(self.run(ChangeKind::Input, reason, |editor| match step {
            Compose::Begin => editor.begin_composition(),
            Compose::Update { text, caret } => editor.update_composition(text, caret),
            Compose::End => editor.end_composition(),
            Compose::Cancel => editor.cancel_composition(),
        })??)
    }
}

#[cfg(any(test, feature = "internals"))]
mod bare_editor {
    use std::rc::Rc;

    use crate::document::feature::Placed;
    use crate::document::{Feature, FeatureError};
    use crate::engine::Editor;

    impl Editor {
        /// Put `feature` on this editor, as [`crate::Document::add_feature`]
        /// puts it on a handle's: its plugins, commands, rules, codecs and
        /// providers. For the engine's suites, which drive an editor with no
        /// handle, in the order they are put on. It cannot be taken off again,
        /// and it is not checked against the features put on before it.
        ///
        /// # Errors
        ///
        /// A feature whose schema items this editor's schema lacks, or that
        /// does not fit its platform's keymap, as
        /// [`crate::Document::add_feature`] refuses it.
        pub fn add_feature(&mut self, feature: impl Into<Feature>) -> Result<(), FeatureError> {
            let feature = Rc::new(feature.into());
            Placed::check_new(&feature, &[], self)?;
            Placed::place(self, feature, 0).map(drop)
        }

        /// Edit as `author` from now on: the id [`crate::document::Read::author`]
        /// answers, which a [`crate::Document`] takes from its session.
        pub fn set_author(&mut self, author: impl Into<String>) {
            self.author = author.into();
        }
    }
}
