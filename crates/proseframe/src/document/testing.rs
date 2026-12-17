//! Test support for the handle: [`Chosen`], the backend whose store the
//! environment variable `PROSEFRAME_STORE` names
//! ([`crate::model::testing`]), so the same suites run on every store with
//! a typed handle; and the doors the layer suites drive with no view: a
//! key through the keymap ([`crate::Document::press`]), an input method's
//! composition ([`crate::Document::compose`]), and, with `internals`, a
//! feature on an editor with no handle (`Editor::add_feature`).

use std::cell::RefCell;

use crate::document::{Backend, BackgroundMerge, Error, Persistent, Replicated, RetainedHistory};
use crate::engine::{Keystroke, Outcome};
use crate::store::{ChangeKind, Store, StoreError};

thread_local! {
    static STORE_ACTOR: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compose<'a> {
    Begin,
    Update { text: &'a str, caret: usize },
    End,
    Cancel,
}

impl<B: Backend> crate::Document<B> {
    pub fn press(&self, key: &Keystroke) -> Result<Outcome, Error> {
        let reason = self.shared.profile.typing_reason();
        Ok(self.run(ChangeKind::Input, reason, |editor| editor.handle_key(key))??)
    }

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
        pub fn add_feature(&mut self, feature: impl Into<Feature>) -> Result<(), FeatureError> {
            let feature = Rc::new(feature.into());
            Placed::check_new(&feature, &[], self)?;
            Placed::place(self, feature, 0).map(drop)
        }

        pub fn set_author(&mut self, author: impl Into<String>) {
            self.author = author.into();
        }
    }
}
