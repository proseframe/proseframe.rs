use crate::egui::common;
use crate::support::paragraphs;

use std::collections::HashMap;

use common::{Driver, SIZE, article, marks_document, table_document};
use egui::accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId};
use proseframe::egui::a11y;
use proseframe::engine::{Access, Command};
use proseframe::model::{BlockType, Document, testing};

fn nodes(driver: &Driver) -> HashMap<NodeId, Node> {
    driver
        .tree
        .as_ref()
        .expect("accesskit is on, so every pass produces a tree")
        .nodes
        .iter()
        .cloned()
        .collect()
}

fn editor_node(driver: &Driver) -> Node {
    let id = driver.widget.a11y_node().expect("a pass has run");
    nodes(driver).get(&id).cloned().expect("the editor's node")
}

fn laid_run_nodes(driver: &Driver) -> Vec<Node> {
    run_nodes(driver)
        .into_iter()
        .filter(|node| node.bounds().is_some())
        .collect()
}

fn run_nodes(driver: &Driver) -> Vec<Node> {
    let all = nodes(driver);
    let id = driver.widget.a11y_node().expect("a pass has run");
    all[&id]
        .children()
        .iter()
        .filter_map(|child| all.get(child).cloned())
        .filter(|node| node.role() == Role::TextRun)
        .collect()
}

#[test]
fn the_editor_is_a_text_input_with_one_run_per_row() {
    let mut driver = Driver::with_accesskit(article());
    driver.pass(Vec::new());

    let editor = editor_node(&driver);
    assert_eq!(editor.role(), Role::MultilineTextInput);
    assert_eq!(editor.label(), Some("Document"));
    assert!(editor.supports_action(Action::SetTextSelection));
    assert!(editor.supports_action(Action::ReplaceSelectedText));

    let runs = run_nodes(&driver);
    assert!(!runs.is_empty(), "the exposed rows are in the tree");
    assert_eq!(
        runs.len(),
        editor.children().len(),
        "every child of a text input is a text run"
    );

    let runs = laid_run_nodes(&driver);
    let shaper = driver.widget.shaper().expect("a pass has run");
    let prepared = driver.widget.prepare(shaper.as_ref(), (SIZE[0], SIZE[1]));
    let rows: usize = prepared
        .blocks
        .iter()
        .map(|(_, _, layout)| layout.fragments.len())
        .sum();
    assert_eq!(runs.len(), rows, "one run per visual row, no chunking here");
}

#[test]
fn a_run_s_characters_match_the_line_fragment_they_came_from() {
    let mut driver = Driver::with_accesskit(article());
    driver.pass(Vec::new());
    let runs = laid_run_nodes(&driver);

    let shaper = driver.widget.shaper().expect("a pass has run");
    let prepared = driver.widget.prepare(shaper.as_ref(), (SIZE[0], SIZE[1]));
    let blocks = driver.widget.layout().block_count();
    let fragments: Vec<_> = prepared
        .blocks
        .iter()
        .flat_map(|(b, _, layout)| {
            let (b, rows) = (*b, layout.fragments.len());
            layout
                .fragments
                .iter()
                .cloned()
                .enumerate()
                .map(move |(row, fragment)| (fragment, b + 1 < blocks && row + 1 == rows))
        })
        .collect();
    assert_eq!(runs.len(), fragments.len());

    for (node, (fragment, ends_paragraph)) in runs.iter().zip(&fragments) {
        let lengths = node.character_lengths();
        let positions = node.character_positions().expect("positions");
        let widths = node.character_widths().expect("widths");
        let value = node.value().unwrap_or_default();
        assert_eq!(lengths.len(), positions.len(), "one position per character");
        assert_eq!(lengths.len(), widths.len(), "one width per character");
        assert_eq!(
            lengths.iter().map(|&l| l as usize).sum::<usize>(),
            value.len(),
            "the byte lengths tile the value"
        );
        let expected = fragment.char_range.len()
            + usize::from(fragment.hard_break)
            + usize::from(*ends_paragraph);
        assert_eq!(lengths.len(), expected, "one entry per character");
        assert!(
            positions.first().copied().unwrap_or(0.0).abs() < 0.001,
            "positions are relative to the run's own left edge"
        );
        for (i, position) in positions.iter().enumerate().take(fragment.char_range.len()) {
            let want = fragment.xs[i] - fragment.xs[0];
            assert!(
                (position - want).abs() < 0.01,
                "character {i}: {position} against the fragment's {want}"
            );
        }
    }
}

