use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::ops::Range;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use crate::document::{Backend, BackgroundMerge, Document, Error, Persistent, Replicated, Session};
use crate::engine::Outcome;
use crate::model::{self, ModelError};
use crate::store::{ChangeKind, Delivery, Receipt, Store, StoreError, Version};

/// The id a batch keeps from the moment it is frozen until an upload of
/// it succeeds: a destination that already holds a batch of that id can
/// drop the copy. Each new batch gets a fresh random one, so a reopened
/// older checkpoint never names different bytes with an id already used.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeliveryId(u128);

impl DeliveryId {
    fn fresh() -> DeliveryId {
        DeliveryId(uuid::Uuid::new_v4().as_u128())
    }

    /// The id as a number.
    pub fn as_u128(self) -> u128 {
        self.0
    }
}

impl fmt::Display for DeliveryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        uuid::Uuid::from_u128(self.0).hyphenated().fmt(f)
    }
}

impl fmt::Debug for DeliveryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeliveryId({self})")
    }
}

/// Changes of one document on their way between replicas: what a batch's
/// bytes decode to ([`Outgoing::bytes`], [`Packet::decode`]), a whole
/// replica ([`Document::replica_packet`]), or a store's own bytes from a
/// transport that keeps those ([`Document::packet_of`]). It names the
/// document and the profile's format, so [`Document::receive`] refuses
/// another document's. It can cross threads.
pub struct Packet<B> {
    document: String,
    format: String,
    payload: Arc<[u8]>,
    backend: PhantomData<fn() -> B>,
}

impl<B> Clone for Packet<B> {
    fn clone(&self) -> Self {
        Packet {
            document: self.document.clone(),
            format: self.format.clone(),
            payload: self.payload.clone(),
            backend: PhantomData,
        }
    }
}

impl<B> fmt::Debug for Packet<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Packet")
            .field("document", &self.document)
            .field("format", &self.format)
            .field("bytes", &self.payload.len())
            .finish()
    }
}

const PACKET_MAGIC: &[u8; 5] = b"PFPK\x01";
const CHECKPOINT_MAGIC: &[u8; 5] = b"PFCP\x01";

impl<B> Packet<B> {
    fn new(document: &model::DocumentId, format: &str, payload: Vec<u8>) -> Packet<B> {
        Packet {
            document: document.as_str().to_owned(),
            format: format.to_owned(),
            payload: payload.into(),
            backend: PhantomData,
        }
    }

    /// The packet as bytes, for a transport.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer(PACKET_MAGIC.to_vec());
        out.bytes(self.document.as_bytes());
        out.bytes(self.format.as_bytes());
        out.bytes(&self.payload);
        out.0
    }

    /// The packet `bytes` hold ([`Self::encode`], [`Outgoing::bytes`]).
    ///
    /// # Errors
    ///
    /// The store's `InvalidData`, as [`Error::Model`], for bytes that are
    /// not a whole packet.
    pub fn decode(bytes: &[u8]) -> Result<Packet<B>, Error> {
        let mut read = Reader::after(bytes, PACKET_MAGIC, "a packet")?;
        let document = read.text()?;
        let format = read.text()?;
        let payload = read.bytes()?.into();
        read.end()?;
        Ok(Packet {
            document,
            format,
            payload,
            backend: PhantomData,
        })
    }

    /// The id of the document whose changes it holds.
    pub fn document(&self) -> model::DocumentId {
        model::DocumentId::from_string(self.document.clone())
    }

    /// The format the profile of the replica that made it names.
    pub fn format(&self) -> &str {
        &self.format
    }

    /// The store's own bytes inside it, as the store hands its changes on
    /// (Automerge's change or document chunks, a Yrs update): what a
    /// transport that keeps the store's bytes, not packets, stores.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// The oldest batch not yet confirmed, lent to an upload
/// ([`Document::deliver`]).
#[derive(Clone)]
pub struct Outgoing {
    id: DeliveryId,
    bytes: Arc<[u8]>,
    payload: Range<usize>,
}

impl Outgoing {
    /// The batch's id, the same on every attempt.
    pub fn id(&self) -> DeliveryId {
        self.id
    }

    /// The batch's bytes, the same on every attempt: an encoded
    /// [`Packet`].
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The store's own bytes inside the batch, the same on every attempt:
    /// [`Packet::payload`] of the packet [`Self::bytes`] holds. A
    /// replica takes them back in through [`Document::packet_of`].
    pub fn payload(&self) -> &[u8] {
        &self.bytes[self.payload.clone()]
    }
}

