use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use proptest::prelude::*;
use proseframe::Document;
use proseframe::adapter::store::Store;
use proseframe::document::testing::Chosen;
use proseframe::document::{
    Background, Checkpoint, Delivered, DeliveryError, DeliveryId, EditOptions, Error, Here,
    Outgoing, Packet, Received, Replicated,
};
use proseframe::engine::Selection;
use proseframe::model::{ModelError, Schema, testing};

use super::{block_on, handle, profile, session, texts, type_text};
use crate::proptest_config as props;
use proseframe::store::testing::Replicas;

type Relay = RefCell<Vec<(DeliveryId, Vec<u8>)>>;

fn syncs() -> bool {
    testing::skip_unless_merge() && testing::skip_unless_persist()
}

fn put(relay: &Relay, out: &Outgoing) {
    let mut relay = relay.borrow_mut();
    if !relay.iter().any(|(id, _)| *id == out.id()) {
        relay.push((out.id(), out.bytes().to_vec()));
    }
}

fn deliver(doc: &Document<Chosen>, relay: &Relay) -> Delivered {
    block_on(doc.deliver(async |out: Outgoing| {
        put(relay, &out);
        Ok::<(), ()>(())
    }))
    .unwrap()
}

fn deliver_all(doc: &Document<Chosen>, relay: &Relay) {
    while deliver(doc, relay) != Delivered::Nothing {}
}

fn receive(doc: &Document<Chosen>, bytes: &[u8]) -> Received {
    let packet = Packet::decode(bytes).unwrap();
    block_on(doc.receive(&packet, Here)).unwrap()
}

fn receive_all(doc: &Document<Chosen>, relay: &Relay) {
    for (_, bytes) in relay.borrow().iter() {
        receive(doc, bytes);
    }
}

fn reopen(doc: &Document<Chosen>) -> Document<Chosen> {
    let bytes = doc.checkpoint().unwrap().encode();
    let checkpoint = Checkpoint::decode(&bytes).unwrap();
    let (session, _clock) = session();
    Document::open(Chosen, profile(Schema::builtin()), session, &checkpoint).unwrap()
}

fn written_by_another_app(
    doc: &Document<Chosen>,
    edit: impl FnOnce(&mut dyn Store),
) -> Packet<Chosen> {
    let bytes = doc.checkpoint().unwrap().snapshot().to_vec();
    let mut store = testing::load_store(&bytes).unwrap();
    edit(store.as_mut());
    store.commit();
    let saved = store.save().unwrap();
    let (session, _clock) = session();
    let other = Document::open(Chosen, profile(Schema::builtin()), session, &saved).unwrap();
    other.replica_packet().unwrap()
}

fn caret(doc: &Document<Chosen>, at: usize) {
    doc.edit(EditOptions::maintenance("Put the caret"), |w| {
        w.select(Selection::caret(at))
    })
    .unwrap();
}

fn version(doc: &Document<Chosen>) -> proseframe::store::Version {
    doc.revision().unwrap().as_version().clone()
}

struct Gate(Rc<Cell<Option<Result<(), String>>>>);

impl Future for Gate {
    type Output = Result<(), String>;

    fn poll(self: std::pin::Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        match self.0.take() {
            Some(out) => Poll::Ready(out),
            None => Poll::Pending,
        }
    }
}

