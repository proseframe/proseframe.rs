use crate::support::no_attrs;
use crate::view::common::Laid;

use proseframe::adapter::front_end::a11y::{A11yRequest, document_position};
use proseframe::document::Feature;
use proseframe::extension::a11y::{A11yChild, A11ySnapshot};
use proseframe::extension::inline::{InlineKind, InlineNodeInfo, InlineNodeView, InlineRole};
use proseframe::model::{Document, InlineSpec, InstanceId, Schema, testing};
use proseframe::view::test_host::TestHost;

struct Named {
    prefix: &'static str,
    role: InlineRole,
}

impl InlineNodeView for Named {
    fn accessible_name(&self, node: &InlineNodeInfo<'_>, doc: &Document) -> Option<String> {
        let InlineKind::Container(container) = node.kind else {
            return None;
        };
        Some(format!(
            "{}: {}",
            self.prefix,
            doc.text_range(container.content())
        ))
    }

    fn accessible_role(&self, _node: &InlineNodeInfo<'_>, _doc: &Document) -> InlineRole {
        self.role
    }
}

struct Plain;
impl InlineNodeView for Plain {}

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    for family in ["mention", "note"] {
        schema
            .add_inline(InlineSpec::container(family).content("text*").unwrap())
            .unwrap();
    }
    schema
        .add_inline(
            InlineSpec::container("quote")
                .content("(text | mention)*")
                .unwrap(),
        )
        .unwrap();
    schema
}

pub(crate) fn host(mut doc: Document) -> TestHost {
    let mut host = TestHost::new(testing::without_history(&mut doc));
    host.add_feature(
        Feature::new("probe")
            .inline_view(
                "mention",
                Named {
                    prefix: "Mention",
                    role: InlineRole::Group,
                },
            )
            .inline_view(
                "quote",
                Named {
                    prefix: "Quote",
                    role: InlineRole::BibliographyReference,
                },
            )
            .inline_view("note", Plain),
    )
    .unwrap();
    host
}

pub(crate) fn mention_and_note() -> (Document, InstanceId) {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "ab cd ef gh").unwrap();
    let mention = d.wrap_inline(4..6, "mention", &no_attrs()).unwrap();
    d.wrap_inline(12..14, "note", &no_attrs()).unwrap();
    (d, mention)
}

fn values(snapshot: &A11ySnapshot) -> Vec<String> {
    snapshot.runs.iter().map(|run| run.value.clone()).collect()
}

fn assert_each_run_once(snapshot: &A11ySnapshot) {
    fn walk(snapshot: &A11ySnapshot, children: &[A11yChild], out: &mut Vec<usize>) {
        for child in children {
            match *child {
                A11yChild::Run(run) => out.push(run),
                A11yChild::Inline(inline) => {
                    walk(snapshot, &snapshot.inlines[inline].children, out)
                }
            }
        }
    }
    let mut order = Vec::new();
    walk(snapshot, &snapshot.children, &mut order);
    assert_eq!(order, (0..snapshot.runs.len()).collect::<Vec<_>>());
}

#[test]
fn a_named_inline_is_a_node_over_the_run_of_its_characters() {
    let (d, mention) = mention_and_note();
    let mut host = host(d);
    let snapshot = host.a11y_snapshot();

    assert_eq!(snapshot.runs.len(), 3, "{:?}", values(&snapshot));
    let (before, inside, after) = (&snapshot.runs[0], &snapshot.runs[1], &snapshot.runs[2]);
    assert!(before.value.starts_with("ab "), "{:?}", before.value);
    assert!(inside.value.contains("cd"), "{:?}", inside.value);
    assert!(!inside.value.contains(' '), "only its characters");
    assert!(after.value.starts_with(" ef "), "{:?}", after.value);
    assert!(
        after.value.contains("gh"),
        "the note's text: {:?}",
        after.value
    );
    for (i, run) in snapshot.runs.iter().enumerate() {
        assert_eq!((run.row, run.chunk, run.chunks_in_row), (0, i, 3));
    }
    assert_eq!(before.laid().bounds.right(), inside.laid().bounds.x);
    assert_eq!(inside.laid().bounds.right(), after.laid().bounds.x);

    assert_eq!(snapshot.inlines.len(), 1);
    let node = &snapshot.inlines[0];
    assert_eq!(node.id, mention);
    assert_eq!(node.block, 0);
    assert_eq!(node.name, "Mention: cd");
    assert_eq!(node.role, InlineRole::Group);
    assert_eq!(node.bounds, Some(inside.laid().bounds));
    assert_eq!(node.runs, 1..2);
    assert_eq!(node.children, [A11yChild::Run(1)]);
    assert_eq!(
        snapshot.children,
        [A11yChild::Run(0), A11yChild::Inline(0), A11yChild::Run(2)]
    );
    assert_each_run_once(&snapshot);

    let mut plain = TestHost::new(host.editor.document().scratch_copy());
    let unnamed = plain.a11y_snapshot();
    assert_eq!(unnamed.runs.len(), 1);
    assert!(unnamed.inlines.is_empty());
    assert_eq!(unnamed.children, [A11yChild::Run(0)]);
    assert_eq!(values(&snapshot).concat(), unnamed.runs[0].value);
}

