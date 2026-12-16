use std::collections::HashMap;

use accesskit::{Action, Node, NodeId, Role, Tree as Window, TreeId, TreeUpdate};
use proseframe::adapter::front_end::Tree;
use proseframe::engine::{Access, Command, Granularity};
use proseframe::extension::InputOwner;
use proseframe::model::{BlockType, Document, testing};
use proseframe::view::test_host::TestHost;
use proseframe_cosmic::documents::{marks_document, table_document};

use crate::support::paragraphs;
use crate::view::inline_a11y::{host as inline_host, mention_and_note};

const LABEL: &str = "Document";
const EDITOR: NodeId = NodeId(u64::MAX);

struct Seen {
    root: Node,
    nodes: HashMap<NodeId, Node>,
    keys: HashMap<NodeId, u64>,
}

impl Seen {
    fn of(host: &mut TestHost, scale: f32) -> Seen {
        let Tree { root, nodes } = host.accessible().tree(LABEL, scale, &NodeId);
        Seen {
            root,
            keys: nodes.iter().map(|n| (n.id, n.key)).collect(),
            nodes: nodes.into_iter().map(|n| (n.id, n.node)).collect(),
        }
    }

    fn children(&self) -> Vec<&Node> {
        self.root
            .children()
            .iter()
            .map(|id| &self.nodes[id])
            .collect()
    }

    fn key_of(&self, value: &str) -> u64 {
        let found: Vec<_> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.value() == Some(value))
            .collect();
        assert_eq!(found.len(), 1, "one run reads {value:?}");
        self.keys[found[0].0]
    }

    fn platform(&self) -> accesskit_consumer::Tree {
        let mut window = Node::new(Role::Window);
        window.set_children(vec![EDITOR]);
        let mut nodes = vec![(NodeId(0), window), (EDITOR, self.root.clone())];
        nodes.extend(self.nodes.iter().map(|(id, n)| (*id, n.clone())));
        accesskit_consumer::Tree::new(
            TreeUpdate {
                nodes,
                tree: Some(Window::new(NodeId(0))),
                tree_id: TreeId::ROOT,
                focus: EDITOR,
            },
            true,
        )
    }
}

fn editor(tree: &accesskit_consumer::Tree) -> accesskit_consumer::Node<'_> {
    tree.state()
        .node_by_tree_local_id(EDITOR, TreeId::ROOT)
        .unwrap()
}

#[test]
fn the_editor_is_a_text_input_whose_runs_read_blocks_as_paragraphs_and_rows_as_lines() {
    let long = "Vitae cillum nisi ex, ipsum esse, laboris nostrud proident tempor. ".repeat(3);
    let mut host = TestHost::new(paragraphs(&["Speaker A: lorem.", &long, "", "Speaker B."]));
    let scale = 2.0;
    let seen = Seen::of(&mut host, scale);
    assert_eq!(seen.root.role(), Role::MultilineTextInput);
    assert_eq!(seen.root.label(), Some(LABEL));
    for action in [
        Action::SetTextSelection,
        Action::ReplaceSelectedText,
        Action::SetValue,
    ] {
        assert!(seen.root.supports_action(action), "{action:?}");
    }
    assert!(seen.children().iter().all(|n| n.role() == Role::TextRun));
    let snapshot = host.a11y_snapshot();
    assert_eq!(seen.children().len(), snapshot.runs.len());

    let tree = seen.platform();
    let editor = editor(&tree);
    let text = format!("Speaker A: lorem.\n{long}\n\nSpeaker B.");
    assert_eq!(editor.document_range().text(), text);
    assert_eq!(editor.value().as_deref(), Some(text.as_str()));
    let mut lines = Vec::new();
    while let Some(line) = editor.line_range_from_index(lines.len()) {
        lines.push(line.text());
        if line.end().is_document_end() {
            break;
        }
    }
    assert_eq!(lines.len(), snapshot.runs.len(), "{lines:?}");
    assert!(lines.len() > 4, "the long paragraph wraps: {lines:?}");
    assert_eq!(lines.iter().filter(|l| l.ends_with('\n')).count(), 3);
    let empty = editor.line_range_from_index(lines.len() - 2).unwrap();
    assert_eq!(empty.text(), "\n", "the empty paragraph is a line");
    assert_eq!(empty.bounding_boxes().len(), 1, "with a place");
    let start = editor.document_start();
    let mut first = start.to_degenerate_range();
    first.set_end(start.forward_to_paragraph_end());
    assert_eq!(first.text(), "Speaker A: lorem.\n");

    let at = editor.text_position_from_global_usv_index(8).unwrap();
    let mut letter = at.to_degenerate_range();
    letter.set_end(at.forward_to_character_end());
    assert_eq!(letter.text(), "A");
    let laid = snapshot.runs[0].geometry.as_ref().unwrap();
    let x = laid.bounds.x + laid.character_positions[8];
    let near = |a: f64, b: f32| (a - f64::from(b * scale)).abs() < 0.01;
    let boxes = letter.bounding_boxes();
    assert!(near(boxes[0].x0, x) && near(boxes[0].x1, x + laid.character_widths[8]));
    assert!(near(boxes[0].y0, laid.bounds.y) && near(boxes[0].y1, laid.bounds.bottom()));
}