#[test]
fn a_run_s_bounds_are_the_row_on_screen() {
    let mut driver = Driver::with_accesskit(article());
    driver.pass(Vec::new());
    let runs = laid_run_nodes(&driver);
    let origin = driver.widget.origin();
    for node in &runs {
        let bounds = node.bounds().expect("bounds");
        assert!(
            bounds.x0 >= f64::from(origin.0) - 1.0,
            "inside the column: {bounds:?}"
        );
        assert!(bounds.x1 <= f64::from(SIZE[0]) + 1.0, "and the window");
        assert!(bounds.y1 > bounds.y0, "a row has height");
    }
    let first = runs[0].bounds().expect("bounds");
    assert!(
        (first.y0 - f64::from(origin.1)).abs() < 60.0,
        "the first exposed row is near the top of the document: {first:?}"
    );
}

#[test]
fn the_selection_names_runs_that_are_in_the_tree() {
    let mut driver = Driver::with_accesskit(article());
    driver.pass(Vec::new());
    let _ = driver.doc.execute(Command::MoveTo {
        pos: 3,
        extend: false,
    });
    let _ = driver.doc.execute(Command::MoveTo {
        pos: 9,
        extend: true,
    });
    driver.pass(Vec::new());

    let editor = editor_node(&driver);
    let selection = editor.text_selection().expect("a selection is reported");
    let all = nodes(&driver);
    for end in [&selection.anchor, &selection.focus] {
        let node = all.get(&end.node).expect("an end names a node in the tree");
        assert_eq!(node.role(), Role::TextRun);
        assert!(
            end.character_index <= node.character_lengths().len(),
            "and an index inside it"
        );
    }
    assert_eq!(
        selection.anchor.character_index, 2,
        "the anchor's character"
    );
    assert_eq!(selection.focus.character_index, 8, "and the focus's");
}

#[test]
fn a_caret_is_a_collapsed_selection() {
    let mut driver = Driver::with_accesskit(article());
    driver.pass(Vec::new());
    let editor = editor_node(&driver);
    let selection = editor.text_selection().expect("a selection is reported");
    assert_eq!(selection.anchor.node, selection.focus.node);
    assert_eq!(
        selection.anchor.character_index,
        selection.focus.character_index
    );
}

#[test]
fn a_table_cell_s_runs_announce_their_row_and_column() {
    let mut driver = Driver::with_accesskit(table_document());
    driver.pass(Vec::new());
    let runs = run_nodes(&driver);

    let described: Vec<String> = runs
        .iter()
        .filter_map(|node| node.description().map(str::to_owned))
        .collect();
    assert!(
        described
            .iter()
            .any(|d| d.starts_with("table, 3 rows, 3 columns, column header, row 1, column 1")),
        "the top-left header cell announces the table: {described:?}"
    );
    assert!(
        described.iter().any(|d| d == "row 2, column 3"),
        "and a body cell announces its place: {described:?}"
    );
    assert_eq!(
        described.len(),
        9,
        "one description per cell of a 3x3 table, not one per row"
    );

    let placed: Vec<(usize, usize)> = runs
        .iter()
        .filter(|node| node.description().is_some())
        .map(|node| {
            (
                node.row_index().expect("a row index"),
                node.column_index().expect("a column index"),
            )
        })
        .collect();
    assert!(placed.contains(&(0, 0)) && placed.contains(&(2, 2)));
    for node in &runs {
        if node.row_index().is_some() {
            assert_eq!(node.row_span(), Some(1));
            assert_eq!(node.column_span(), Some(1));
        }
    }
}

#[test]
fn the_marks_document_exposes_every_row() {
    let mut driver = Driver::with_accesskit(marks_document());
    driver.pass(Vec::new());
    let runs = run_nodes(&driver);
    assert!(runs.len() > 5, "the whole page is in the tree");

    let sentinel = proseframe::model::atoms::SENTINEL;
    for node in &runs {
        let value = node.value().unwrap_or_default();
        assert!(
            !value.contains(sentinel),
            "an inline atom is spoken, not left as its sentinel: {value:?}"
        );
    }
    assert!(
        runs.iter()
            .any(|node| node.value().unwrap_or_default().contains("the surveyor")),
        "an inline atom's fallback text is what is announced"
    );
}

