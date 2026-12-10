use std::cell::RefCell;
use std::rc::Rc;

use proseframe::Document;
use proseframe::document::testing::{Chosen, Compose};
use proseframe::document::{Edit, EditOptions, Error, Here, Plugin, PluginKey};
use proseframe::engine::{Command, Selection};
use proseframe::model::{ModelError, Place, Range, testing};

use super::{block_on, handle, session, texts, undo};

fn composing_ni_after_cd() -> Document<Chosen> {
    let (doc, _clock) = handle(&["ab", "cd"]);
    doc.execute(Command::MoveTo {
        pos: 6,
        extend: false,
    })
    .unwrap();
    for step in [
        Compose::Begin,
        Compose::Update {
            text: "n",
            caret: 1,
        },
        Compose::Update {
            text: "ni",
            caret: 2,
        },
    ] {
        assert!(doc.compose(step).unwrap().is_applied(), "{step:?}");
    }
    assert_eq!(
        doc.read(|r| r.composition_range()).unwrap(),
        Some(Range::new(6, 8))
    );
    doc
}

fn composing(doc: &Document<Chosen>) -> bool {
    doc.read(|r| r.is_composing()).unwrap()
}

fn composed(doc: &Document<Chosen>) -> bool {
    let second = &texts(doc)[1];
    second.contains('に') || second.contains("ni")
}

