use crate::support::schema_with_annotations;
use automerge::ActorId;
use proseframe::adapter::store::{BackgroundMergeStore, PersistentStore, ReplicatedStore};
use proseframe::adapter::store::{ChangeContext, Expand, MarkSet, PatchAction, Segment, Store};
use proseframe::model::{Annotation, Document, ModelError, Payload, Range, Schema};
use proseframe::store::automerge::{AutomergeStore, ChangeRecord};
use proseframe::store::testing::{layout, paragraph};
use proseframe::store::{Scalar, Version};

fn schema() -> Schema {
    schema_with_annotations(&["note"])
}

fn words(doc: &Document) -> String {
    doc.text().replace('\u{fffc}', "")
}

#[test]
fn the_changes_since_a_version_are_what_a_replica_lacks() {
    let mut here = Document::with_schema(schema());
    here.insert(1, "The bus was late.").unwrap();
    let mut there = here.fork().unwrap();
    let shared = here.version();

    assert!(here.save_since(&shared).unwrap().is_empty());

    here.insert(here.len(), " Again.").unwrap();
    let bytes = here.save_since(&shared).unwrap();
    assert!(!bytes.is_empty());
    there.merge_saved(&bytes).unwrap();
    assert_eq!(words(&there), "The bus was late. Again.");
    assert_eq!(there.version(), here.version());

    let before = there.version();
    there.merge_saved(&bytes).unwrap();
    assert_eq!(there.version(), before);
    there.merge_saved(&[]).unwrap();
    assert_eq!(there.version(), before);
}

#[test]
fn saved_changes_reach_the_caches_the_change_records_and_the_stamp() {
    let mut here = Document::with_schema(schema());
    here.insert(1, "Ana asked about the rent.").unwrap();
    let mut there = here.fork().unwrap();
    let shared = here.version();
    let id = here
        .annotate(
            Range::new(1, 4),
            &Annotation::new("note", Payload::new().with("by", "ana")),
        )
        .unwrap();
    let mark = there.change_mark();
    let stamp = there.stamp();
    there
        .merge_saved(&here.save_since(&shared).unwrap())
        .unwrap();
    assert_ne!(there.stamp(), stamp);

    let annotated = there.annotations();
    assert_eq!(annotated.len(), 1);
    assert_eq!(annotated[0].id, id);
    assert_eq!(annotated[0].range, Some(Range::new(1, 4)));
    assert_eq!(annotated[0].payload().str("by"), Some("ana"));
    let named: Vec<String> = there
        .changes_since(mark)
        .unwrap()
        .iter()
        .flat_map(|change| change.objects.named().to_vec())
        .collect();
    assert!(named.contains(&id.stored_name()), "{named:?}");
}

#[test]
fn a_whole_save_merges_too_and_undo_keeps_to_this_replicas_edits() {
    let mut here = Document::with_schema(schema());
    here.insert(1, "Morning.").unwrap();
    let mut there = here.fork().unwrap();
    there.insert(there.len(), " Coffee.").unwrap();
    here.insert(1, "Monday. ").unwrap();
    there.merge_saved(&here.save().unwrap()).unwrap();
    assert_eq!(words(&there), "Monday. Morning. Coffee.");
    assert!(there.undo().unwrap());
    assert_eq!(words(&there), "Monday. Morning.");
}

#[test]
fn changes_handed_on_carry_their_record() {
    let mut store = AutomergeStore::new();
    store.set_commit_context(Some(&ChangeContext {
        reason: Some("write the plan".into()),
        time_ms: Some(1_762_732_800_000),
        ..ChangeContext::default()
    }));
    let mut here = Document::with_store(Box::new(store), schema()).unwrap();
    let mut there = here.fork().unwrap();
    let shared = here.version();
    here.insert(1, "Pack, then drive north.").unwrap();
    there
        .merge_saved(&here.save_since(&shared).unwrap())
        .unwrap();

    let mut received = automerge::AutoCommit::load(&there.save().unwrap()).unwrap();
    let stamped: Vec<(Option<String>, i64)> = received
        .get_changes(&[])
        .iter()
        .skip(1)
        .map(|change| (ChangeRecord::of(change).reason, change.timestamp()))
        .collect();
    assert!(!stamped.is_empty());
    for said in stamped {
        assert_eq!(said, (Some("write the plan".to_owned()), 1_762_732_800));
    }
}