impl fmt::Debug for Outgoing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Outgoing")
            .field("id", &self.id)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// What a [`Document::deliver`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Delivered {
    /// Nothing was waiting to go out.
    Nothing,
    /// The upload took this batch, and the document let it go.
    Sent(DeliveryId),
}

/// Why a [`Document::deliver`] confirmed nothing. The batch stays, with its
/// id and bytes, for the next call.
#[derive(Debug)]
#[non_exhaustive]
pub enum DeliveryError<E> {
    /// The upload answered this error.
    Upload(E),
    /// The document could not lend a batch: [`Error::Busy`] while another
    /// delivery holds one, or the store's error freezing one.
    Document(Error),
}

impl<E: fmt::Display> fmt::Display for DeliveryError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeliveryError::Upload(e) => write!(f, "the upload failed: {e}"),
            DeliveryError::Document(e) => e.fmt(f),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for DeliveryError<E> {}

/// What a [`Document::receive`] took in. The counts are in the store's
/// units ([`Receipt`]); the facts about concurrency are measured before
/// any repair the receive wrote.
#[derive(Debug)]
#[non_exhaustive]
pub struct Received {
    /// How many of the packet's units changed this replica.
    pub applied: usize,
    /// How many it already held.
    pub already_held: usize,
    /// How many wait for what they build on. They are kept with the
    /// document ([`Document::checkpoint`]) until it arrives.
    pub waiting: usize,
    /// Whether both sides wrote since they last agreed ([`Receipt::concurrent`]);
    /// `None` from a store that cannot say (Yrs).
    pub concurrent: Option<bool>,
    /// The two sides, when they were concurrent ([`Receipt::sides`]).
    pub sides: Option<(Version, Version)>,
    /// What the applied units built on from outside the packet
    /// ([`Receipt::base`]).
    pub base: Option<Version>,
    /// The repair the store refused after the packet was taken in. The
    /// packet stays taken; the next receive or edit writes the repair.
    pub repair_refused: Option<ModelError>,
}

impl Received {
    fn of(receipt: Receipt, outcome: Result<Outcome, ModelError>) -> Received {
        Received {
            applied: receipt.applied,
            already_held: receipt.already_held,
            waiting: receipt.waiting,
            concurrent: receipt.concurrent,
            sides: receipt.sides,
            base: receipt.base,
            repair_refused: outcome.err(),
        }
    }
}

/// A saved document with what its outgoing queue still holds: its store's
/// own snapshot, the batches no upload has confirmed with their ids, where
/// the queue stands, and what arrived that still waits for what it builds
/// on. Caret, Undo and the view are not in it. It can cross threads.
pub struct Checkpoint<B> {
    format: String,
    snapshot: Vec<u8>,
    baseline: Option<Vec<u8>>,
    written: bool,
    batches: Vec<Batch>,
    waiting: Vec<Arc<[u8]>>,
    backend: PhantomData<fn() -> B>,
}

impl<B> fmt::Debug for Checkpoint<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Checkpoint")
            .field("format", &self.format)
            .field("snapshot", &self.snapshot.len())
            .field("batches", &self.batches.len())
            .field("waiting", &self.waiting.len())
            .finish()
    }
}