#[test]
fn a_receive_and_its_repair_during_a_failed_upload_lose_nothing_and_a_reopened_checkpoint_sends_the_same_batch()
 {
    if !syncs() {
        return;
    }
    let (here, _clock) = handle(&["first", "second"]);
    let relay = Relay::default();
    deliver_all(&here, &relay);
    relay.borrow_mut().clear();
    let fresh = here.fork(session().0).unwrap();
    let peer = written_by_another_app(&here, |store| store.delete(0, 6).unwrap());
    caret(&here, 3);
    type_text(&here, "XX");

    let gate = Rc::new(Cell::new(None));
    let tried = RefCell::new(None);
    let mut upload = pin!(here.deliver(async |out: Outgoing| {
        *tried.borrow_mut() = Some((out.id(), out.bytes().to_vec()));
        Gate(gate.clone()).await
    }));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(upload.as_mut().poll(&mut cx).is_pending());
    let received = block_on(here.receive(&peer, Here)).unwrap();
    assert!(received.repair_refused.is_none());
    assert!(
        texts(&here).contains(&"XX".to_owned()),
        "{:?}",
        texts(&here)
    );
    gate.set(Some(Err("offline".into())));
    assert!(matches!(
        upload.as_mut().poll(&mut cx),
        Poll::Ready(Err(DeliveryError::Upload(_)))
    ));
    let tried = tried.borrow_mut().take().unwrap();

    let reopened = reopen(&here);
    assert_eq!(texts(&reopened), texts(&here));
    let again = RefCell::new(None);
    block_on(reopened.deliver(async |out: Outgoing| {
        *again.borrow_mut() = Some((out.id(), out.bytes().to_vec()));
        put(&relay, &out);
        Ok::<(), ()>(())
    }))
    .unwrap();
    assert_eq!(again.borrow_mut().take(), Some(tried));
    deliver_all(&reopened, &relay);
    assert!(!reopened.unsent());
    assert_eq!(
        relay.borrow().len(),
        2,
        "the repair goes out after the typing"
    );

    receive(&fresh, &peer.encode());
    receive_all(&fresh, &relay);
    let back = Relay::default();
    deliver_all(&fresh, &back);
    receive_all(&reopened, &back);
    assert_eq!(texts(&fresh), texts(&reopened));
}

#[test]
fn the_report_says_whether_both_sides_wrote_since_they_last_agreed() {
    if !syncs() {
        return;
    }
    let (here, _clock) = handle(&["ab"]);
    let peer = here.fork(session().0).unwrap();
    let relay = Relay::default();
    caret(&peer, 3);
    type_text(&peer, "c");
    deliver_all(&peer, &relay);
    let ahead = relay.borrow()[0].1.clone();

    let fast_forward = receive(&here, &ahead);
    let duplicate = receive(&here, &ahead);
    let agreed = version(&here);
    caret(&here, 1);
    type_text(&here, "x");
    caret(&peer, 4);
    type_text(&peer, "d");
    deliver_all(&peer, &relay);
    let crossing = relay.borrow()[1].1.clone();
    let (ours, theirs) = (version(&here), version(&peer));
    let crossed = receive(&here, &crossing);

    assert_eq!(texts(&here), ["xabcd"]);
    assert_eq!(duplicate.applied, 0);
    let facts = [&fast_forward, &duplicate, &crossed].map(|r| r.concurrent);
    if facts == [None; 3] {
        assert!(crossed.sides.is_none() && crossed.base.is_none());
        return;
    }
    assert_eq!(facts, [Some(false), Some(false), Some(true)]);
    assert!(fast_forward.sides.is_none() && duplicate.sides.is_none());
    assert_eq!(crossed.sides, Some((ours, theirs)));
    assert_eq!(crossed.base, Some(agreed));
}

#[test]
fn a_session_that_may_only_read_opens_the_document_read_only_and_takes_in_a_teammates_change() {
    if !syncs() {
        return;
    }
    let (writer, _clock) = handle(&["one"]);
    let reader = writer
        .fork(
            session()
                .0
                .with_access(proseframe::document::Access::ReadOnly),
        )
        .unwrap();
    assert_eq!(
        reader.access().unwrap(),
        proseframe::document::Access::ReadOnly
    );
    caret(&writer, 4);
    type_text(&writer, "!");
    receive(&reader, &writer.replica_packet().unwrap().encode());
    assert_eq!(texts(&reader), ["one!"]);
}

#[test]
fn a_change_that_arrives_before_what_it_builds_on_waits_and_a_checkpoint_keeps_it() {
    if !syncs() {
        return;
    }
    let (here, _clock) = handle(&["ab"]);
    let peer = here.fork(session().0).unwrap();
    let relay = Relay::default();
    caret(&peer, 3);
    type_text(&peer, "c");
    deliver_all(&peer, &relay);
    type_text(&peer, "d");
    deliver_all(&peer, &relay);
    let (first, second) = (relay.borrow()[0].1.clone(), relay.borrow()[1].1.clone());

    let early = receive(&here, &second);
    if early.waiting == 0 {
        assert_eq!(
            texts(&here),
            ["abcd"],
            "a store that hands on whole replicas"
        );
        return;
    }
    assert_eq!(texts(&here), ["ab"]);
    let reopened = reopen(&here);
    receive(&reopened, &first);
    assert_eq!(texts(&reopened), ["abcd"]);
}