#[test]
fn set_text_selection_moves_the_selection() {
    let mut driver = Driver::with_accesskit(Document::new());
    driver.pass(vec![egui::Event::Text("hello world".to_owned())]);
    driver.pass(Vec::new());

    let spans = driver.widget.a11y_runs().to_vec();
    let run = spans.first().expect("a run").clone();
    let request = ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node: driver.widget.a11y_node().expect("a node"),
        data: Some(ActionData::SetTextSelection(
            egui::accesskit::TextSelection {
                anchor: egui::accesskit::TextPosition {
                    node: run.node,
                    character_index: 0,
                },
                focus: egui::accesskit::TextPosition {
                    node: run.node,
                    character_index: 5,
                },
            },
        )),
    };
    driver.pass(vec![egui::Event::AccessKitActionRequest(request)]);
    assert_eq!(driver.selected(), "hello");
}

fn request(driver: &Driver, action: Action, data: ActionData) -> egui::Event {
    egui::Event::AccessKitActionRequest(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: driver.widget.a11y_node().expect("a node"),
        data: Some(data),
    })
}

fn select_start_of_first_run(driver: &Driver, to: usize) -> egui::Event {
    let run = driver.widget.a11y_runs()[0].clone();
    let at = |character_index| egui::accesskit::TextPosition {
        node: run.node,
        character_index,
    };
    request(
        driver,
        Action::SetTextSelection,
        ActionData::SetTextSelection(egui::accesskit::TextSelection {
            anchor: at(0),
            focus: at(to),
        }),
    )
}

#[test]
fn replacing_the_selected_text_edits_the_document() {
    let mut driver = Driver::with_accesskit(Document::new());
    driver.pass(vec![egui::Event::Text("hello world".to_owned())]);
    driver.pass(Vec::new());
    driver.pass(vec![select_start_of_first_run(&driver, 5)]);
    driver.pass(vec![request(
        &driver,
        Action::ReplaceSelectedText,
        ActionData::Value("goodbye".into()),
    )]);
    assert_eq!(driver.block_text(0), "goodbye world");
}

#[test]
fn setting_the_value_replaces_the_whole_text() {
    let mut driver = Driver::with_accesskit(Document::new());
    driver.pass(vec![egui::Event::Text("hello world".to_owned())]);
    driver.pass(Vec::new());
    driver.pass(vec![select_start_of_first_run(&driver, 5)]);
    driver.pass(vec![request(
        &driver,
        Action::SetValue,
        ActionData::Value("goodbye\nfor now".into()),
    )]);
    assert_eq!(driver.model(|doc| doc.block_count()), 2);
    assert_eq!(driver.block_text(0), "goodbye");
    assert_eq!(driver.block_text(1), "for now");
    assert!(driver.changed, "the value change is announced");
}

#[test]
fn a_view_that_takes_no_typing_refuses_assistive_edits_and_still_selects() {
    use proseframe::extension::InputOwner;
    for read_only in [true, false] {
        let mut driver = Driver::with_accesskit(Document::new());
        driver.pass(vec![egui::Event::Text("hello world".to_owned())]);
        driver.pass(Vec::new());
        assert!(editor_node(&driver).supports_action(Action::SetValue));
        if read_only {
            driver.doc.set_access(Access::ReadOnly).unwrap();
        } else {
            driver
                .widget
                .style_mut()
                .set_input_owner(InputOwner::Extensions);
        }
        driver.pass(Vec::new());
        let node = editor_node(&driver);
        for action in [Action::ReplaceSelectedText, Action::SetValue] {
            assert!(!node.supports_action(action), "{action:?} is offered");
        }
        assert!(node.supports_action(Action::SetTextSelection));

        driver.pass(vec![select_start_of_first_run(&driver, 5)]);
        assert_eq!(driver.selected(), "hello", "the selection moved");
        for action in [Action::ReplaceSelectedText, Action::SetValue] {
            driver.pass(vec![request(
                &driver,
                action,
                ActionData::Value("goodbye".into()),
            )]);
            assert_eq!(driver.block_text(0), "hello world", "{action:?}");
        }
    }
}

