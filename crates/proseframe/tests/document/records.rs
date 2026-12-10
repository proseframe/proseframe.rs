use std::collections::BTreeSet;

use proseframe::Document;
use proseframe::document::testing::with_store_actor;
use proseframe::document::{Automerge, EditOptions, Here, Initial};
use proseframe::engine::Command;
use proseframe::model::Schema;
use proseframe::store::ChangeKind;
use proseframe::store::automerge::ChangeRecord;

use super::{AUTHOR, TYPING, block_on, profile, session};

fn records(doc: &Document<Automerge>) -> Vec<(ChangeRecord, i64)> {
    native(doc)
        .get_changes(&[])
        .into_iter()
        .map(|c| (ChangeRecord::of(&c), c.timestamp()))
        .collect()
}

#[test]
fn each_automerge_change_keeps_its_author_kind_reason_and_time() {
    let (session, clock) = session();
    let doc = Document::create(
        Automerge,
        profile(Schema::builtin()),
        session,
        Initial::new(),
    )
    .unwrap();
    clock.advance(2_000);
    doc.execute(Command::InsertText("a".into())).unwrap();
    doc.edit(EditOptions::undoable("Add the date\nand \\ time"), |w| {
        w.insert(&w.read().start().after(1)?, "b")
    })
    .unwrap();
    doc.edit(EditOptions::maintenance("Number the lines"), |w| {
        w.insert(&w.read().start(), "1")
    })
    .unwrap();
    doc.edit(EditOptions::outside_undo("Mark the line"), |w| {
        w.insert(&w.read().start(), "2")
    })
    .unwrap();
    doc.execute(Command::Undo).unwrap();
    let kinds: Vec<_> = records(&doc)
        .into_iter()
        .map(|(r, time)| {
            assert_eq!(r.version, 1);
            assert_eq!(r.author.as_deref(), Some(AUTHOR));
            (r.kind.unwrap(), r.reason, time)
        })
        .collect();
    let reason = |s: &str| Some(s.to_owned());
    assert_eq!(
        kinds,
        [
            (ChangeKind::Create, None, 1_700_000_000),
            (ChangeKind::Input, reason(TYPING), 1_700_000_002),
            (
                ChangeKind::Edit,
                reason("Add the date\nand \\ time"),
                1_700_000_002
            ),
            (
                ChangeKind::Maintenance,
                reason("Number the lines"),
                1_700_000_002
            ),
            (ChangeKind::Edit, reason("Mark the line"), 1_700_000_002),
            (ChangeKind::Undo, None, 1_700_000_002),
        ]
    );
}

#[test]
fn a_message_written_before_the_record_decodes_as_its_reason() {
    let legacy = ChangeRecord::decode(Some("Edit text"));
    assert!(
        legacy.version == 0
            && legacy.reason.as_deref() == Some("Edit text")
            && legacy.author.is_none()
            && legacy.kind.is_none()
    );
    assert_eq!(ChangeRecord::decode(None), ChangeRecord::default());
}

fn native(doc: &Document<Automerge>) -> automerge::Automerge {
    automerge::Automerge::load(doc.checkpoint().unwrap().snapshot()).unwrap()
}

fn store_authors(doc: &Document<Automerge>) -> Vec<Option<String>> {
    let native = native(doc);
    native
        .get_changes(&[])
        .iter()
        .map(|c| {
            assert_eq!(ChangeRecord::of(c).author.as_deref(), Some(AUTHOR));
            native
                .get_author_for_actor(c.actor_id())
                .map(|a| String::from_utf8(a.as_bytes().to_vec()).unwrap())
        })
        .collect()
}

#[test]
fn a_sessions_store_author_is_on_every_automerge_change_beside_the_person_in_the_record() {
    let device = |name: &str| session().0.with_store_author(name.as_bytes());
    let created = Document::create(
        Automerge,
        profile(Schema::builtin()),
        device("device-ana"),
        Initial::new(),
    )
    .unwrap();
    created.execute(Command::InsertText("a".into())).unwrap();
    let saved = created.checkpoint().unwrap().snapshot().to_vec();
    let reopened = Document::open(
        Automerge,
        profile(Schema::builtin()),
        device("device-ana"),
        &saved,
    )
    .unwrap();
    reopened.execute(Command::InsertText("b".into())).unwrap();
    let forked = reopened.fork(device("device-ben")).unwrap();
    forked.execute(Command::InsertText("c".into())).unwrap();

    let ana = Some("device-ana".to_owned());
    let ben = Some("device-ben".to_owned());
    assert_eq!(store_authors(&forked), [ana.clone(), ana.clone(), ana, ben]);

    let unauthored = Document::create(
        Automerge,
        profile(Schema::builtin()),
        session().0,
        Initial::new(),
    )
    .unwrap();
    unauthored.execute(Command::InsertText("a".into())).unwrap();
    assert_eq!(store_authors(&unauthored), [None, None]);
}

#[test]
fn documents_opened_with_a_chosen_actor_write_under_it_and_settle_a_tie_the_same_way_every_time() {
    let actor = |n: u8| [n; 16];
    let started = with_store_actor(actor(9), || {
        Document::create(
            Automerge,
            profile(Schema::builtin()),
            session().0,
            Initial::new(),
        )
    })
    .unwrap();
    started.execute(Command::InsertText("x".into())).unwrap();
    let saved = started.checkpoint().unwrap().snapshot().to_vec();
    let settled = |ann: u8, ben: u8| {
        let open = |n: u8| {
            with_store_actor(actor(n), || {
                Document::open(Automerge, profile(Schema::builtin()), session().0, &saved)
            })
            .unwrap()
        };
        let (a, b) = (open(ann), open(ben));
        a.execute(Command::InsertText("a".into())).unwrap();
        b.execute(Command::InsertText("b".into())).unwrap();
        let forked = with_store_actor(actor(7), || b.fork(session().0)).unwrap();
        forked.execute(Command::InsertText("c".into())).unwrap();
        block_on(a.receive(&forked.replica_packet().unwrap(), Here)).unwrap();
        let writers: BTreeSet<Vec<u8>> = native(&a)
            .get_changes(&[])
            .iter()
            .map(|c| c.actor_id().to_bytes().to_vec())
            .collect();
        let text: Vec<String> = a
            .read(|r| {
                (0..r.block_count())
                    .map(|i| r.block_text(i).unwrap())
                    .collect()
            })
            .unwrap();
        (text, writers)
    };
    let (text, writers) = settled(1, 2);
    assert_eq!(writers, [1, 2, 7, 9].map(|n| actor(n).to_vec()).into());
    for _ in 0..4 {
        assert_eq!(settled(1, 2).0, text);
    }
    assert_ne!(settled(2, 1).0, text);
}