#[test]
fn the_selection_names_runs_in_the_tree_and_a_caret_is_collapsed() {
    let mut host = TestHost::new(paragraphs(&["Speaker A: lorem.", "Speaker B: ipsum."]));
    let seen = Seen::of(&mut host, 1.0);
    let caret = seen.root.text_selection().unwrap();
    assert_eq!(caret.anchor, caret.focus);

    let second = host.editor.document().block(1).unwrap().range.start + 1;
    host.select(1 + 11, second + 9);
    let seen = Seen::of(&mut host, 1.0);
    let selection = seen.root.text_selection().unwrap();
    for end in [&selection.anchor, &selection.focus] {
        assert_eq!(seen.nodes[&end.node].role(), Role::TextRun);
    }
    let tree = seen.platform();
    assert_eq!(
        editor(&tree).text_selection().unwrap().text(),
        "lorem.\nSpeaker B"
    );
}

#[test]
fn a_view_that_takes_no_edits_offers_none_and_one_that_cannot_be_edited_is_a_document() {
    type Set = fn(&mut TestHost);
    let views: [(&str, Set, Role); 3] = [
        (
            "extensions own input",
            |h| h.set_input_owner(InputOwner::Extensions),
            Role::MultilineTextInput,
        ),
        (
            "read only",
            |h| drop(h.editor.set_access(Access::ReadOnly)),
            Role::Document,
        ),
        (
            "not a text input",
            |h| h.set_text_input(false),
            Role::Document,
        ),
    ];
    for (what, set, role) in views {
        let mut host = TestHost::new(paragraphs(&["hello world"]));
        set(&mut host);
        let root = Seen::of(&mut host, 1.0).root;
        assert_eq!(root.role(), role, "{what}");
        assert!(root.is_read_only() || role == Role::Document, "{what}");
        for action in [Action::ReplaceSelectedText, Action::SetValue] {
            assert!(!root.supports_action(action), "{what}: {action:?}");
        }
        assert!(root.supports_action(Action::SetTextSelection), "{what}");
    }
}

