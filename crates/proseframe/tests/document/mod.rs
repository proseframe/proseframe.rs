#![allow(unreachable_pub)]

use std::cell::RefCell;
use std::rc::Rc;

use proseframe::Document;
use proseframe::adapter::store::Persistent;
use proseframe::document::testing::Chosen;
use proseframe::document::{Backend, Initial, Profile, Replicated, Session};
use proseframe::engine::Command;
use proseframe::model::{BlockId, Fragment, Schema};
use proseframe::view::clock::ManualClock;

use proseframe::adapter::store::Store;
use proseframe::store::StoreError;

use crate::engine::common::editors::every_block;
use crate::model::common::failing::{FailingStore, Switch};

mod anchors;
mod composition;
mod contents;
mod edits;
mod features;
mod feed;
mod fields;
#[cfg(feature = "automerge")]
mod history;
#[cfg(feature = "automerge")]
mod inspect;
mod looks;
mod observers;
mod opening;
mod places;
mod plugins;
#[cfg(feature = "automerge")]
mod records;
mod replicas;
mod search;
mod sync;
mod writes;

pub const AUTHOR: &str = "p-17";
pub const TYPING: &str = "Edit text";

pub fn profile(schema: Schema) -> Profile {
    let config = every_block(&schema);
    Profile::new("test-notes", schema, config).with_typing_reason(TYPING)
}

pub fn session() -> (Session, ManualClock) {
    let clock = ManualClock::new(1_700_000_000_000);
    (Session::new(AUTHOR).with_clock(clock.clone()), clock)
}

#[derive(Clone)]
pub struct Counted(pub Rc<RefCell<Option<Switch>>>);

impl Backend for Counted {
    fn create_store(&self) -> Result<Box<dyn Store>, StoreError> {
        let (store, switch) = FailingStore::new(Chosen.create_store()?);
        *self.0.borrow_mut() = Some(switch);
        Ok(Box::new(store))
    }
}

impl Persistent for Counted {
    fn load_store(&self, bytes: &[u8]) -> Result<Box<dyn Store>, StoreError> {
        Chosen.load_store(bytes)
    }
}

impl Replicated for Counted {}

pub fn handle(paragraphs: &[&str]) -> (Document<Chosen>, ManualClock) {
    let (session, clock) = session();
    let initial = Initial::new().content(paragraphs_of(paragraphs));
    let doc = Document::create(Chosen, profile(Schema::builtin()), session, initial).unwrap();
    (doc, clock)
}

pub fn counted(paragraphs: &[&str]) -> (Document<Counted>, Switch) {
    let made = Rc::new(RefCell::new(None));
    let doc = Document::create(
        Counted(made.clone()),
        profile(Schema::builtin()),
        session().0,
        Initial::new().content(paragraphs_of(paragraphs)),
    )
    .unwrap();
    let switch = made.borrow().clone().unwrap();
    (doc, switch)
}

pub fn paragraphs_of(texts: &[&str]) -> Fragment {
    Fragment::build(|f| {
        for text in texts {
            f.paragraph().text(text);
        }
    })
}

pub fn ids<B: Backend>(doc: &Document<B>) -> Vec<BlockId> {
    doc.read(|r| r.blocks().map(|b| b.id().clone()).collect())
        .unwrap()
}

pub fn texts(doc: &Document<Chosen>) -> Vec<String> {
    doc.read(|r| {
        (0..r.block_count())
            .map(|i| r.block_text(i).unwrap())
            .collect()
    })
    .unwrap()
}

pub fn type_text(doc: &Document<Chosen>, text: &str) {
    assert!(
        doc.execute(Command::InsertText(text.into()))
            .unwrap()
            .is_applied()
    );
}

pub fn undo(doc: &Document<Chosen>) -> bool {
    doc.execute(Command::Undo).unwrap().is_applied()
}

struct Unpark(std::thread::Thread);

impl std::task::Wake for Unpark {
    fn wake(self: std::sync::Arc<Self>) {
        self.0.unpark();
    }
}

pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let waker = std::task::Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
    let mut cx = std::task::Context::from_waker(&waker);
    loop {
        if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::park();
    }
}
