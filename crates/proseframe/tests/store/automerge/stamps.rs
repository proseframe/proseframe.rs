use automerge::{ActorId, AutoCommit, TextEncoding};
use proseframe::adapter::store::{ChangeContext, Store};
use proseframe::adapter::store::{PersistentStore, ReplicatedStore};
use proseframe::store::ChangeKind;
use proseframe::store::automerge::{AutomergeStore, ChangeRecord};
use proseframe::store::testing::layout;

const NOV_10: i64 = 1_762_732_800;

fn context(reason: &str, secs: i64) -> ChangeContext {
    ChangeContext {
        author: Some("p-17".into()),
        kind: Some(ChangeKind::Edit),
        reason: Some(reason.into()),
        time_ms: Some(secs * 1_000 + 999),
    }
}

fn stamps(store: &mut AutomergeStore) -> Vec<(i64, Option<String>)> {
    store
        .as_autocommit_mut()
        .get_changes(&[])
        .iter()
        .map(|c| (c.timestamp(), ChangeRecord::of(c).reason))
        .collect()
}

fn fixed(actor: &[u8]) -> AutomergeStore {
    AutomergeStore::from_autocommit(
        AutoCommit::new_with_encoding(TextEncoding::UnicodeCodePoint)
            .with_actor(ActorId::from(actor)),
    )
}

#[test]
fn a_commit_carries_the_contexts_record_and_its_time_in_whole_seconds() {
    let mut store = AutomergeStore::new();
    layout(&mut store);
    store.commit();
    store.set_commit_context(Some(&context("apply code", NOV_10 + 90)));
    store.insert_text(1, "Tamsin drove north.").unwrap();
    store.commit();

    let last = store.as_autocommit_mut().get_last_local_change().unwrap();
    assert_eq!(last.timestamp(), NOV_10 + 90);
    let record = ChangeRecord::of(&last);
    assert_eq!(record.reason.as_deref(), Some("apply code"));
    assert_eq!(record.author.as_deref(), Some("p-17"));
    assert_eq!(record.kind, Some(ChangeKind::Edit));
}

#[test]
fn changes_automerge_closes_on_its_own_carry_the_context() {
    let mut store = AutomergeStore::new();
    store.set_commit_context(Some(&context("m", NOV_10)));
    layout(&mut store);
    store.insert_text(1, "a").unwrap();
    store.begin_log();
    store.insert_text(1, "b").unwrap();
    let _ = store.version();
    store.insert_text(1, "c").unwrap();
    let _ = store.take_patches();
    store.insert_text(1, "d").unwrap();
    let mut forked = store.fork().unwrap();
    store.insert_text(1, "e").unwrap();
    let _copy = store.clone_with_new_actor();
    store.insert_text(1, "f").unwrap();
    store.save().unwrap();
    forked.set_commit_context(Some(&context("m", NOV_10)));
    forked.insert_text(1, "g").unwrap();
    forked.commit();
    store.merge(forked.as_mut()).unwrap();

    let got = stamps(&mut store);
    assert!(got.len() >= 7, "one change per close: {got:?}");
    assert!(
        got.iter().all(|s| *s == (NOV_10, Some("m".into()))),
        "{got:?}"
    );
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn scripted_session(mut store: AutomergeStore) -> Vec<u8> {
    layout(&mut store);
    store.insert_text(1, "Tamsin drove north.").unwrap();
    store.commit();
    store.begin_log();
    store.insert_text(1, "On ").unwrap();
    let _ = store.version();
    store.delete(1, 2).unwrap();
    let _ = store.take_patches();
    store.insert_text(2, "x").unwrap();
    let mut peer = AutomergeStore::from_autocommit(
        store
            .as_autocommit_mut()
            .fork()
            .with_actor(ActorId::from(&[2u8; 16][..])),
    );
    peer.insert_text(1, "Rain. ").unwrap();
    store.insert_text(1, "Monday. ").unwrap();
    store.merge(&mut peer).unwrap();
    let _copy = store.clone_with_new_actor();
    store.insert_text(1, "y").unwrap();
    store.save().unwrap()
}

const SAVE_BEFORE_STAMPS: (usize, u64) = (380, 0x0625_518d_8211_8557);

#[test]
fn no_context_gives_todays_bytes() {
    let plain = scripted_session(fixed(&[1u8; 16]));
    let mut cleared = fixed(&[1u8; 16]);
    cleared.set_commit_context(None);
    let empty = scripted_session(cleared);
    assert_eq!(plain, empty);
    assert_eq!((plain.len(), fnv1a(&plain)), SAVE_BEFORE_STAMPS);

    let mut store = AutomergeStore::load(&plain).unwrap();
    assert!(stamps(&mut store).iter().all(|s| *s == (0, None)));
}