impl<B> Checkpoint<B> {
    /// The checkpoint as bytes, to write somewhere durable.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer(CHECKPOINT_MAGIC.to_vec());
        out.bytes(self.format.as_bytes());
        out.bytes(&self.snapshot);
        match &self.baseline {
            Some(baseline) => {
                out.0.push(1);
                out.bytes(baseline);
            }
            None => out.0.push(0),
        }
        out.0.push(u8::from(self.written));
        out.count(self.batches.len());
        for batch in &self.batches {
            out.0.extend_from_slice(&batch.id.0.to_le_bytes());
            out.bytes(&batch.bytes);
        }
        out.count(self.waiting.len());
        for bytes in &self.waiting {
            out.bytes(bytes);
        }
        out.0
    }

    /// The checkpoint `bytes` hold ([`Self::encode`]).
    ///
    /// # Errors
    ///
    /// The store's `InvalidData`, as [`Error::Model`], for bytes that are
    /// not a whole checkpoint.
    pub fn decode(bytes: &[u8]) -> Result<Checkpoint<B>, Error> {
        let mut read = Reader::after(bytes, CHECKPOINT_MAGIC, "a checkpoint")?;
        let format = read.text()?;
        let snapshot = read.bytes()?.to_vec();
        let baseline = match read.byte()? {
            0 => None,
            1 => Some(read.bytes()?.to_vec()),
            _ => return Err(unreadable("a checkpoint")),
        };
        let written = match read.byte()? {
            0 => false,
            1 => true,
            _ => return Err(unreadable("a checkpoint")),
        };
        let mut batches = Vec::new();
        for _ in 0..read.count()? {
            let id = DeliveryId(u128::from_le_bytes(read.fixed::<16>()?));
            batches.push(Batch::new(id, read.bytes()?.into())?);
        }
        let mut waiting = Vec::new();
        for _ in 0..read.count()? {
            waiting.push(read.bytes()?.into());
        }
        read.end()?;
        Ok(Checkpoint {
            format,
            snapshot,
            baseline,
            written,
            batches,
            waiting,
            backend: PhantomData,
        })
    }

    /// The format the profile it was saved under names.
    pub fn format(&self) -> &str {
        &self.format
    }

    /// The store's own snapshot inside it, as [`crate::adapter::store::PersistentStore::save`]
    /// wrote it.
    pub fn snapshot(&self) -> &[u8] {
        &self.snapshot
    }

    /// How many batches it holds that no upload has confirmed.
    pub fn unconfirmed(&self) -> usize {
        self.batches.len()
    }
}

/// What [`Document::open`] opens: a [`Checkpoint`], a store's own saved
/// bytes with where they came from, or a store already in memory.
#[non_exhaustive]
pub enum Opening<'a, B> {
    /// Bytes saved on this device that may hold changes no destination
    /// has: the first delivery hands on the whole document. What a slice
    /// of bytes opens as.
    Saved(&'a [u8]),
    /// Bytes loaded from the destination itself: what they hold is handed
    /// on already, and only what opening repairs goes out.
    FromDestination(&'a [u8]),
    /// A checkpoint: its unconfirmed batches go out again under their ids,
    /// and what still waited waits again.
    Checkpoint(&'a Checkpoint<B>),
    /// A store already holding a document, taken as it is: nothing is
    /// saved or loaded. It must be the kind of store the backend makes. As
    /// for [`Self::Saved`], the first delivery hands on the whole
    /// document. An Automerge document opens this way from its
    /// `AutoCommit` (`Opening::from(doc)`).
    InMemory(Box<dyn Store>),
}

impl<B> fmt::Debug for Opening<'_, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Opening::Saved(bytes) => f.debug_tuple("Saved").field(&bytes.len()).finish(),
            Opening::FromDestination(bytes) => f
                .debug_tuple("FromDestination")
                .field(&bytes.len())
                .finish(),
            Opening::Checkpoint(checkpoint) => {
                f.debug_tuple("Checkpoint").field(checkpoint).finish()
            }
            Opening::InMemory(_) => f.debug_tuple("InMemory").finish_non_exhaustive(),
        }
    }
}

#[cfg(feature = "automerge")]
#[cfg_attr(docsrs, doc(cfg(feature = "automerge")))]
impl From<automerge::AutoCommit> for Opening<'_, crate::document::Automerge> {
    fn from(doc: automerge::AutoCommit) -> Self {
        Opening::InMemory(Box::new(
            crate::store::automerge::AutomergeStore::from_autocommit(doc),
        ))
    }
}

impl<'a, B> From<&'a [u8]> for Opening<'a, B> {
    fn from(bytes: &'a [u8]) -> Self {
        Opening::Saved(bytes)
    }
}

impl<'a, B> From<&'a Vec<u8>> for Opening<'a, B> {
    fn from(bytes: &'a Vec<u8>) -> Self {
        Opening::Saved(bytes)
    }
}

impl<'a, B> From<&'a Checkpoint<B>> for Opening<'a, B> {
    fn from(checkpoint: &'a Checkpoint<B>) -> Self {
        Opening::Checkpoint(checkpoint)
    }
}

/// Take a packet in on the owner's thread, during the call's first poll.
#[derive(Clone, Copy, Debug, Default)]
pub struct Here;

/// Take a packet in on a private copy of the store, on a worker: only
/// copying the store and putting it back run on the owner's thread. When
/// the document changed while the worker ran, the copy is made again and
/// the packet taken in again, between the owner's other work, so fast
/// typing can hold it back until a pause.
#[derive(Clone, Copy, Debug)]
pub struct Background<W> {
    worker: W,
}

