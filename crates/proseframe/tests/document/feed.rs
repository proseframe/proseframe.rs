use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use proseframe::Document;
use proseframe::adapter::store::Persistent;
use proseframe::document::testing::Chosen;
use proseframe::document::{
    Backend, Changed, EditOptions, Error, Here, Notice, Replicated, Watch, What,
};
use proseframe::engine::{Boundary, Command, NodeRef};
use proseframe::model::{BlockId, Mark, builtin, testing};

use super::{block_on, counted, handle, ids, session};

fn set(ids: &[&BlockId]) -> BTreeSet<BlockId> {
    ids.iter().map(|id| (*id).clone()).collect()
}

fn since<B: Backend>(doc: &Document<B>, watch: &mut Watch) -> What {
    match doc.changed(watch).unwrap() {
        Changed::Since(what) => what,
        Changed::TooLongAgo => panic!("the records since the watch are gone"),
    }
}

struct Readers {
    every_frame: Watch,
    frames: Vec<What>,
    pushed: Rc<RefCell<Vec<What>>>,
    _subscription: proseframe::document::Subscription,
}

impl Readers {
    fn new(doc: &Document<Chosen>) -> Readers {
        let pushed: Rc<RefCell<Vec<What>>> = Rc::default();
        let log = pushed.clone();
        let subscription = doc.observe(move |notice| {
            if let Notice::Content { what, .. } = notice {
                log.borrow_mut().push(what.clone());
            }
        });
        Readers {
            every_frame: doc.watch().unwrap(),
            frames: Vec::new(),
            pushed,
            _subscription: subscription,
        }
    }

    fn frame(&mut self, doc: &Document<Chosen>) -> What {
        let what = since(doc, &mut self.every_frame);
        self.frames.push(what.clone());
        what
    }
}

fn bold() -> Mark {
    Mark::flag(builtin::BOLD)
}

#[test]
fn a_text_change_a_formatting_change_and_a_move_are_each_named_by_id_to_every_reader() {
    let (doc, _clock) = handle(&["frost line", "late planting", "the gate"]);
    let [frost, late, gate] = <[BlockId; 3]>::try_from(ids(&doc)).unwrap();
    let mut rarely = doc.watch().unwrap();
    let mut readers = Readers::new(&doc);

    doc.edit(EditOptions::undoable("Write"), |w| {
        let at = w.read().block(&frost).unwrap().start();
        w.insert(&at, "hard ")
    })
    .unwrap();
    assert_eq!(
        readers.frame(&doc),
        What {
            text: set(&[&frost]),
            ..What::default()
        }
    );

    doc.edit(EditOptions::undoable("Bold"), |w| {
        w.format(&w.read().find("planting").unwrap(), &bold(), true)
    })
    .unwrap();
    assert_eq!(
        readers.frame(&doc),
        What {
            formatting: set(&[&late]),
            ..What::default()
        }
    );

    let gate_at = doc.read(|r| r.block(&gate).unwrap().start()).unwrap();
    let pos = doc.read(|r| r.position_of(&gate_at).unwrap()).unwrap();
    let moved = doc
        .execute(Command::MoveNodes {
            nodes: vec![NodeRef::block(pos - 1)],
            to: Boundary::new(0, 0),
        })
        .unwrap();
    assert!(moved.is_applied());
    let order = ids(&doc);
    assert_eq!(order[1..], [frost.clone(), late.clone()]);
    let landed = order[0].clone();
    assert_eq!(doc.read(|r| r.block_text(0).unwrap()).unwrap(), "the gate");
    let move_seen = readers.frame(&doc);
    assert_eq!(
        move_seen,
        What {
            moved: BTreeMap::from([(gate.clone(), landed.clone())]),
            order: true,
            ..What::default()
        }
    );

    assert_eq!(*readers.pushed.borrow(), readers.frames);
    assert_eq!(
        since(&doc, &mut rarely),
        What {
            text: set(&[&frost]),
            formatting: set(&[&late]),
            moved: BTreeMap::from([(gate, landed)]),
            order: true,
            ..What::default()
        }
    );
    assert!(since(&doc, &mut rarely).is_empty());
}