#[test]
fn a_store_that_cannot_say_refuses_and_other_bytes_are_refused() {
    let mut memory = Document::in_memory();
    let version = memory.version();
    assert!(matches!(
        memory.save_since(&version),
        Err(ModelError::Unsupported(_))
    ));
    assert!(matches!(
        memory.merge_saved(&[]),
        Err(ModelError::Unsupported(_))
    ));

    let mut here = Document::with_schema(schema());
    here.insert(1, "Kept as it was.").unwrap();
    let before = here.version();
    let _ = here.merge_saved(b"not Automerge at all");
    assert_eq!(here.version(), before);
    assert_eq!(words(&here), "Kept as it was.");
    assert!(
        here.save_since(&proseframe::store::Version::from_bytes(vec![1, 2, 3]))
            .is_err()
    );
}

#[test]
fn a_version_is_the_documents_heads() {
    let mut here = Document::with_schema(schema());
    here.insert(1, "Two replicas, then one.").unwrap();
    let mut there = here.fork().unwrap();
    here.insert(1, "Here. ").unwrap();
    there.insert(there.len(), " There.").unwrap();
    here.merge(&mut there).unwrap();
    let mut heads =
        proseframe::store::automerge::heads_of_version(&here.version()).expect("Automerge heads");
    let mut saved = automerge::AutoCommit::load(&here.save().unwrap()).unwrap();
    let mut expected = saved.get_heads();
    heads.sort();
    expected.sort();
    assert_eq!(heads, expected);
    assert!(
        proseframe::store::automerge::heads_of_version(&proseframe::store::Version::from_bytes(
            vec![0; 5]
        ))
        .is_none()
    );
}

#[test]
fn a_merge_on_another_thread_is_the_merge_done_here() {
    let mut here = Document::with_schema(schema());
    here.insert(1, "Ana asked about the rent.").unwrap();
    let mut merged_here = here.fork().unwrap();
    let mut merged_there = here.fork().unwrap();
    let shared = here.version();
    let id = here
        .annotate(
            Range::new(1, 4),
            &Annotation::new("note", Payload::new().with("by", "ana")),
        )
        .unwrap();
    here.insert(here.len(), " Twice.").unwrap();
    let bytes = here.save_since(&shared).unwrap();

    merged_here.merge_saved(&bytes).unwrap();

    let mark = merged_there.change_mark();
    let mut detached = merged_there.detach_for_merge().unwrap();
    let moved = bytes.clone();
    let detached = std::thread::spawn(move || {
        detached.merge_saved(&moved).unwrap();
        detached
    })
    .join()
    .unwrap();
    assert!(merged_there.attach_merged(detached).unwrap());

    assert_eq!(words(&merged_there), words(&merged_here));
    assert_eq!(words(&merged_there), "Ana asked about the rent. Twice.");
    assert_eq!(merged_there.version(), merged_here.version());
    let annotated = merged_there.annotations();
    assert_eq!(annotated.len(), 1);
    assert_eq!(annotated[0].id, id);
    assert_eq!(annotated[0].range, Some(Range::new(1, 4)));
    assert_eq!(annotated[0].payload().str("by"), Some("ana"));
    let named: Vec<String> = merged_there
        .changes_since(mark)
        .unwrap()
        .iter()
        .flat_map(|change| change.objects.named().to_vec())
        .collect();
    assert!(named.contains(&id.stored_name()), "{named:?}");
    let actor = merged_there.actor_id();
    merged_there.insert(1, "Then ").unwrap();
    assert_eq!(merged_there.actor_id(), actor);
}