impl<W: Worker> Background<W> {
    /// Run the slow part on `worker`.
    pub fn new(worker: W) -> Background<W> {
        Background { worker }
    }
}

/// Where a [`Background`] receive runs its job: a thread pool, a spawned
/// thread, a runtime's blocking pool. A closure that takes the job is one.
pub trait Worker {
    /// Run `job`, on any thread. Dropping it unrun fails the receive.
    fn run(&self, job: Box<dyn FnOnce() + Send>);
}

impl<F: Fn(Box<dyn FnOnce() + Send>)> Worker for F {
    fn run(&self, job: Box<dyn FnOnce() + Send>) {
        self(job);
    }
}

mod sealed {
    pub trait Sealed {}
}

impl sealed::Sealed for Here {}
impl<W> sealed::Sealed for Background<W> {}

/// Where [`Document::receive`] takes a packet in: [`Here`] or
/// [`Background`].
pub trait Merging<B: Replicated>: sealed::Sealed {
    #[doc(hidden)]
    fn take_in<'a>(
        self,
        doc: &'a Document<B>,
        packet: &'a Packet<B>,
    ) -> impl Future<Output = Result<Received, Error>> + 'a
    where
        Self: 'a;
}

impl<B: Replicated> Merging<B> for Here {
    fn take_in<'a>(
        self,
        doc: &'a Document<B>,
        packet: &'a Packet<B>,
    ) -> impl Future<Output = Result<Received, Error>> + 'a
    where
        Self: 'a,
    {
        std::future::ready(doc.receive_here(packet))
    }
}

impl<B: BackgroundMerge, W: Worker> Merging<B> for Background<W> {
    fn take_in<'a>(
        self,
        doc: &'a Document<B>,
        packet: &'a Packet<B>,
    ) -> impl Future<Output = Result<Received, Error>> + 'a
    where
        Self: 'a,
    {
        doc.receive_background(packet, self.worker)
    }
}

#[derive(Clone)]
pub(super) struct Batch {
    id: DeliveryId,
    bytes: Arc<[u8]>,
    payload: Range<usize>,
}

impl Batch {
    fn new(id: DeliveryId, bytes: Arc<[u8]>) -> Result<Batch, Error> {
        let mut read = Reader::after(&bytes, PACKET_MAGIC, "a packet")?;
        read.text()?;
        read.text()?;
        let len = read.bytes()?.len();
        read.end()?;
        let payload = bytes.len() - len..bytes.len();
        Ok(Batch { id, bytes, payload })
    }
}

#[derive(Default)]
pub(super) struct Queue {
    batches: VecDeque<Batch>,
    baseline: Option<Version>,
    waiting: Vec<Arc<[u8]>>,
    leased: Option<DeliveryId>,
}

pub(super) struct State {
    queue: RefCell<Queue>,
    written: Cell<bool>,
    importing: Cell<bool>,
}

impl State {
    pub(super) fn fresh() -> State {
        State::new(Queue::default(), true)
    }

    fn new(queue: Queue, written: bool) -> State {
        State {
            queue: RefCell::new(queue),
            written: Cell::new(written),
            importing: Cell::new(false),
        }
    }

    pub(super) fn note_local_write(&self) {
        if !self.importing.get() {
            self.written.set(true);
        }
    }
}

struct Flag<'a>(&'a Cell<bool>);

impl<'a> Flag<'a> {
    fn raise(cell: &'a Cell<bool>) -> Flag<'a> {
        cell.set(true);
        Flag(cell)
    }
}

impl Drop for Flag<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

struct Lease<'a>(&'a RefCell<Queue>);

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        self.0.borrow_mut().leased = None;
    }
}

fn unreadable(what: &str) -> Error {
    Error::Model(ModelError::Store(StoreError::InvalidData(format!(
        "bytes that are not {what} Proseframe wrote"
    ))))
}