#[test]
fn an_action_this_widget_does_not_own_is_ignored() {
    let mut driver = Driver::with_accesskit(Document::new());
    driver.pass(vec![egui::Event::Text("hello world".to_owned())]);
    driver.pass(Vec::new());
    let before = driver.selected();

    let stranger = egui::Id::new("somebody-else").accesskit_id();
    driver.pass(vec![egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::ReplaceSelectedText,
        target_tree: TreeId::ROOT,
        target_node: stranger,
        data: Some(ActionData::Value("nope".into())),
    })]);
    assert_eq!(driver.block_text(0), "hello world");

    driver.pass(vec![egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node: driver.widget.a11y_node().expect("a node"),
        data: Some(ActionData::SetTextSelection(
            egui::accesskit::TextSelection {
                anchor: egui::accesskit::TextPosition {
                    node: stranger,
                    character_index: 0,
                },
                focus: egui::accesskit::TextPosition {
                    node: stranger,
                    character_index: 1,
                },
            },
        )),
    })]);
    assert_eq!(driver.selected(), before, "an unknown run moves nothing");
}

#[test]
fn a_read_only_view_is_still_a_text_input() {
    let mut driver = Driver::with_accesskit(article());
    driver
        .widget
        .style_mut()
        .set_input_owner(proseframe::extension::InputOwner::Extensions);
    driver.pass(Vec::new());
    let editor = editor_node(&driver);
    assert_eq!(editor.role(), Role::MultilineTextInput);
    assert!(editor.is_read_only());
    assert!(!run_nodes(&driver).is_empty());

    driver.doc.set_access(Access::ReadOnly).unwrap();
    driver.pass(Vec::new());
    assert_eq!(editor_node(&driver).role(), Role::Document);

    driver.doc.set_access(Access::Writable).unwrap();
    driver.widget.style_mut().set_text_input(false);
    driver.pass(Vec::new());
    assert_eq!(editor_node(&driver).role(), Role::Document);
}

#[test]
fn a_run_keeps_its_node_id_between_passes() {
    let mut driver = Driver::with_accesskit(article());
    driver.pass(Vec::new());
    let before: Vec<_> = driver.widget.a11y_runs().to_vec();
    driver.pass(vec![egui::Event::Text("x".to_owned())]);
    let after = driver.widget.a11y_runs();
    assert_eq!(before[0].node, after[0].node);
    let first = &driver.widget.a11y_text_runs()[0];
    assert_eq!(
        before[0].node,
        a11y::run_id(driver.widget.node_id().expect("an id"), first, 0).accesskit_id()
    );
}

