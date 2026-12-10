use std::cell::{Cell, RefCell};
use std::rc::Rc;

use proseframe::Document;
use proseframe::document::testing::Chosen;
use proseframe::document::{
    EditOptions, Error, Initial, Notice, Plugin, PluginKey, Read, Request, Session,
};
use proseframe::engine::{Command, Selection};
use proseframe::model::Schema;
use proseframe::view::clock::{Clock, ManualClock};

use super::{AUTHOR, Counted, handle, profile, texts, type_text};

fn notices(
    doc: &Document<Chosen>,
) -> (Rc<RefCell<Vec<Notice>>>, proseframe::document::Subscription) {
    let seen: Rc<RefCell<Vec<Notice>>> = Rc::default();
    let log = seen.clone();
    let subscription = doc.observe(move |n| log.borrow_mut().push(n.clone()));
    (seen, subscription)
}

#[test]
fn an_edit_from_inside_an_observer_is_busy_and_does_nothing() {
    let (doc, _clock) = handle(&["ab"]);
    let answers: Rc<RefCell<Vec<(bool, bool, String)>>> = Rc::default();
    let log = answers.clone();
    let inner = doc.clone();
    let _subscription = doc.observe(move |_| {
        let edit = inner.edit(EditOptions::maintenance("Echo"), |w| {
            w.insert(&w.read().start(), "!")
        });
        let typed = inner.execute(Command::InsertText("?".into()));
        let read = inner.read(|r| r.block_text(0).unwrap()).unwrap();
        log.borrow_mut().push((
            matches!(edit, Err(Error::Busy)),
            matches!(typed, Err(Error::Busy)),
            read,
        ));
    });
    type_text(&doc, "c");
    assert_eq!(*answers.borrow(), [(true, true, "abc".to_owned())]);
    assert_eq!(texts(&doc), ["abc"]);
}

struct WritesAfterEachCommand(Rc<RefCell<Option<Document<Chosen>>>>, Rc<Cell<bool>>);

impl Plugin for WritesAfterEachCommand {
    fn before_edit(&mut self, _request: &Request<'_>, _doc: &Read<'_>) {
        if let Some(doc) = &*self.0.borrow() {
            let written = doc.edit(EditOptions::maintenance("Echo"), |w| {
                w.insert(&w.read().start(), "!")
            });
            self.1.set(matches!(written, Err(Error::Busy)));
        }
    }
}

static WRITES_AFTER_EACH_COMMAND: PluginKey<WritesAfterEachCommand> =
    PluginKey::new("test.writes-after-each-command");

#[test]
fn a_clone_used_while_the_document_is_borrowed_is_busy_not_a_panic() {
    let (doc, _clock) = handle(&["ab"]);
    let inner = doc.clone();
    let read_inside = doc
        .edit(EditOptions::undoable("Write"), |w| {
            w.insert(&w.read().start(), "x")?;
            Ok::<_, Error>(inner.read(|r| r.len()))
        })
        .unwrap();
    assert!(matches!(read_inside, Err(Error::Busy)));

    let slot: Rc<RefCell<Option<Document<Chosen>>>> = Rc::default();
    let busy = Rc::new(Cell::new(false));
    doc.add_plugin(
        &WRITES_AFTER_EACH_COMMAND,
        WritesAfterEachCommand(slot.clone(), busy.clone()),
    )
    .unwrap();
    *slot.borrow_mut() = Some(doc.clone());
    type_text(&doc, "c");
    *slot.borrow_mut() = None;
    assert!(busy.get());
    assert_eq!(texts(&doc), ["xabc"]);
}

#[test]
fn each_observer_hears_content_and_selection_moves_and_an_unchanged_call_publishes_nothing() {
    let (doc, _clock) = handle(&["ab"]);
    let (seen, _subscription) = notices(&doc);
    type_text(&doc, "c");
    for _ in 0..2 {
        doc.edit(EditOptions::maintenance("Put the caret"), |w| {
            w.select(Selection::caret(1))
        })
        .unwrap();
    }
    let seen = seen.borrow();
    assert_eq!(seen.len(), 2);
    assert!(matches!(&seen[0], Notice::Content { what, .. } if what.text.len() == 1));
    assert!(matches!(seen[1], Notice::Selection { .. }));
    assert!(seen[0].generation() < seen[1].generation());
    assert_eq!(seen[1].generation(), doc.generation());
}

#[test]
fn an_observer_whose_changes_are_no_longer_kept_is_told_to_read_again() {
    let (doc, _clock) = handle(&[""]);
    let (seen, _subscription) = notices(&doc);
    doc.edit(EditOptions::maintenance("Fill"), |w| {
        for _ in 0..2100 {
            w.insert(&w.read().start(), "a")?;
        }
        Ok::<_, Error>(())
    })
    .unwrap();
    assert!(matches!(seen.borrow()[..], [Notice::Reset { .. }]));
}

#[test]
fn dropping_a_subscription_stops_its_notices() {
    let (doc, _clock) = handle(&["ab"]);
    let (seen, subscription) = notices(&doc);
    type_text(&doc, "c");
    drop(subscription);
    type_text(&doc, "d");
    assert_eq!(seen.borrow().len(), 1);
}

#[derive(Clone)]
struct Counting {
    clock: ManualClock,
    samples: Rc<Cell<usize>>,
}

impl Clock for Counting {
    fn now_ms(&self) -> u64 {
        self.samples.set(self.samples.get() + 1);
        self.clock.now_ms()
    }
}

#[test]
fn a_typed_key_samples_the_clock_once_reads_no_version_serializes_nothing_and_tells_each_observer_once_and_its_delivery_costs_one_marker()
 {
    let samples = Rc::new(Cell::new(0));
    let clock = Counting {
        clock: ManualClock::new(1_700_000_000_000),
        samples: samples.clone(),
    };
    let switch = Rc::new(RefCell::new(None));
    let doc = Document::create(
        Counted(switch.clone()),
        profile(Schema::builtin()),
        Session::new(AUTHOR).with_clock(clock),
        Initial::new(),
    )
    .unwrap();
    let switch = switch.borrow().clone().unwrap();
    let heard: Vec<Rc<Cell<usize>>> = (0..3).map(|_| Rc::default()).collect();
    let _subscriptions: Vec<_> = heard
        .iter()
        .map(|count| {
            let count = count.clone();
            doc.observe(move |_| count.set(count.get() + 1))
        })
        .collect();
    let versions_of_a_key = || {
        let versions = switch.versions();
        let typed = doc.execute(Command::InsertText("a".into())).unwrap();
        assert!(typed.is_applied());
        switch.versions() - versions
    };
    assert_eq!(versions_of_a_key(), 0);
    super::block_on(doc.deliver(async |_| Ok::<(), ()>(()))).unwrap();
    let serialized = switch.serializations();
    let versions = switch.versions();
    for count in &heard {
        count.set(0);
    }
    samples.set(0);
    assert!(
        doc.execute(Command::InsertText("a".into()))
            .unwrap()
            .is_applied()
    );
    assert_eq!(samples.get(), 1);
    assert_eq!(switch.serializations(), serialized);
    assert_eq!(switch.versions(), versions);
    assert!(doc.unsent());
    assert_eq!(doc.unconfirmed(), 0);
    assert!(heard.iter().all(|count| count.get() == 1));
}