impl<B: Backend> Document<B> {
    pub(super) fn opening_queue(
        doc: &mut model::Document,
        loaded: &Version,
        from: QueueStart,
    ) -> State {
        let delivery = doc.store().capabilities().delivery;
        let repaired = doc.version() != *loaded;
        let baseline = |at: Option<&[u8]>| {
            at.map(Version::from_bytes)
                .filter(|_| delivery == Delivery::Changes)
        };
        match from {
            QueueStart::Saved => State::new(Queue::default(), true),
            QueueStart::FromDestination => State::new(
                Queue {
                    baseline: baseline(Some(loaded.as_bytes())),
                    ..Queue::default()
                },
                repaired,
            ),
            QueueStart::Checkpoint {
                baseline: at,
                written,
                batches,
                waiting,
            } => {
                doc.hand_on_through_the_queue();
                State::new(
                    Queue {
                        batches: batches.into(),
                        baseline: baseline(at.as_deref()),
                        waiting,
                        leased: None,
                    },
                    written || repaired,
                )
            }
        }
    }

    fn freeze(&self, doc: &mut model::Document, before_import: bool) -> Result<(), Error> {
        doc.hand_on_through_the_queue();
        let sync = &self.shared.sync;
        let mut queue = sync.queue.borrow_mut();
        let store = doc.store_mut();
        let payload = match store.capabilities().delivery {
            Delivery::Changes => {
                if !before_import && !queue.batches.is_empty() {
                    return Ok(());
                }
                let persistent = store.persistent()?;
                let payload = match &queue.baseline {
                    Some(baseline) => persistent.save_since(baseline)?,
                    None => persistent.save()?,
                };
                queue.baseline = Some(store.version());
                payload
            }
            Delivery::Snapshots => {
                if before_import || !queue.batches.is_empty() || !sync.written.get() {
                    return Ok(());
                }
                store.persistent()?.save()?
            }
            _ => return Ok(()),
        };
        sync.written.set(false);
        if !payload.is_empty() {
            let id = DeliveryId::fresh();
            let packet = Packet::<B>::new(&doc.id(), self.shared.profile.format(), payload);
            queue
                .batches
                .push_back(Batch::new(id, packet.encode().into())?);
        }
        Ok(())
    }

    fn check(&self, doc: &model::Document, packet: &Packet<B>) -> Result<(), Error> {
        if packet.document != doc.id().as_str() {
            return Err(Error::Model(ModelError::DocumentMismatch {
                expected: doc.id().to_string(),
                actual: packet.document.clone(),
            }));
        }
        let format = self.shared.profile.format();
        if packet.format != format {
            return Err(Error::Model(ModelError::Store(StoreError::Mismatch(
                format!(
                    "a packet of the format {:?} for a document of the format {format:?}",
                    packet.format
                ),
            ))));
        }
        Ok(())
    }

    fn settle(
        &self,
        doc: &mut model::Document,
        payload: &Arc<[u8]>,
        taken: Option<Receipt>,
        outcome: Result<Outcome, ModelError>,
    ) -> Result<Received, Error> {
        let (receipt, outcome) = match (taken, outcome) {
            (Some(receipt), outcome) => (receipt, outcome),
            (None, Err(e)) => return Err(Error::Model(e)),
            (None, Ok(_)) => {
                return Err(Error::Model(ModelError::Invariant(
                    "a receive that took nothing in and answered no error".into(),
                )));
            }
        };
        let sync = &self.shared.sync;
        let frontier = doc.merged_version();
        let now = doc.version();
        if frontier.as_ref() != Some(&now) {
            sync.written.set(true);
        }
        let store = doc.store_mut();
        let mut queue = sync.queue.borrow_mut();
        if store.capabilities().delivery == Delivery::Changes && frontier.is_some() {
            queue.baseline = frontier;
        }
        if !store.waiting() {
            queue.waiting.clear();
        } else if receipt.waiting > 0 && !queue.waiting.contains(payload) {
            queue.waiting.push(payload.clone());
        }
        Ok(Received::of(receipt, outcome))
    }

    fn receive_here(&self, packet: &Packet<B>) -> Result<Received, Error> {
        let _importing = Flag::raise(&self.shared.sync.importing);
        self.run(ChangeKind::Repair, None, |editor| {
            self.check(&editor.doc, packet)?;
            self.freeze(&mut editor.doc, true)?;
            let payload = &packet.payload;
            let (taken, outcome) =
                editor.take_in(|doc| doc.take_in(|store| store.replicated()?.receive(payload)));
            self.settle(&mut editor.doc, payload, taken, outcome)
        })?
    }