fn delivered_payload<B: Replicated>(doc: &Document<B>) -> Vec<u8> {
    let mut payload = None;
    block_on(doc.deliver(async |out: Outgoing| {
        let decoded = Packet::<B>::decode(out.bytes()).unwrap();
        assert_eq!(decoded.payload(), out.payload());
        payload = Some(out.payload().to_vec());
        Ok::<(), ()>(())
    }))
    .unwrap();
    payload.unwrap()
}

#[test]
fn a_packet_of_store_bytes_is_taken_whole_or_not_at_all_and_only_as_its_own_documents() {
    if !syncs() {
        return;
    }
    let (here, _clock) = handle(&["ab"]);
    let peer = here.fork(session().0).unwrap();
    caret(&peer, 3);
    type_text(&peer, "c");
    let payload = delivered_payload(&peer);
    let before = version(&here);
    let refused = |packet: Packet<Chosen>| {
        let answer = block_on(here.receive(&packet, Here));
        assert_eq!(version(&here), before);
        answer.unwrap_err()
    };

    refused(here.packet_of(&payload[..payload.len() - 1]).unwrap());
    let (other, _clock) = handle(&["zz"]);
    assert!(matches!(
        refused(other.packet_of(payload.clone()).unwrap()),
        Error::Model(ModelError::DocumentMismatch { .. })
    ));
    let stranger = other.replica_packet().unwrap();
    refused(here.packet_of(stranger.payload()).unwrap());
    assert_eq!(texts(&here), ["ab"]);

    let taken = block_on(here.receive(&here.packet_of(payload).unwrap(), Here)).unwrap();
    assert!(taken.applied > 0);
    assert_eq!(texts(&here), ["abc"]);
}

#[cfg(feature = "automerge")]
#[test]
fn a_delivered_batchs_store_bytes_are_automerges_own_and_a_fresh_document_reads_them() {
    use proseframe::document::{Automerge, EditOptions, Initial, Opening};

    let text = |doc: &Document<Automerge>| doc.read(|r| r.block_text(0)).unwrap();
    let writer = Document::create(
        Automerge,
        profile(Schema::builtin()),
        session().0,
        Initial::new(),
    )
    .unwrap();
    let write = |words: &str| {
        writer
            .edit(EditOptions::undoable("Write"), |w| {
                w.insert(&w.read().end(), words)
            })
            .unwrap();
    };
    write("Field");
    let first = delivered_payload(&writer);
    write(" notes");
    let second = delivered_payload(&writer);

    let mut native = automerge::AutoCommit::load(&first).unwrap();
    native.load_incremental(&second).unwrap();
    let relayed = Document::open(
        Automerge,
        profile(Schema::builtin()),
        session().0,
        Opening::FromDestination(&native.save()),
    )
    .unwrap();
    assert_eq!(text(&relayed), text(&writer));

    let fresh = Document::open(
        Automerge,
        profile(Schema::builtin()),
        session().0,
        Opening::FromDestination(&first),
    )
    .unwrap();
    block_on(fresh.receive(&fresh.packet_of(second).unwrap(), Here)).unwrap();
    assert_eq!(text(&fresh).as_deref(), Some("Field notes"));
}