#[test]
fn an_edit_between_detaching_and_attaching_takes_nothing() {
    let mut here = Document::with_schema(schema());
    here.insert(1, "Morning.").unwrap();
    let mut there = here.fork().unwrap();
    let shared = here.version();
    here.insert(1, "Monday. ").unwrap();
    let bytes = here.save_since(&shared).unwrap();

    let mut stale = there.detach_for_merge().unwrap();
    stale.merge_saved(&bytes).unwrap();
    there.insert(there.len(), " Coffee.").unwrap();
    let before = there.version();
    assert!(!there.attach_merged(stale).unwrap(), "nothing taken");
    assert_eq!(there.version(), before);
    assert_eq!(words(&there), "Morning. Coffee.");

    let mut fresh = there.detach_for_merge().unwrap();
    fresh.merge_saved(&bytes).unwrap();
    assert!(there.attach_merged(fresh).unwrap());
    assert_eq!(words(&there), "Monday. Morning. Coffee.");
    assert!(there.undo().unwrap());
    assert_eq!(words(&there), "Monday. Morning.");
}

enum TakenIn {
    Here,
    HereWhileACopyIsOut,
    IntoOneOfTwoCopies,
    HereAndReloaded,
}

fn c_taken_in_before_b(how: TakenIn) -> String {
    let mut here = Document::with_schema(schema());
    here.insert(1, "A").unwrap();
    let mut there = here.fork().unwrap();
    let shared = here.version();
    here.insert(here.len(), "B").unwrap();
    let b = here.save_since(&shared).unwrap();
    let after_b = here.version();
    here.insert(here.len(), "C").unwrap();
    let c = here.save_since(&after_b).unwrap();

    match how {
        TakenIn::Here => there.merge_saved(&c).unwrap(),
        TakenIn::HereWhileACopyIsOut => {
            let copy = there.detach_for_merge().unwrap();
            there.merge_saved(&c).unwrap();
            assert!(there.attach_merged(copy).unwrap());
        }
        TakenIn::IntoOneOfTwoCopies => {
            let mut first = there.detach_for_merge().unwrap();
            let second = there.detach_for_merge().unwrap();
            first.merge_saved(&c).unwrap();
            assert!(there.attach_merged(first).unwrap());
            assert!(there.attach_merged(second).unwrap());
        }
        TakenIn::HereAndReloaded => {
            there.merge_saved(&c).unwrap();
            let saved = there.save().unwrap();
            there =
                Document::open(Box::new(AutomergeStore::load(&saved).unwrap()), schema()).unwrap();
        }
    }
    there.merge_saved(&b).unwrap();
    words(&there)
}

#[test]
fn a_change_waiting_for_its_dependency_is_never_dropped() {
    for how in [
        TakenIn::Here,
        TakenIn::HereWhileACopyIsOut,
        TakenIn::IntoOneOfTwoCopies,
        TakenIn::HereAndReloaded,
    ] {
        assert_eq!(c_taken_in_before_b(how), "ABC");
    }
}

#[test]
fn only_its_own_store_takes_a_copy_back_and_other_stores_cannot_detach() {
    let mut here = Document::with_schema(schema());
    here.insert(1, "Two replicas.").unwrap();
    let mut other = here.fork().unwrap();
    let copy = other.detach_for_merge().unwrap();
    assert!(matches!(
        here.attach_merged(copy),
        Err(ModelError::Store(proseframe::store::StoreError::Mismatch(
            _
        )))
    ));
    assert_eq!(words(&here), "Two replicas.");

    let mut memory = Document::in_memory();
    assert!(matches!(
        memory.detach_for_merge(),
        Err(ModelError::Unsupported(_))
    ));
}

fn with_actor(mut store: AutomergeStore, actor: u8) -> AutomergeStore {
    store
        .as_autocommit_mut()
        .set_actor(ActorId::from(vec![actor; 16]));
    store
}