type Door = fn(&'static str) -> EditOptions;

const DOORS: [Door; 2] = [
    |reason| EditOptions::maintenance(reason),
    |reason| EditOptions::outside_undo(reason),
];

fn maintain(doc: &Document<Chosen>, door: Door, write: Write) {
    doc.edit(door("Keep the index"), |w| {
        write(w)?;
        Ok::<_, Error>(())
    })
    .unwrap();
}

type Write = fn(&mut proseframe::document::Edit<'_>) -> Result<(), Error>;

struct Maintenance {
    what: &'static str,
    write: Write,
    holds: fn(&Document<Chosen>) -> bool,
}

const MAINTENANCE: [Maintenance; 3] = [
    Maintenance {
        what: "text in another paragraph",
        write: |w| w.insert(&w.read().start(), "X").map(drop),
        holds: |d| texts(d)[0] == "Xab",
    },
    Maintenance {
        what: "text right after the composed letters",
        write: |w| w.insert(&w.read().end(), "Z").map(drop),
        holds: |d| texts(d)[1].ends_with('Z'),
    },
    Maintenance {
        what: "a value outside the text",
        write: |w| {
            w.object("repair").create()?;
            w.object("repair").put(&["done"], "yes")
        },
        holds: |d| {
            d.read(|r| r.object_get(&["repair", "done"]).is_some())
                .unwrap()
        },
    },
];

#[derive(Clone, Copy, Debug)]
enum End {
    Accepted,
    CommittedByTheInputMethod,
    GivenUp,
    Canceled,
}

const ENDS: [End; 4] = [
    End::Accepted,
    End::CommittedByTheInputMethod,
    End::GivenUp,
    End::Canceled,
];

impl End {
    fn keeps_the_text(self) -> bool {
        matches!(self, End::Accepted | End::CommittedByTheInputMethod)
    }
}

fn end(doc: &Document<Chosen>, how: End) {
    let steps: &[Compose<'_>] = match how {
        End::Accepted => &[Compose::End],
        End::CommittedByTheInputMethod => &[
            Compose::Update {
                text: "に",
                caret: 1,
            },
            Compose::End,
        ],
        End::GivenUp => &[Compose::Update { text: "", caret: 0 }, Compose::End],
        End::Canceled => &[Compose::Cancel],
    };
    for &step in steps {
        doc.compose(step).unwrap();
    }
}

#[test]
fn a_write_outside_undo_during_a_composition_stays_out_of_the_next_undo() {
    for door in DOORS {
        for row in MAINTENANCE {
            for how in ENDS {
                let case = format!("{} / {how:?}", row.what);
                let doc = composing_ni_after_cd();
                maintain(&doc, door, row.write);
                assert!(composing(&doc), "{case}");
                let range = doc.read(|r| r.composition_range()).unwrap().unwrap();
                assert_eq!(doc.read(|r| r.text_range(range)).unwrap(), "ni", "{case}");
                end(&doc, how);
                assert!(!composing(&doc), "{case}");
                assert!(!doc.read(|r| r.in_undo_group()).unwrap(), "{case}");
                assert!((row.holds)(&doc), "{case}: ending kept it");
                assert_eq!(composed(&doc), how.keeps_the_text(), "{case}");
                if doc.read(|r| r.can_undo()).unwrap() {
                    undo(&doc);
                }
                assert!(!composed(&doc), "{case}");
                assert!((row.holds)(&doc), "{case}: undo kept it");
            }
        }
    }
}

#[test]
fn a_maintenance_write_to_the_composed_letters_ends_the_composition_and_undo_keeps_it() {
    let doc = composing_ni_after_cd();
    maintain(&doc, DOORS[0], |w| {
        w.delete(&w.read().find("n").unwrap()).map(drop)
    });
    assert!(!composing(&doc));
    assert_eq!(texts(&doc)[1], "cdi");
    assert!(undo(&doc));
    assert_eq!(texts(&doc)[1], "cd");
}

#[test]
fn an_undoable_app_edit_settles_the_composition_and_is_an_undo_entry_of_its_own() {
    type At = fn(&Edit<'_>) -> Place;
    let rows: [(&str, At, [&str; 2]); 2] = [
        (
            "right after the composed letters",
            |w| w.read().end(),
            ["ab", "cdniX"],
        ),
        (
            "in another paragraph",
            |w| w.read().start(),
            ["Xab", "cdni"],
        ),
    ];
    for (case, at, written) in rows {
        let doc = composing_ni_after_cd();
        doc.edit(EditOptions::undoable("Insert the mark"), |w| {
            w.insert(&at(w), "X")
        })
        .unwrap();
        assert!(!composing(&doc), "{case}");
        assert_eq!(texts(&doc), written, "{case}");
        assert!(undo(&doc), "{case}");
        assert_eq!(
            texts(&doc),
            ["ab", "cdni"],
            "{case}: the first undo takes back the edit only"
        );
        assert!(undo(&doc), "{case}");
        assert_eq!(texts(&doc), ["ab", "cd"], "{case}");
    }
}

struct FailsCommits;

impl Plugin for FailsCommits {
    fn after_edit(&mut self, edit: &mut Edit<'_>) -> Result<(), Error> {
        match edit.followed().committed {
            Some(_) => Err(Error::Model(ModelError::Invariant("no".into()))),
            None => Ok(()),
        }
    }
}

static FAILS_COMMITS: PluginKey<FailsCommits> = PluginKey::new("test.fails-commits");

type Seen = Rc<RefCell<Vec<(bool, String)>>>;

fn queue_q(doc: &Document<Chosen>) -> Seen {
    let seen: Seen = Rc::default();
    let log = seen.clone();
    doc.after_composition(move |doc| {
        let found = doc
            .read(|r| (r.in_undo_group(), r.block_text(1).unwrap()))
            .unwrap();
        log.borrow_mut().push(found);
        doc.edit(EditOptions::maintenance("Fix the heading"), |w| {
            w.insert(&w.read().start(), "Q")
        })
        .unwrap();
    });
    seen
}

#[derive(Clone, Copy, Debug)]
enum Closing {
    Ended(End),
    ForcedByACommand,
    ForcedByAPeer,
    RolledBackByAPlugin,
}

#[test]
fn a_write_queued_during_a_composition_runs_once_when_it_closes() {
    let closings = [
        (Closing::Ended(End::Accepted), "cdni"),
        (Closing::Ended(End::CommittedByTheInputMethod), "cdに"),
        (Closing::Ended(End::GivenUp), "cd"),
        (Closing::Ended(End::Canceled), "cd"),
        (Closing::ForcedByACommand, "cdniX"),
        (Closing::ForcedByAPeer, "cdi"),
        (Closing::RolledBackByAPlugin, "cd"),
    ];
    for (how, ended) in closings {
        if matches!(how, Closing::ForcedByAPeer)
            && !(testing::skip_unless_merge() && testing::skip_unless_persist())
        {
            continue;
        }
        let case = format!("{how:?}");
        let doc = composing_ni_after_cd();
        if let Closing::RolledBackByAPlugin = how {
            doc.add_plugin(&FAILS_COMMITS, FailsCommits).unwrap();
        }
        let seen = queue_q(&doc);
        assert!(seen.borrow().is_empty(), "{case}: it waits");
        match how {
            Closing::Ended(how) => end(&doc, how),
            Closing::ForcedByACommand => {
                doc.execute(Command::InsertText("X".into())).unwrap();
            }
            Closing::ForcedByAPeer => {
                let peer = doc.fork(session().0).unwrap();
                peer.edit(EditOptions::undoable("Cut"), |w| {
                    let n = w.read().find("n").unwrap();
                    w.delete(&n)
                })
                .unwrap();
                block_on(doc.receive(&peer.replica_packet().unwrap(), Here)).unwrap();
            }
            Closing::RolledBackByAPlugin => {
                let ended = doc.compose(Compose::End);
                assert!(ended.is_err(), "{case}: the follow-up's error");
            }
        }
        assert!(!composing(&doc), "{case}");
        assert_eq!(
            *seen.borrow(),
            [(false, ended.to_owned())],
            "{case}: once, with no group open, on the text as the call that closed it left it"
        );
        assert_eq!(texts(&doc)[0], "Qab", "{case}");
        let end = doc.read(|r| r.len()).unwrap();
        assert_eq!(
            doc.read(|r| r.selection()).unwrap(),
            Selection::caret(end),
            "{case}"
        );
        while doc.read(|r| r.can_undo()).unwrap() {
            undo(&doc);
        }
        assert_eq!(texts(&doc)[0], "Qab", "{case}: undo keeps it");
    }
}

#[test]
fn a_write_queued_with_no_composition_open_runs_at_once_and_makes_no_undo_entry() {
    let (doc, _clock) = handle(&["ab", "cd"]);
    let seen = queue_q(&doc);
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(texts(&doc)[0], "Qab");
    assert!(!doc.read(|r| r.can_undo()).unwrap());
}