#[test]
fn a_background_receive_that_an_edit_overtakes_is_taken_in_again_and_keeps_the_edit() {
    if !syncs() || !testing::skip_unless_detached_merge() {
        return;
    }
    let (here, _clock) = handle(&["ab"]);
    let peer = here.fork(session().0).unwrap();
    let fresh = here.fork(session().0).unwrap();
    let relay = Relay::default();
    caret(&peer, 3);
    type_text(&peer, "c");
    deliver_all(&peer, &relay);
    let packet = Packet::decode(&relay.borrow()[0].1).unwrap();
    let from_peer = relay.borrow_mut().split_off(0);

    let jobs: RefCell<Vec<Box<dyn FnOnce() + Send>>> = RefCell::default();
    let worker = |job: Box<dyn FnOnce() + Send>| jobs.borrow_mut().push(job);
    let mut taking = pin!(here.receive(&packet, Background::new(&worker)));
    let mut cx = Context::from_waker(Waker::noop());
    let mut ran = 0;
    assert!(taking.as_mut().poll(&mut cx).is_pending());
    caret(&here, 1);
    type_text(&here, "x");
    let received = loop {
        let queued: Vec<_> = jobs.borrow_mut().drain(..).collect();
        for job in queued {
            job();
            ran += 1;
        }
        if let Poll::Ready(received) = taking.as_mut().poll(&mut cx) {
            break received.unwrap();
        }
    };
    assert_eq!(ran, 2, "the copy is made again after the edit");
    assert_eq!(received.applied, 1);
    assert_eq!(texts(&here), ["xabc"]);
    deliver_all(&here, &relay);
    for (_, bytes) in &from_peer {
        receive(&fresh, bytes);
    }
    receive_all(&fresh, &relay);
    assert_eq!(texts(&fresh), ["xabc"]);
}

#[derive(Clone, Debug)]
enum Step {
    Type,
    PeerTypes,
    Receive,
    Deliver(Upload),
    Reopen,
}

#[derive(Clone, Copy, Debug)]
enum Upload {
    Taken,
    Refused,
    TakenButLost,
}

fn sync_step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => Just(Step::Type),
        2 => Just(Step::PeerTypes),
        2 => Just(Step::Receive),
        2 => Just(Step::Deliver(Upload::Taken)),
        1 => Just(Step::Deliver(Upload::Refused)),
        1 => Just(Step::Deliver(Upload::TakenButLost)),
        1 => Just(Step::Reopen),
    ]
}

fn interleave(steps: &[Step]) {
    let (mut here, _clock) = handle(&["ab"]);
    let peer = here.fork(session().0).unwrap();
    let fresh = here.fork(session().0).unwrap();
    let (relay, from_peer) = (Relay::default(), Relay::default());
    let mut taken = 0;
    let mut letters = ('e'..='z').cycle();
    for step in steps {
        match step {
            Step::Type => {
                caret(&here, 1);
                type_text(&here, &letters.next().unwrap().to_string());
            }
            Step::PeerTypes => {
                caret(&peer, 1);
                type_text(
                    &peer,
                    &letters.next().unwrap().to_ascii_uppercase().to_string(),
                );
                deliver_all(&peer, &from_peer);
            }
            Step::Receive => {
                let arrived: Vec<Vec<u8>> = from_peer.borrow()[taken..]
                    .iter()
                    .map(|(_, b)| b.clone())
                    .collect();
                taken += arrived.len();
                for bytes in arrived {
                    receive(&here, &bytes);
                }
            }
            Step::Deliver(upload) => {
                let upload = *upload;
                let _ = block_on(here.deliver(async |out: Outgoing| match upload {
                    Upload::Taken => {
                        put(&relay, &out);
                        Ok(())
                    }
                    Upload::Refused => Err("refused"),
                    Upload::TakenButLost => {
                        put(&relay, &out);
                        Err("lost")
                    }
                }));
            }
            Step::Reopen => here = reopen(&here),
        }
    }
    for (_, bytes) in from_peer.borrow()[taken..].iter() {
        receive(&here, bytes);
    }
    deliver_all(&here, &relay);
    receive_all(&fresh, &from_peer);
    receive_all(&fresh, &relay);
    assert_eq!(texts(&fresh), texts(&here));
}

proptest! {
    #![proptest_config(props::config(24))]

    #[test]
    fn after_any_interleaving_a_fresh_replica_fed_only_the_batches_holds_every_change(
        steps in prop::collection::vec(sync_step(), 1..24),
    ) {
        if !syncs() {
            return Ok(());
        }
        interleave(&steps);
    }
}