    async fn receive_background<W: Worker>(
        &self,
        packet: &Packet<B>,
        worker: W,
    ) -> Result<Received, Error> {
        loop {
            let copy = {
                if self.shared.publishing.get() {
                    return Err(Error::Busy);
                }
                let mut editor = self
                    .shared
                    .editor
                    .try_borrow_mut()
                    .map_err(|_| Error::Busy)?;
                self.check(&editor.doc, packet)?;
                self.freeze(&mut editor.doc, true)?;
                editor.doc.detach_copy()?
            };
            let payload = packet.payload.clone();
            let (copy, receipt) = on_worker(&worker, move || {
                let mut copy = copy;
                let receipt = copy.receive(&payload);
                (copy, receipt)
            })
            .await?;
            let receipt = receipt?;
            let _importing = Flag::raise(&self.shared.sync.importing);
            let attached = self.run(ChangeKind::Repair, None, |editor| {
                if editor.doc.version() != copy.base() {
                    return Ok(None);
                }
                let payload = &packet.payload;
                let (taken, outcome) = editor.take_in(|doc| {
                    doc.take_in(|store| store.background_merge()?.attach(copy).map(|()| receipt))
                });
                self.settle(&mut editor.doc, payload, taken, outcome)
                    .map(Some)
            })??;
            if let Some(received) = attached {
                return Ok(received);
            }
            YieldNow(false).await;
        }
    }
}

impl<B: Replicated> Document<B> {
    /// Take in a packet another replica of this document made: a batch it
    /// delivered ([`Packet::decode`] of [`Outgoing::bytes`]) or a whole
    /// replica ([`Self::replica_packet`]), [`Here`] or on a worker
    /// ([`Background`]). Changes of this replica's own not yet handed on
    /// are frozen into a batch first, so taking the packet in never
    /// loses them; a repair the merge needs is written after it, as a
    /// change of this replica's own that goes out in a later batch. The
    /// selection and any composition follow the text they were on, and
    /// observers are told what changed. The packet is only borrowed: on an
    /// error it is still there to try again.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running; for a packet of
    /// another document or format, a mismatch; for bytes the store cannot
    /// read in full, its `InvalidData`. On an error nothing was taken in.
    pub async fn receive(
        &self,
        packet: &Packet<B>,
        on: impl Merging<B>,
    ) -> Result<Received, Error> {
        on.take_in(self, packet).await
    }

    /// Hand on the oldest batch no upload has confirmed: `send` gets it,
    /// and when `send` succeeds the document lets exactly that batch go.
    /// When no batch is waiting, the changes this replica made since the
    /// last one are frozen into a new one first. Nothing is borrowed while
    /// `send` runs, so editing and receiving go on; what they write goes in
    /// later batches. An error from `send`, or dropping the call before it
    /// ends, keeps the batch, with the same id and bytes, for the next
    /// call. One call holds a batch at a time.
    ///
    /// # Errors
    ///
    /// [`DeliveryError::Upload`] with `send`'s error;
    /// [`DeliveryError::Document`] with [`Error::Busy`] while another call
    /// holds a batch or the document is busy, or the store's error.
    pub async fn deliver<E>(
        &self,
        send: impl AsyncFnOnce(Outgoing) -> Result<(), E>,
    ) -> Result<Delivered, DeliveryError<E>> {
        let outgoing = self.lease().map_err(DeliveryError::Document)?;
        let Some(outgoing) = outgoing else {
            return Ok(Delivered::Nothing);
        };
        let lease = Lease(&self.shared.sync.queue);
        let id = outgoing.id;
        send(outgoing).await.map_err(DeliveryError::Upload)?;
        drop(lease);
        self.shared
            .sync
            .queue
            .borrow_mut()
            .batches
            .retain(|batch| batch.id != id);
        Ok(Delivered::Sent(id))
    }

    fn lease(&self) -> Result<Option<Outgoing>, Error> {
        let sync = &self.shared.sync;
        if sync.queue.borrow().leased.is_some() {
            return Err(Error::Busy);
        }
        if sync.queue.borrow().batches.is_empty() {
            let mut editor = self
                .shared
                .editor
                .try_borrow_mut()
                .map_err(|_| Error::Busy)?;
            self.freeze(&mut editor.doc, false)?;
        }
        let mut queue = sync.queue.borrow_mut();
        let Some(batch) = queue.batches.front() else {
            return Ok(None);
        };
        let outgoing = Outgoing {
            id: batch.id,
            bytes: batch.bytes.clone(),
            payload: batch.payload.clone(),
        };
        queue.leased = Some(batch.id);
        Ok(Some(outgoing))
    }