fn node_with_text(driver: &Driver, value: &str) -> NodeId {
    let all = nodes(driver);
    let editor = driver.widget.a11y_node().expect("a pass has run");
    let found: Vec<NodeId> = all[&editor]
        .children()
        .iter()
        .copied()
        .filter(|id| all[id].value() == Some(value))
        .collect();
    assert_eq!(found.len(), 1, "one run reads {value:?}");
    found[0]
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn text_start(driver: &Driver, index: usize) -> usize {
    driver.model(|doc| doc.block(index).unwrap().range.start + 1)
}

#[test]
fn a_paragraph_keeps_its_node_while_the_user_adds_and_removes_blocks_above() {
    let mut driver = Driver::with_accesskit(paragraphs(&["alpha", "beta", "gamma"]));
    driver.pass(Vec::new());
    let gamma = node_with_text(&driver, "gamma");

    let start = text_start(&driver, 0);
    driver
        .widget
        .execute(Command::MoveTo {
            pos: start,
            extend: false,
        })
        .unwrap();
    driver.pass(vec![key(egui::Key::Enter)]);
    assert_eq!(driver.block_text(3), "gamma");
    assert_eq!(node_with_text(&driver, "gamma"), gamma);

    let start = text_start(&driver, 2);
    driver
        .widget
        .execute(Command::MoveTo {
            pos: start,
            extend: false,
        })
        .unwrap();
    driver.pass(vec![key(egui::Key::Backspace)]);
    assert_eq!(driver.block_text(1), "alphabeta");
    assert_eq!(driver.block_text(2), "gamma");
    assert_eq!(node_with_text(&driver, "gamma"), gamma);
}

#[test]
fn a_paragraph_keeps_its_node_while_a_peer_adds_and_removes_blocks_above() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut driver = Driver::with_accesskit(paragraphs(&["alpha", "beta", "gamma"]));
    driver.pass(Vec::new());
    let gamma = node_with_text(&driver, "gamma");

    let mut peer = driver.engine(|editor| editor.document_mut().fork().unwrap());
    peer.split_block(1, BlockType::Paragraph).unwrap();
    driver.engine(|editor| editor.merge(&mut peer).unwrap());
    driver.pass(Vec::new());
    assert_eq!(driver.block_text(3), "gamma");
    assert_eq!(node_with_text(&driver, "gamma"), gamma);

    let beta = peer.block(2).unwrap().range.start;
    peer.delete(beta..beta + 1).unwrap();
    driver.engine(|editor| editor.merge(&mut peer).unwrap());
    driver.pass(Vec::new());
    assert_eq!(driver.block_text(1), "alphabeta");
    assert_eq!(driver.block_text(2), "gamma");
    assert_eq!(node_with_text(&driver, "gamma"), gamma);
}

#[test]
fn nothing_is_built_when_no_screen_reader_is_attached() {
    let (doc, _) = long_document(120);
    let mut driver = Driver::new(doc);
    driver.pass(vec![egui::Event::Text("x".to_owned())]);
    assert!(driver.tree.is_none());
    assert!(driver.widget.a11y_runs().is_empty());
    assert_eq!(
        driver.widget.layout().spoken_blocks_built(),
        0,
        "no block far from the screen is read"
    );
    assert!(driver.block_text(0).starts_with('x'));
}

#[test]
fn a_named_inline_is_a_node_over_the_run_of_its_characters() {
    use proseframe::document::Feature;
    use proseframe::extension::inline::{InlineKind, InlineNodeInfo, InlineNodeView, InlineRole};
    use proseframe::model::{InlineSpec, Schema};

    struct Cite;
    impl InlineNodeView for Cite {
        fn accessible_name(&self, node: &InlineNodeInfo<'_>, doc: &Document) -> Option<String> {
            let InlineKind::Container(container) = node.kind else {
                return None;
            };
            Some(format!("Citation: {}", doc.text_range(container.content())))
        }
        fn accessible_role(&self, _: &InlineNodeInfo<'_>, _: &Document) -> InlineRole {
            InlineRole::BibliographyReference
        }
    }

    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("cite").content("text*").unwrap())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "as shown Desmond 2016 here").unwrap();
    doc.wrap_inline(10..22, "cite", &Default::default())
        .unwrap();
    doc.take_changes();
    let mut driver = Driver::with_accesskit(doc);
    driver
        .doc
        .add_feature(Feature::new("cite").inline_view("cite", Cite))
        .unwrap();
    driver.pass(Vec::new());

    let all = nodes(&driver);
    let editor = editor_node(&driver);
    let children: Vec<&Node> = editor.children().iter().map(|id| &all[id]).collect();
    let roles: Vec<Role> = children.iter().map(|node| node.role()).collect();
    assert_eq!(roles, [Role::TextRun, Role::DocBiblioRef, Role::TextRun]);

    let cite_id = editor.children()[1];
    let cite = &all[&cite_id];
    assert_eq!(cite.label(), Some("Citation: Desmond 2016"));
    assert_eq!(cite.children().len(), 1);
    let run = &all[&cite.children()[0]];
    assert_eq!(run.role(), Role::TextRun);
    assert!(
        run.value().unwrap_or_default().contains("Desmond 2016"),
        "{:?}",
        run.value()
    );
    let bounds = cite.bounds().expect("bounds");
    assert_eq!(Some(bounds), run.bounds());
    assert!(bounds.width() > 0.0);
    let before = children[0].bounds().expect("bounds");
    let after = children[2].bounds().expect("bounds");
    assert_eq!(before.x1, bounds.x0);
    assert_eq!(bounds.x1, after.x0);

    let node = cite.children()[0];
    assert!(
        driver
            .widget
            .a11y_runs()
            .iter()
            .any(|span| span.node == node)
    );
    let at = |character_index| egui::accesskit::TextPosition {
        node,
        character_index,
    };
    driver.pass(vec![request(
        &driver,
        Action::SetTextSelection,
        ActionData::SetTextSelection(egui::accesskit::TextSelection {
            anchor: at(1),
            focus: at(8),
        }),
    )]);
    assert_eq!(driver.selected(), "Desmond");
}

