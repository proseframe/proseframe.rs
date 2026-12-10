use crate::engine::proptest_config as props;

use props::edits::Edit;
use props::ops::{self, Done, Finish, Op, Remote, Session, Whole};
use proptest::prelude::*;
use proseframe::engine::{
    Case, ClipboardPayload, Command, Direction, Editor, Granularity, MoveUnit, Outcome, Platform,
    SurfaceConfig, TextUnit,
};
use std::collections::BTreeMap;

use proseframe::engine::block_cache::BlockCache;
use proseframe::model::testing;
use proseframe::model::{Annotated, Annotation, Atom, Change, InstanceId, Span, TextRun};
use proseframe::model::{Block, BlockType, Document, Mark, MarkSpec, Payload, Schema, builtin};

const TAG: &str = "tag";

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => "[a-c]{1,3}",
        1 => Just(" ".to_owned()),
        1 => Just("- ".to_owned()),
        1 => Just("\"".to_owned()),
        1 => Just("-".to_owned()),
        1 => Just(".".to_owned()),
        1 => Just("é\u{301}".to_owned()),
        1 => Just("🇬🇧".to_owned()),
    ]
}

fn block_type(raw: u8) -> Block {
    Block::from(match raw {
        0 => BlockType::Paragraph,
        1 => BlockType::Heading { level: 2 },
        2 => BlockType::bullet(1),
        3 => BlockType::ordered(0),
        4 => BlockType::Blockquote,
        _ => BlockType::CodeBlock,
    })
}

fn granularity(word: bool) -> Granularity {
    if word {
        Granularity::Word
    } else {
        Granularity::Grapheme
    }
}

fn link(href: &str, set: bool) -> String {
    if set { href.into() } else { String::new() }
}

fn annotate(annotation: Annotation) -> Op {
    Op::Run(Command::Annotate {
        range: None,
        annotation,
    })
}

fn tag(label: u8) -> Op {
    annotate(
        Annotation::of_kind(TAG)
            .with("label", format!("label-{}", label % 4))
            .with("author", "prop"),
    )
}

fn set_block_type(kind: u8) -> Op {
    Op::Run(Command::SetBlockType(block_type(kind)))
}

fn move_by(unit: u8, forward: bool, extend: bool) -> Op {
    Op::Run(Command::MoveBy {
        unit: [MoveUnit::Grapheme, MoveUnit::Word, MoveUnit::BlockBoundary][unit as usize],
        direction: if forward {
            Direction::Forward
        } else {
            Direction::Backward
        },
        extend,
    })
}

fn paste_html(tokens: Vec<usize>) -> Op {
    Op::Run(Command::Paste(ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some(tokens.iter().map(|&i| HTML_TOKENS[i]).collect()),
    }))
}

