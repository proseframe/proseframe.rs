use crate::egui::common;
use crate::support::paragraphs;

use std::collections::HashMap;

use common::{Driver, SIZE, article};
use egui::accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId};
use proseframe::egui::a11y;
use proseframe::model::Document;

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
fn the_widget_sends_the_views_tree_with_its_runs_where_they_are_on_screen() {
    let mut driver = Driver::with_accesskit(article());
    driver.pass(Vec::new());
    let editor = editor_node(&driver);
    assert_eq!(editor.role(), Role::MultilineTextInput);
    let runs = run_nodes(&driver);
    assert_eq!(runs.len(), editor.children().len());
    assert_eq!(runs.len(), driver.widget.a11y_text_runs().len());
    let origin = driver.widget.origin();
    for node in laid_run_nodes(&driver) {
        let bounds = node.bounds().expect("bounds");
        assert!(bounds.x0 >= f64::from(origin.0) - 1.0, "{bounds:?}");
        assert!(bounds.x1 <= f64::from(SIZE[0]) + 1.0 && bounds.y1 > bounds.y0);
    }
}

#[test]
fn an_assistive_selection_replacement_or_value_reaches_the_document() {
    type Check = fn(&Driver);
    let cases: [(Option<(Action, &str)>, Check); 3] = [
        (None, |d| assert_eq!(d.selected(), "hello")),
        (Some((Action::ReplaceSelectedText, "goodbye")), |d| {
            assert_eq!(d.block_text(0), "goodbye world")
        }),
        (Some((Action::SetValue, "goodbye\nfor now")), |d| {
            assert_eq!(d.model(|doc| doc.block_count()), 2);
            assert_eq!(d.block_text(1), "for now");
            assert!(d.changed, "the value change is announced");
        }),
    ];
    for (action, check) in cases {
        let mut driver = Driver::with_accesskit(Document::new());
        driver.pass(vec![egui::Event::Text("hello world".to_owned())]);
        driver.pass(Vec::new());
        driver.pass(vec![select_start_of_first_run(&driver, 5)]);
        if let Some((action, value)) = action {
            driver.pass(vec![request(
                &driver,
                action,
                ActionData::Value(value.into()),
            )]);
        }
        check(&driver);
    }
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
        (
            driver.model(|doc| doc.block(0).unwrap().range.start) + 12,
            driver.model(|doc| doc.block(1).unwrap().range.start) + 10,
        ),
        "from \"lorem.\" to \"Speaker B\""
    );
    let tree = consumer_tree(&driver);
    let editor = editor_in(&tree, &driver);
    assert_eq!(editor.text_selection().unwrap().text(), "lorem.\nSpeaker B");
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