#[test]
fn a_named_inlines_run_maps_to_and_from_document_positions() {
    let (d, _) = mention_and_note();
    let mut host = host(d);
    let c = 5;
    host.editor
        .set_selection(proseframe::engine::Selection::caret(c + 1))
        .unwrap();
    let snapshot = host.a11y_snapshot();
    let (anchor, focus) = snapshot.selection.expect("a caret");
    assert_eq!(anchor, focus);
    assert_eq!(anchor.run, 1, "in the mention's run");
    assert_eq!(
        document_position(&snapshot.runs, 1, anchor.character_index, &host.layout),
        Some(c + 1)
    );

    let at = |character_index| proseframe::adapter::front_end::a11y::RunPosition {
        run: 1,
        character_index,
    };
    let start = snapshot.runs[1].block_offset(0).0;
    let index_of_c = c - (host.layout.block_start(0) + 1) - start;
    host.a11y_request(
        &snapshot.runs,
        A11yRequest::SetSelection {
            anchor: at(index_of_c),
            focus: at(index_of_c + 2),
        },
    );
    let selection = host.editor.selection();
    assert_eq!((selection.anchor(), selection.head()), (c, c + 2));
}

#[test]
fn a_named_inline_inside_another_is_a_node_inside_its_node() {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "ab cd ef").unwrap();
    let mention = d.wrap_inline(4..6, "mention", &no_attrs()).unwrap();
    let quote = d.wrap_inline(4..8, "quote", &no_attrs()).unwrap();
    let mut host = host(d);
    let snapshot = host.a11y_snapshot();

    assert_eq!(snapshot.inlines.len(), 2, "{:?}", snapshot.inlines);
    let (outer, inner) = (&snapshot.inlines[0], &snapshot.inlines[1]);
    assert_eq!(outer.id, quote);
    assert_eq!(outer.role, InlineRole::BibliographyReference);
    assert!(outer.name.starts_with("Quote: "), "{}", outer.name);
    assert_eq!(inner.id, mention);
    assert_eq!(inner.name, "Mention: cd");
    assert_eq!(snapshot.runs.len(), 5, "{:?}", values(&snapshot));
    assert_eq!(
        snapshot.children,
        [A11yChild::Run(0), A11yChild::Inline(0), A11yChild::Run(4)]
    );
    assert_eq!(
        outer.children,
        [A11yChild::Run(1), A11yChild::Inline(1), A11yChild::Run(3)]
    );
    assert_eq!(inner.children, [A11yChild::Run(2)]);
    assert_eq!(outer.runs, 1..4);
    assert_eq!(inner.runs, 2..3);
    assert_eq!(outer.bounds.unwrap().x, snapshot.runs[1].laid().bounds.x);
    assert_eq!(
        outer.bounds.unwrap().right(),
        snapshot.runs[3].laid().bounds.right()
    );
    assert_each_run_once(&snapshot);
}

#[test]
fn a_named_inline_over_two_rows_holds_a_run_on_each() {
    let mut d = testing::fresh_with_schema(schema());
    let lead = "word ".repeat(6);
    d.insert(1, &format!("{lead}alpha beta gamma delta epsilon"))
        .unwrap();
    let start = 1 + lead.chars().count();
    let mention = d
        .wrap_inline(start..start + 30, "mention", &no_attrs())
        .unwrap();
    let mut host = host(d);
    let snapshot = host.a11y_snapshot();

    assert_eq!(snapshot.inlines.len(), 1);
    let node = &snapshot.inlines[0];
    assert_eq!(node.id, mention);
    let runs: Vec<_> = snapshot.runs[node.runs.clone()].iter().collect();
    let rows: Vec<usize> = runs.iter().map(|run| run.row).collect();
    assert_eq!(rows, [0, 1], "{:?}", values(&snapshot));
    let top = runs[0].laid().bounds.y;
    let bounds = node.bounds.expect("laid out");
    assert_eq!(bounds.y, top);
    assert_eq!(bounds.bottom(), runs[1].laid().bounds.bottom());
    let left = runs[0].laid().bounds.x.min(runs[1].laid().bounds.x);
    let right = runs[0]
        .laid()
        .bounds
        .right()
        .max(runs[1].laid().bounds.right());
    assert_eq!((bounds.x, bounds.right()), (left, right));
    assert_each_run_once(&snapshot);
}