    /// True while something this replica wrote has not been confirmed
    /// handed on: a batch waits, or a change was made since the last one
    /// was frozen.
    pub fn unsent(&self) -> bool {
        let sync = &self.shared.sync;
        sync.written.get() || !sync.queue.borrow().batches.is_empty()
    }

    /// How many batches wait for an upload to confirm them.
    #[cfg(feature = "internals")]
    pub fn unconfirmed(&self) -> usize {
        self.shared.sync.queue.borrow().batches.len()
    }

    /// The whole replica as a packet, for a replica that may lack any of
    /// it: one just joining, or one this replica's batches did not reach.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running; the store's error.
    pub fn replica_packet(&self) -> Result<Packet<B>, Error> {
        let mut editor = self
            .shared
            .editor
            .try_borrow_mut()
            .map_err(|_| Error::Busy)?;
        let payload = editor.doc.save()?;
        Ok(Packet::new(
            &editor.doc.id(),
            self.shared.profile.format(),
            payload,
        ))
    }

    /// A packet of this document holding `bytes`, a store's own bytes as
    /// [`Packet::payload`] gives them: for a transport that keeps the
    /// store's bytes rather than packets (a relay of Automerge's changes,
    /// a store saved beside the document). It names this document and
    /// this profile's format, as a packet a replica of it delivered does.
    /// [`Self::receive`] holds it to the same rules as a decoded packet:
    /// the store reads the bytes whole before it takes any, and refuses
    /// them, taking nothing, when any part is not its own or not whole,
    /// or when they are a whole replica of another document.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running.
    pub fn packet_of(&self, bytes: impl Into<Arc<[u8]>>) -> Result<Packet<B>, Error> {
        let editor = self.shared.editor.try_borrow().map_err(|_| Error::Busy)?;
        Ok(Packet {
            document: editor.doc.id().as_str().to_owned(),
            format: self.shared.profile.format().to_owned(),
            payload: bytes.into(),
            backend: PhantomData,
        })
    }

    /// A new replica of this document with its own store actor, empty Undo
    /// and its own outgoing queue, edited by `session`'s author. It holds
    /// everything this replica holds; its queue hands on only what it
    /// writes from now on.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running; the store's error.
    pub fn fork(&self, session: Session) -> Result<Document<B>, Error>
    where
        B: Clone,
    {
        let mut editor = self
            .shared
            .editor
            .try_borrow_mut()
            .map_err(|_| Error::Busy)?;
        let mut doc = editor.doc.fork()?;
        drop(editor);
        super::session::give_store(doc.store_mut(), &session);
        let baseline =
            (doc.store().capabilities().delivery == Delivery::Changes).then(|| doc.version());
        let now = session.sample();
        let queue = Queue {
            baseline,
            ..Queue::default()
        };
        Document::wrap(
            self.shared.backend.clone(),
            self.shared.profile.clone(),
            session,
            doc,
            now,
            State::new(queue, false),
        )
    }
}

impl<B: Persistent> Document<B> {
    /// The document as it stands, with what its queue holds: a
    /// [`Checkpoint`] to write somewhere durable and open again with
    /// [`Document::open`]. Write it after a quiet moment; a crash loses
    /// only what was written after the last one kept.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running; the store's error.
    pub fn checkpoint(&self) -> Result<Checkpoint<B>, Error> {
        let mut editor = self
            .shared
            .editor
            .try_borrow_mut()
            .map_err(|_| Error::Busy)?;
        editor.doc.hand_on_through_the_queue();
        let snapshot = editor.doc.save()?;
        drop(editor);
        let sync = &self.shared.sync;
        let queue = sync.queue.borrow();
        Ok(Checkpoint {
            format: self.shared.profile.format().to_owned(),
            snapshot,
            baseline: queue.baseline.as_ref().map(|v| v.as_bytes().to_vec()),
            written: sync.written.get(),
            batches: queue.batches.iter().cloned().collect(),
            waiting: queue.waiting.clone(),
            backend: PhantomData,
        })
    }
}

pub(super) enum QueueStart {
    Saved,
    FromDestination,
    Checkpoint {
        baseline: Option<Vec<u8>>,
        written: bool,
        batches: Vec<Batch>,
        waiting: Vec<Arc<[u8]>>,
    },
}