fn op() -> impl Strategy<Value = Op> {
    let mark = |name: &str| Command::ToggleFormat(Mark::flag(name));
    let list = |name: &str| Command::ToggleList(name.to_owned());
    prop_oneof![
        8 => text().prop_map(|text| ops::typed(&text)),
        3 => any::<bool>().prop_map(|w| Op::Run(Command::DeleteBackward(granularity(w)))),
        2 => any::<bool>().prop_map(|w| Op::Run(Command::DeleteForward(granularity(w)))),
        3 => ops::run(Command::SplitBlock),
        2 => ops::run(Command::InsertLineBreak),
        1 => ops::run(Command::ExitCode),
        2 => (0..6u8).prop_map(set_block_type),
        2 => (0..6u8).prop_map(|k| Op::Run(Command::ToggleBlockType(block_type(k)))),
        2 => ops::run(Command::Lift),
        1 => ops::run(Command::JoinUp),
        1 => ops::run(Command::JoinDown),
        1 => ops::run(Command::SelectParentBlock),
        2 => ops::run(mark(builtin::CODE)),
        1 => any::<bool>()
            .prop_map(|b| Op::Run(Command::SetLink { href: link("https://a.test/", b) })),
        1 => ops::run(Command::UnsetLink),
        2 => any::<bool>()
            .prop_map(|b| Op::Run(Command::ToggleLink { href: link("https://b.test/", b) })),
        2 => ops::one_of([Case::Upper, Case::Lower, Case::Title].map(Command::TransformCase).into()),
        1 => ops::run(Command::IndentListItem),
        1 => ops::run(Command::OutdentListItem),
        1 => ops::one_of(vec![list(builtin::ORDERED_ITEM), list(builtin::BULLET_ITEM)]),
        2 => ops::one_of(vec![mark(builtin::ITALIC), mark(builtin::BOLD)]),
        1 => ops::run(Command::ClearFormatting),
        2 => any::<u8>().prop_map(tag),
        1 => any::<u8>().prop_map(|which| Op::RemoveAnnotation { kind: Some(TAG), which }),
        2 => any::<u8>().prop_map(|b| annotate(
            Annotation::of_kind("comment").with("body", format!("body-{}", b % 4))
        )),
        1 => any::<u8>().prop_map(|which| Op::RemoveAnnotation { kind: Some("comment"), which }),
        2 => any::<u8>().prop_map(|k| Op::Run(Command::InsertAtom {
            family: "citation".into(),
            meta: Payload::new()
                .with("text", format!("[{}]", k % 4))
                .with("key", (k % 4) as i64),
        })),
        1 => any::<u8>().prop_map(Op::RemoveAtom),
        4 => (any::<u8>(), any::<bool>())
            .prop_map(|(pos, extend)| Op::Run(Command::MoveTo { pos: pos as usize, extend })),
        4 => (0..3u8, any::<bool>(), any::<bool>())
            .prop_map(|(unit, forward, extend)| move_by(unit, forward, extend)),
        1 => ops::run(Command::SelectAll),
        2 => (any::<u8>(), prop::sample::select(vec![TextUnit::Word, TextUnit::Block]))
            .prop_map(|(pos, unit)| Op::SelectUnit { pos: pos.into(), unit }),
        3 => ops::run(Command::Undo),
        2 => ops::run(Command::Redo),
        1 => ops::run(Command::Copy),
        1 => ops::run(Command::Cut),
        2 => Just(Op::Paste),
        1 => "[a-c \n]{0,6}".prop_map(|t| Op::Run(Command::Paste(ClipboardPayload::plain(t)))),
        1 => prop::collection::vec(0..HTML_TOKENS.len(), 0..8).prop_map(paste_html),
        2 => (any::<bool>(), any::<u8>()).prop_map(|(insert, pos)| {
            let edit = if insert { Edit::Insert { pos, len: 1 } } else { Edit::Erase { pos } };
            Op::Merge(vec![Remote::Edit(edit)])
        }),
        2 => (prop::collection::vec(("[a-z]{0,3}", any::<u8>()), 0..4), any::<bool>())
            .prop_map(|(updates, cancel)| Op::Compose {
                updates: updates.into_iter().map(|(text, caret)| (text, caret as usize)).collect(),
                finish: if cancel { Finish::Cancel } else { Finish::End },
            }),
    ]
}

const HTML_TOKENS: [&str; 14] = [
    "<p>",
    "</p>",
    "<b>",
    "</b>",
    "<em>",
    "<ul>",
    "<li>",
    "</li>",
    "<h2>",
    "<br>",
    "<pre>",
    "<a href=\"x\">",
    "&amp;",
    "ab",
];

type BlockShape = (Block, Vec<Span>);

fn shape(doc: &Document) -> Vec<BlockShape> {
    doc.blocks()
        .map(|b| {
            let runs = doc
                .block_runs(b.index)
                .unwrap_or_default()
                .iter()
                .cloned()
                .map(Span::Text)
                .collect();
            (b.block, runs)
        })
        .collect()
}

fn marked_letters(doc: &Document) -> BTreeMap<InstanceId, String> {
    let mut letters: BTreeMap<InstanceId, String> = BTreeMap::new();
    for span in doc.spans() {
        if let Span::Text(run) = span {
            for id in run.annotations() {
                letters.entry(id.clone()).or_default().push_str(&run.text);
            }
        }
    }
    letters
}

type Followed = BlockCache<Vec<TextRun>>;

fn followed() -> Followed {
    BlockCache::new().reading_objects(["tally"])
}

fn check_followed(cache: &mut Followed, doc: &Document, what: &str) {
    let runs = |doc: &Document, block: usize| doc.block_runs(block).unwrap_or_default().to_vec();
    cache.update(doc, runs);
    let kept: Vec<Vec<TextRun>> = cache.iter().map(|(_, runs)| runs.clone()).collect();
    let fresh: Vec<Vec<TextRun>> = (0..doc.block_count()).map(|b| runs(doc, b)).collect();
    assert_eq!(
        kept, fresh,
        "{what}: a cache reading another object kept a stale block"
    );
}