fn long_paragraph() -> String {
    "Vitae cillum nisi ex, ipsum esse, laboris nostrud proident tempor. ".repeat(6)
}

fn long_document(count: usize) -> (Document, String) {
    let texts: Vec<String> = (0..count)
        .map(|i| format!("Speaker {i}: {}", long_paragraph()))
        .collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    (paragraphs(&refs), texts.join("\n"))
}

fn consumer_tree(driver: &Driver) -> accesskit_consumer::Tree {
    let update = driver.tree.clone().expect("a tree");
    assert!(update.tree.is_some(), "each pass sends the whole tree");
    accesskit_consumer::Tree::new(update, true)
}

fn editor_in<'a>(
    tree: &'a accesskit_consumer::Tree,
    driver: &Driver,
) -> accesskit_consumer::Node<'a> {
    let id = driver.widget.a11y_node().expect("a pass has run");
    tree.state()
        .node_by_tree_local_id(id, TreeId::ROOT)
        .expect("the editor's node")
}

#[test]
fn the_platform_reads_blocks_as_paragraphs_and_rows_as_lines() {
    let long = long_paragraph();
    let mut driver = Driver::with_accesskit(paragraphs(&[
        "Speaker A: lorem.",
        &long,
        "Speaker B: ipsum.",
    ]));
    driver.pass(Vec::new());
    let tree = consumer_tree(&driver);
    let editor = editor_in(&tree, &driver);
    assert!(editor.supports_text_ranges());
    let text = editor.document_range().text();
    assert_eq!(
        text,
        format!("Speaker A: lorem.\n{long}\nSpeaker B: ipsum.")
    );

    let mut lines = Vec::new();
    while let Some(line) = editor.line_range_from_index(lines.len()) {
        lines.push(line.text());
        if line.end().is_document_end() {
            break;
        }
    }
    let rows = driver.widget.a11y_text_runs().len();
    assert!(rows >= 5, "the long paragraph wraps: {lines:?}");
    assert_eq!(lines.len(), rows, "{lines:?}");
    assert_eq!(lines.concat(), text);
    assert_eq!(lines[0], "Speaker A: lorem.\n");
    assert_eq!(lines.last().unwrap(), "Speaker B: ipsum.");
    let breaks = lines.iter().filter(|line| line.ends_with('\n')).count();
    assert_eq!(breaks, 2, "a newline at each block's end only: {lines:?}");

    let start = editor.document_start();
    let first = start.forward_to_paragraph_end();
    let mut range = start.to_degenerate_range();
    range.set_end(first);
    assert_eq!(range.text(), "Speaker A: lorem.\n");
    let second = first.forward_to_paragraph_end();
    let mut range = first.to_degenerate_range();
    range.set_end(second);
    assert_eq!(range.text(), format!("{long}\n"));
    assert!(second.is_paragraph_start() || second.biased_to_start().is_paragraph_start());
    assert!(second.forward_to_paragraph_end().is_document_end());
}

#[test]
fn the_platform_reads_the_text_that_is_not_laid_out() {
    let (doc, text) = long_document(120);
    let mut driver = Driver::with_accesskit(doc);
    driver.pass(Vec::new());
    let tree = consumer_tree(&driver);
    let editor = editor_in(&tree, &driver);
    let whole = editor.document_range();
    assert_eq!(whole.text(), text);
    assert_eq!(editor.value().as_deref(), Some(text.as_str()));

    assert!(whole.bounding_boxes().is_empty());
    let first = editor.line_range_from_index(0).unwrap();
    assert_eq!(first.bounding_boxes().len(), 1);

    let end = editor.document_end();
    let mut last = end.backward_to_line_start().to_degenerate_range();
    last.set_end(end);
    let paragraph = format!("Speaker 119: {}", long_paragraph());
    assert_eq!(last.text(), paragraph, "the last paragraph is one line");
    assert!(last.bounding_boxes().is_empty());
    let n = text.chars().count();
    let mut part = editor
        .text_position_from_global_usv_index(n - 10)
        .unwrap()
        .to_degenerate_range();
    part.set_end(editor.text_position_from_global_usv_index(n - 5).unwrap());
    assert_eq!(part.text(), text[text.len() - 10..text.len() - 5]);
    assert!(part.bounding_boxes().is_empty());
}