pub(super) fn load<B: Persistent>(
    backend: &B,
    format: &str,
    opening: Opening<'_, B>,
) -> Result<(Box<dyn Store>, QueueStart), Error> {
    match opening {
        Opening::Saved(bytes) => Ok((backend.load_store(bytes)?, QueueStart::Saved)),
        Opening::FromDestination(bytes) => {
            Ok((backend.load_store(bytes)?, QueueStart::FromDestination))
        }
        Opening::InMemory(store) => {
            let made = backend.create_store()?;
            let kept: &dyn std::any::Any = store.as_ref();
            let wanted: &dyn std::any::Any = made.as_ref();
            if kept.type_id() != wanted.type_id() {
                return Err(StoreError::Mismatch(
                    "a store opened in memory of another kind than its backend makes".into(),
                )
                .into());
            }
            Ok((store, QueueStart::Saved))
        }
        Opening::Checkpoint(checkpoint) => {
            if checkpoint.format != format {
                return Err(Error::Model(ModelError::Store(StoreError::Mismatch(
                    format!(
                        "a checkpoint of the format {:?} opened under the format {format:?}",
                        checkpoint.format
                    ),
                ))));
            }
            let mut store = backend.load_store(&checkpoint.snapshot)?;
            for waiting in &checkpoint.waiting {
                store.replicated()?.receive(waiting)?;
            }
            Ok((
                store,
                QueueStart::Checkpoint {
                    baseline: checkpoint.baseline.clone(),
                    written: checkpoint.written,
                    batches: checkpoint.batches.clone(),
                    waiting: checkpoint.waiting.clone(),
                },
            ))
        }
    }
}

struct Slot<T> {
    value: Option<T>,
    gone: bool,
    waker: Option<Waker>,
}

struct Sender<T>(Arc<Mutex<Slot<T>>>);

impl<T> Sender<T> {
    fn send(self, value: T) {
        let waker = {
            let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
            slot.value = Some(value);
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let waker = {
            let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
            slot.gone = true;
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

struct Answer<T>(Arc<Mutex<Slot<T>>>);

impl<T> Future for Answer<T> {
    type Output = Result<T, Error>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(value) = slot.value.take() {
            return Poll::Ready(Ok(value));
        }
        if slot.gone {
            return Poll::Ready(Err(Error::Model(ModelError::Invariant(
                "the worker dropped the merge without running it".into(),
            ))));
        }
        slot.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

fn on_worker<T: Send + 'static>(
    worker: &impl Worker,
    job: impl FnOnce() -> T + Send + 'static,
) -> Answer<T> {
    let slot = Arc::new(Mutex::new(Slot {
        value: None,
        gone: false,
        waker: None,
    }));
    let sender = Sender(slot.clone());
    worker.run(Box::new(move || sender.send(job())));
    Answer(slot)
}

struct YieldNow(bool);

impl Future for YieldNow {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            return Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

struct Writer(Vec<u8>);

impl Writer {
    fn count(&mut self, n: usize) {
        self.0.extend_from_slice(&(n as u64).to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.count(bytes.len());
        self.0.extend_from_slice(bytes);
    }
}

struct Reader<'a> {
    rest: &'a [u8],
    what: &'static str,
}

impl<'a> Reader<'a> {
    fn after(bytes: &'a [u8], magic: &[u8], what: &'static str) -> Result<Reader<'a>, Error> {
        let rest = bytes.strip_prefix(magic).ok_or_else(|| unreadable(what))?;
        Ok(Reader { rest, what })
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        if self.rest.len() < N {
            return Err(unreadable(self.what));
        }
        let (head, rest) = self.rest.split_at(N);
        self.rest = rest;
        Ok(head.try_into().expect("N bytes"))
    }

    fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.fixed::<1>()?[0])
    }

    fn count(&mut self) -> Result<usize, Error> {
        usize::try_from(u64::from_le_bytes(self.fixed::<8>()?)).map_err(|_| unreadable(self.what))
    }

    fn bytes(&mut self) -> Result<&'a [u8], Error> {
        let n = self.count()?;
        if self.rest.len() < n {
            return Err(unreadable(self.what));
        }
        let (head, rest) = self.rest.split_at(n);
        self.rest = rest;
        Ok(head)
    }

    fn text(&mut self) -> Result<String, Error> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| unreadable(self.what))
    }

    fn end(&self) -> Result<(), Error> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(unreadable(self.what))
        }
    }
}