fn check_changes(
    before: &[BlockShape],
    before_marked: &BTreeMap<InstanceId, String>,
    doc: &Document,
    changes: &[Change],
    what: &str,
) {
    let after = &shape(doc)[..];
    let after_marked = marked_letters(doc);
    let ids: std::collections::BTreeSet<&InstanceId> =
        before_marked.keys().chain(after_marked.keys()).collect();
    for id in ids {
        if before_marked.get(id) == after_marked.get(id) {
            continue;
        }
        assert!(
            changes.iter().any(|c| c.annotations.includes(id)),
            "{what}: the letters {id} marks changed and no change names it: {changes:?}\nbefore: {:?}\nafter: {:?}",
            before_marked.get(id),
            after_marked.get(id)
        );
    }
    let n = before.len().max(after.len());
    for i in 0..n {
        let differs = before.get(i) != after.get(i);
        if !differs {
            continue;
        }
        let covered = changes
            .iter()
            .any(|c| c.blocks.contains(i) || (c.structure_changed && i >= c.blocks.start));
        assert!(
            covered,
            "{what}: block {i} changed but no change covers it: {changes:?}\nbefore: {before:?}\nafter: {after:?}"
        );
    }
}

fn tags(doc: &Document) -> Vec<Annotated> {
    doc.annotations()
        .into_iter()
        .filter(|a| a.kind() == TAG)
        .collect()
}

type State = (Vec<BlockShape>, Vec<Annotated>, Vec<Atom>);

fn state(doc: &Document) -> State {
    (shape(doc), tags(doc), doc.atoms())
}

fn run(ops: &[Op], restricted: bool) {
    let config = if restricted {
        SurfaceConfig::rich_text_for(Platform::Mac)
            .input_rules(false)
            .formatting(false)
            .atoms(false)
            .tables(false)
            .annotations([TAG])
    } else {
        let mut c = SurfaceConfig::rich_text_for(Platform::Mac);
        c.annotations.insert(TAG.to_owned());
        c.annotations.insert("comment".to_owned());
        c
    };
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("citation").atomic())
        .unwrap();
    schema.add_mark(MarkSpec::flag(TAG).annotated()).unwrap();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut config = config;
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema);
    let mut ed = Editor::with_document(testing::fresh_with_schema(schema), config);
    ed.execute(Command::InsertText("Hello world. Dr. Who? Fine.".into()))
        .unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::InsertText("second".into())).unwrap();
    let mut session = Session::new(ed, Whole::Always);
    let mut cache = followed();
    check_followed(&mut cache, session.ed.document(), "start");

    for op in ops {
        let was = state(session.ed.document());
        let depth = session.ed.document().undo_depth();
        let marked = marked_letters(session.ed.document());
        let done = session.step(op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        let doc = session.ed.document();
        let (changes, what) = match &done {
            Done::Nothing => continue,
            Done::Merged(changes) => (&changes[..], "merge"),
            Done::Composed { changes, cancelled } => {
                if *cancelled {
                    assert_eq!(shape(doc), was.0, "cancel restores the text");
                    assert_eq!(doc.undo_depth(), depth);
                }
                (&changes[..], "composition")
            }
            Done::Ran {
                outcome: Outcome::Applied(applied),
                ..
            } => (&applied.changes[..], "command"),
            Done::Ran { .. } => {
                assert_eq!(shape(doc), was.0, "a rejected command changes nothing");
                (&[][..], "refusal")
            }
        };
        check_changes(&was.0, &marked, doc, changes, what);
        check_followed(&mut cache, doc, what);
        if !matches!(done, Done::Merged(_) | Done::Ran { history: true, .. }) {
            let undone = session.undo_then_redo(depth, &was, state);
            assert!(
                undone.unwrap() <= 2,
                "a command records at most two entries (keystroke + input rule)"
            );
        }
    }
    session.meet(&[]).unwrap();
    if let Some(other) = &session.peer {
        let doc = session.ed.document();
        assert_eq!(tags(doc), tags(other), "the tags converged");
        assert_eq!(doc.atoms(), other.atoms(), "the atoms converged");
    }
    session.whole().unwrap();
}

proptest! {
    #![proptest_config(props::config(200))]

    #[test]
    fn random_commands_keep_invariants(ops in prop::collection::vec(op(), 1..30), restricted in any::<bool>()) {
        run(&ops, restricted);
    }
}

#[test]
fn commands_it_once_failed_on_keep_invariants() {
    let cases = [
        vec![
            Op::Run(Command::SplitBlock),
            move_by(0, false, true),
            tag(0),
        ],
        vec![set_block_type(2)],
        vec![paste_html(vec![12, 5, 8])],
    ];
    for ops in &cases {
        run(ops, false);
    }
}