#[test]
fn cells_announce_their_place_and_an_atom_its_fallback_text() {
    let mut host = TestHost::new(table_document());
    host.size = (600.0, 2000.0);
    let seen = Seen::of(&mut host, 1.0);
    let described: Vec<&Node> = seen
        .children()
        .into_iter()
        .filter(|n| n.description().is_some())
        .collect();
    assert_eq!(described.len(), 9, "one description a cell");
    assert!(
        described[0]
            .description()
            .unwrap()
            .starts_with("table, 3 rows, 3 columns, column header, row 1, column 1")
    );
    assert!(
        described
            .iter()
            .any(|n| n.description() == Some("row 2, column 3"))
    );
    for node in &described {
        assert!(node.row_index().is_some() && node.column_index().is_some());
        assert_eq!((node.row_span(), node.column_span()), (Some(1), Some(1)));
    }

    let mut host = TestHost::new(marks_document());
    host.size = (600.0, 2000.0);
    let values: Vec<String> = Seen::of(&mut host, 1.0)
        .children()
        .iter()
        .filter_map(|n| n.value().map(str::to_owned))
        .collect();
    let sentinel = proseframe::model::atoms::SENTINEL;
    assert!(values.iter().all(|v| !v.contains(sentinel)), "{values:?}");
    assert!(
        values.iter().any(|v| v.contains("the surveyor")),
        "{values:?}"
    );
}

#[test]
fn a_named_inline_is_a_group_over_the_runs_of_its_characters() {
    let (doc, _) = mention_and_note();
    let mut host = inline_host(doc);
    let seen = Seen::of(&mut host, 1.0);
    let children = seen.children();
    let roles: Vec<Role> = children.iter().map(|n| n.role()).collect();
    assert_eq!(roles, [Role::TextRun, Role::Group, Role::TextRun]);
    let group = children[1];
    assert_eq!(group.label(), Some("Mention: cd"));
    assert_eq!(group.children().len(), 1);
    let run = &seen.nodes[&group.children()[0]];
    assert_eq!(run.role(), Role::TextRun);
    assert_eq!(group.bounds(), run.bounds());
    assert_eq!(children[0].bounds().unwrap().x1, group.bounds().unwrap().x0);
    assert_eq!(seen.nodes.len(), 4, "every node once");
}

#[test]
fn a_paragraph_keeps_its_key_while_blocks_are_added_and_removed_above() {
    let mut host = TestHost::new(paragraphs(&["alpha", "beta", "gamma"]));
    let gamma = Seen::of(&mut host, 1.0).key_of("gamma");
    let start =
        |host: &TestHost, i: usize| host.editor.document().block(i).unwrap().range.start + 1;
    let pos = start(&host, 0);
    host.editor
        .execute(Command::MoveTo { pos, extend: false })
        .unwrap();
    host.editor.execute(Command::SplitBlock).unwrap();
    assert_eq!(
        Seen::of(&mut host, 1.0).key_of("gamma"),
        gamma,
        "a block added"
    );
    let pos = start(&host, 2);
    host.editor
        .execute(Command::MoveTo { pos, extend: false })
        .unwrap();
    host.editor
        .execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(host.editor.document().block_text(1).unwrap(), "alphabeta");
    assert_eq!(
        Seen::of(&mut host, 1.0).key_of("gamma"),
        gamma,
        "a block joined"
    );

    if !testing::skip_unless_merge() {
        return;
    }
    let mut host = TestHost::new(paragraphs(&["alpha", "beta", "gamma"]));
    let gamma = Seen::of(&mut host, 1.0).key_of("gamma");
    let mut peer: Document = host.editor.document_mut().fork().unwrap();
    peer.split_block(1, BlockType::Paragraph).unwrap();
    host.editor.merge(&mut peer).unwrap();
    assert_eq!(
        Seen::of(&mut host, 1.0).key_of("gamma"),
        gamma,
        "a peer's block"
    );
    let beta = peer.block(2).unwrap().range.start;
    peer.delete(beta..beta + 1).unwrap();
    host.editor.merge(&mut peer).unwrap();
    assert_eq!(host.editor.document().block_text(2).unwrap(), "gamma");
    assert_eq!(
        Seen::of(&mut host, 1.0).key_of("gamma"),
        gamma,
        "a peer's join"
    );
}