fn italic_here_and_bold_by_a_teammate() -> (Vec<u8>, AutomergeStore, Version) {
    let mut here = with_actor(AutomergeStore::new(), 0x40);
    layout(&mut here);
    here.insert_text(1, "ab").unwrap();
    here.insert_block(3, &paragraph()).unwrap();
    here.insert_text(4, "cdef").unwrap();
    let base = here.version();
    let saved = here.save().unwrap();
    let mut teammate = with_actor(AutomergeStore::load(&saved).unwrap(), 0x60);
    here.mark(2..4, "italic", Some(Scalar::from(true)), Expand::After)
        .unwrap();
    here.commit();
    teammate
        .mark(6..7, "bold", Some(Scalar::from(true)), Expand::None)
        .unwrap();
    teammate.commit();
    (here.save().unwrap(), teammate, base)
}

#[derive(Clone, Copy, Debug)]
enum FirstTransaction {
    Merge,
    MergeSaved,
    Receive,
    Detach,
    AbandonedEdit,
}

fn a_fresh_replica_takes_in_the_teammates_bold(first: FirstTransaction) -> AutomergeStore {
    let (saved, mut teammate, base) = italic_here_and_bold_by_a_teammate();
    let bold = teammate.save_since(&base).unwrap();
    let mut fresh = with_actor(AutomergeStore::load(&saved).unwrap(), 0x20);
    match first {
        FirstTransaction::Merge => fresh.merge(&mut teammate).unwrap(),
        FirstTransaction::MergeSaved => fresh.merge_saved(&bold).unwrap(),
        FirstTransaction::Receive => drop(fresh.receive(&bold).unwrap()),
        FirstTransaction::Detach => {
            let mut copy = fresh.detach().unwrap();
            copy.merge_saved(&bold).unwrap();
            fresh.attach(copy).unwrap();
        }
        FirstTransaction::AbandonedEdit => {
            fresh.insert_text(5, "x").unwrap();
            fresh.abandon();
            fresh.merge_saved(&bold).unwrap();
        }
    }
    fresh
}

fn marker_marks(store: &dyn Store) -> Vec<MarkSet> {
    store
        .spans()
        .into_iter()
        .filter_map(|segment| match segment {
            Segment::Block { marks, .. } => Some(marks),
            Segment::Text { .. } => None,
        })
        .collect()
}

fn italic() -> MarkSet {
    MarkSet::from([("italic".to_owned(), Scalar::from(true))])
}

#[test]
fn a_replica_that_has_not_written_keeps_every_marks_name_when_it_takes_in_a_teammates_mark() {
    for first in [
        FirstTransaction::Merge,
        FirstTransaction::MergeSaved,
        FirstTransaction::Receive,
        FirstTransaction::Detach,
        FirstTransaction::AbandonedEdit,
    ] {
        let mut fresh = a_fresh_replica_takes_in_the_teammates_bold(first);
        assert_eq!(
            marker_marks(&fresh),
            vec![MarkSet::new(), italic()],
            "{first:?}"
        );

        fresh.begin_log();
        fresh.insert_text(3, "x").unwrap();
        let typed: Vec<MarkSet> = fresh
            .take_patches()
            .into_iter()
            .filter_map(|patch| match patch.action {
                PatchAction::SpliceText { marks, .. } => Some(marks),
                _ => None,
            })
            .collect();
        assert_eq!(typed, vec![italic()], "{first:?}");
        assert_eq!(fresh.marks_at(3), italic(), "{first:?}");
    }
}

#[test]
fn a_copy_carries_each_markers_own_marks() {
    let fresh = a_fresh_replica_takes_in_the_teammates_bold(FirstTransaction::MergeSaved);
    let source = Document::open(Box::new(fresh), Schema::builtin()).unwrap();
    let mut copy = source.copy_to(Box::new(AutomergeStore::new())).unwrap();
    let reloaded = AutomergeStore::load(&copy.save().unwrap()).unwrap();
    assert_eq!(marker_marks(&reloaded), vec![MarkSet::new(), italic()]);
}