#[test]
fn the_editors_value_is_the_text_the_platform_reads() {
    let mut driver = Driver::with_accesskit(paragraphs(&["alpha", "beta"]));
    driver.pass(Vec::new());
    let tree = consumer_tree(&driver);
    let editor = editor_in(&tree, &driver);
    assert_eq!(editor.value().as_deref(), Some("alpha\nbeta"));
    assert_eq!(editor.document_range().text(), "alpha\nbeta");
}

#[test]
fn a_selection_across_blocks_round_trips_through_the_platform() {
    let mut driver =
        Driver::with_accesskit(paragraphs(&["Speaker A: lorem.", "Speaker B: ipsum."]));
    driver.pass(Vec::new());
    let (anchor, focus) = {
        let tree = consumer_tree(&driver);
        let editor = editor_in(&tree, &driver);
        let anchor = editor.text_position_from_global_usv_index(11).unwrap();
        let focus = editor.text_position_from_global_usv_index(27).unwrap();
        let mut range = anchor.to_degenerate_range();
        range.set_end(focus);
        assert_eq!(range.text(), "lorem.\nSpeaker B");
        (anchor.to_raw(), focus.to_raw())
    };
    driver.pass(vec![request(
        &driver,
        Action::SetTextSelection,
        ActionData::SetTextSelection(egui::accesskit::TextSelection { anchor, focus }),
    )]);
    driver.pass(Vec::new());
    let range = driver.engine(|editor| editor.selection().range());
    assert_eq!(
        (range.start, range.end),
        (text_start(&driver, 0) + 11, text_start(&driver, 1) + 9),
        "from \"lorem.\" to \"Speaker B\""
    );
    let tree = consumer_tree(&driver);
    let editor = editor_in(&tree, &driver);
    assert_eq!(editor.text_selection().unwrap().text(), "lorem.\nSpeaker B");
}

#[test]
fn an_empty_paragraph_is_a_line_with_a_place() {
    let mut driver = Driver::with_accesskit(paragraphs(&["ab", "", "cd"]));
    driver.pass(Vec::new());
    let tree = consumer_tree(&driver);
    let editor = editor_in(&tree, &driver);
    assert_eq!(editor.document_range().text(), "ab\n\ncd");
    let empty = editor.line_range_from_index(1).expect("the empty line");
    assert_eq!(empty.text(), "\n");
    let boxes = empty.bounding_boxes();
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    let first = editor.line_range_from_index(0).unwrap().bounding_boxes()[0];
    assert!(boxes[0].height() > 0.0, "{boxes:?}");
    assert!(
        boxes[0].y0 >= first.y1,
        "below the first line: {boxes:?} {first:?}"
    );
}

#[test]
fn scroll_into_view_on_a_run_lays_its_block_out() {
    let (doc, _) = long_document(120);
    let mut driver = Driver::with_accesskit(doc);
    driver.pass(Vec::new());
    let last = |driver: &Driver| {
        run_nodes(driver)
            .into_iter()
            .find(|node| node.value().is_some_and(|v| v.starts_with("Speaker 119:")))
            .expect("the last block's first run")
    };
    let far = last(&driver);
    assert!(far.bounds().is_none());
    let node = driver
        .widget
        .a11y_runs()
        .iter()
        .map(|span| span.node)
        .find(|&id| nodes(&driver)[&id].value() == far.value())
        .expect("a run the widget maps actions from");
    driver.pass(vec![egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::ScrollIntoView,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    })]);
    driver.pass(Vec::new());
    assert!(last(&driver).bounds().is_some());
}