#[test]
fn blocks_added_and_removed_are_named_and_one_added_and_removed_between_looks_is_not() {
    let (doc, _clock) = handle(&["frost line", "late planting"]);
    let [frost, late] = <[BlockId; 2]>::try_from(ids(&doc)).unwrap();
    let mut watch = doc.watch().unwrap();
    let mut rarely = doc.watch().unwrap();

    let split = doc
        .edit(EditOptions::undoable("Split"), |w| {
            let at = w.read().find("line").unwrap().start().clone();
            w.split(&at, proseframe::model::BlockType::Paragraph)
        })
        .unwrap();
    assert_eq!(
        since(&doc, &mut watch),
        What {
            text: set(&[&frost]),
            added: set(&[&split]),
            ..What::default()
        }
    );

    doc.edit(EditOptions::undoable("Cut"), |w| {
        w.remove_block(&split)?;
        w.remove_block(&late)
    })
    .unwrap();
    assert_eq!(
        since(&doc, &mut watch),
        What {
            removed: set(&[&split, &late]),
            ..What::default()
        }
    );
    assert_eq!(
        since(&doc, &mut rarely),
        What {
            text: set(&[&frost]),
            removed: set(&[&late]),
            ..What::default()
        }
    );
}

#[test]
fn removing_the_first_block_names_only_it_and_every_other_block_keeps_its_id_and_places() {
    let (doc, _clock) = handle(&["one", "two", "three", "four"]);
    let [one, two, three, four] = <[BlockId; 4]>::try_from(ids(&doc)).unwrap();
    let held = doc.read(|r| r.find("wo").unwrap()).unwrap();
    let mut watch = doc.watch().unwrap();
    doc.edit(EditOptions::undoable("Cut"), |w| w.remove_block(&one))
        .unwrap();
    assert_eq!(
        since(&doc, &mut watch),
        What {
            removed: set(&[&one]),
            ..What::default()
        }
    );
    assert_eq!(ids(&doc), [two, three, four]);
    assert_eq!(doc.read(|r| r.text_of(&held)).unwrap().as_deref(), Ok("wo"));
}

fn a_teammates_change_is_named<B: Persistent + Replicated + Clone>(doc: &Document<B>) {
    let [frost, late] = <[BlockId; 2]>::try_from(ids(doc)).unwrap();
    let mut watch = doc.watch().unwrap();
    let teammate = doc.fork(session().0).unwrap();
    teammate
        .edit(EditOptions::undoable("Write"), |w| {
            let at = w.read().block(&late).unwrap().start();
            w.insert(&at, "very ")?;
            w.format(&w.read().find("frost").unwrap(), &bold(), true)
        })
        .unwrap();
    let packet = teammate.replica_packet().unwrap();
    block_on(doc.receive(&packet, Here)).unwrap();
    assert_eq!(
        since(doc, &mut watch),
        What {
            text: set(&[&late]),
            formatting: set(&[&frost]),
            ..What::default()
        }
    );
}

#[test]
fn a_teammates_change_taken_in_is_named_by_id() {
    if !testing::skip_unless_merge() {
        return;
    }
    a_teammates_change_is_named(&handle(&["frost line", "late planting"]).0);
    let (doc, switch) = counted(&["frost line", "late planting"]);
    switch.reset_merges();
    a_teammates_change_is_named(&doc);
}

#[test]
fn a_reader_that_looked_too_long_ago_or_at_another_document_is_told_to_read_again() {
    let (doc, _clock) = handle(&[""]);
    let mut watch = doc.watch().unwrap();
    doc.edit(EditOptions::maintenance("Fill"), |w| {
        for _ in 0..2100 {
            w.insert(&w.read().start(), "a")?;
        }
        Ok::<_, Error>(())
    })
    .unwrap();
    assert_eq!(doc.changed(&mut watch).unwrap(), Changed::TooLongAgo);
    assert_eq!(
        doc.changed(&mut watch).unwrap(),
        Changed::Since(What::default())
    );

    let (other, _clock) = handle(&["x"]);
    let mut theirs = other.watch().unwrap();
    assert_eq!(doc.changed(&mut theirs).unwrap(), Changed::TooLongAgo);
}
