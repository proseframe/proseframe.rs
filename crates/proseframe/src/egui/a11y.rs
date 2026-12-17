//! AccessKit's half of the accessibility bridge, in egui: the view's tree
//! ([`crate::adapter::front_end::View::accessibility`]) placed under the
//! widget's own node, and an incoming action named back to the view by
//! the keys of that tree.

use std::collections::HashMap;

use crate::tree::{Tree, TreeNode};
use crate::view::a11y::TextRunNode;
use crate::view::seam::A11yAction;
use egui::accesskit;

/// A run node as the widget remembers it between passes: the platform
/// node id of one run, in the order the runs were built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunSpan {
    /// The AccessKit node id.
    pub node: accesskit::NodeId,
}

crate::model::pub_for_internals_item! {
    pub fn run_id(widget: egui::Id, run: &TextRunNode, chunk: usize) -> egui::Id {
        widget.with(crate::view::seam::run_key(run, chunk))
    }
}

pub(crate) fn spans(widget: egui::Id, runs: &[TextRunNode]) -> Vec<RunSpan> {
    runs.iter()
        .map(|run| RunSpan {
            node: run_id(widget, run, run.chunk).accesskit_id(),
        })
        .collect()
}

pub(crate) fn active(ctx: &egui::Context, widget: egui::Id) -> bool {
    ctx.accesskit_node_builder(widget, |_| ()).is_some()
}

fn merge_root(node: &mut accesskit::Node, root: &accesskit::Node, label: Option<&str>) {
    node.set_role(root.role());
    if let Some(label) = label {
        node.set_label(label);
    }
    if let Some(placeholder) = root.placeholder() {
        node.set_placeholder(placeholder);
    }
    if root.is_read_only() {
        node.set_read_only();
    }
    for &action in crate::tree::root_actions(true) {
        if root.supports_action(action) {
            node.add_action(action);
        }
    }
    if let Some(value) = root.value() {
        node.set_value(value);
    }
    if let Some(selection) = root.text_selection() {
        node.set_text_selection(*selection);
    }
}

pub(crate) fn push_tree(
    ui: &mut egui::Ui,
    widget: egui::Id,
    tree: &Tree,
    label: Option<&str>,
) -> bool {
    let ctx = ui.ctx().clone();
    let built = ctx.accesskit_node_builder(widget, |node| merge_root(node, &tree.root, label));
    if built.is_none() {
        return false;
    }
    let nodes: HashMap<accesskit::NodeId, &TreeNode> =
        tree.nodes.iter().map(|node| (node.id, node)).collect();
    for child in tree.root.children() {
        push_child(ui, widget, widget, *child, &nodes);
    }
    true
}

fn push_child(
    ui: &mut egui::Ui,
    widget: egui::Id,
    parent: egui::Id,
    child: accesskit::NodeId,
    nodes: &HashMap<accesskit::NodeId, &TreeNode>,
) {
    let Some(node) = nodes.get(&child) else {
        return;
    };
    let id = widget.with(node.key);
    let bounds = node.node.bounds().map_or(egui::Rect::ZERO, |b| {
        egui::Rect::from_min_max(
            egui::pos2(b.x0 as f32, b.y0 as f32),
            egui::pos2(b.x1 as f32, b.y1 as f32),
        )
    });
    drop(
        ui.new_child(
            egui::UiBuilder::new()
                .id(id)
                .accessibility_parent(parent)
                .sense(egui::Sense::empty())
                .max_rect(bounds)
                .invisible(),
        ),
    );
    for grandchild in node.node.children() {
        push_child(ui, widget, id, *grandchild, nodes);
    }
    ui.ctx()
        .accesskit_node_builder(id, |built| *built = node.node.clone());
}

pub(crate) fn action<'a>(
    request: &'a accesskit::ActionRequest,
    keys: &[(accesskit::NodeId, u64)],
) -> Option<A11yAction<'a>> {
    crate::tree::action(
        request.action,
        request.data.as_ref(),
        Some(request.target_node),
        keys,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(block: usize, block_key: u64, row: usize) -> TextRunNode {
        TextRunNode {
            block,
            block_key,
            row,
            chunk: 0,
            chunks_in_row: 2,
            char_start: 0,
            char_len: 0,
            value: String::new(),
            character_lengths: Vec::new(),
            word_starts: Vec::new(),
            geometry: None,
            table: None,
            marker: None,
            drawn: Vec::new(),
            right_to_left: false,
            ends_paragraph: false,
        }
    }

    #[test]
    fn a_runs_node_id_follows_its_block_not_its_index() {
        let widget = egui::Id::new("editor");
        let id = run_id(widget, &run(4, 9, 1), 0);
        assert_eq!(id, run_id(widget, &run(4, 9, 1), 0));
        assert_eq!(id, run_id(widget, &run(5, 9, 1), 0), "the index moved");
        assert_ne!(id, run_id(widget, &run(4, 10, 1), 0), "another block");
        assert_ne!(id, run_id(widget, &run(4, 9, 0), 0));
        assert_ne!(id, run_id(widget, &run(4, 9, 1), 1));
        assert_ne!(id, run_id(egui::Id::new("other"), &run(4, 9, 1), 0));
    }
}
