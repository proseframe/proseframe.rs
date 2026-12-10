//! AccessKit's half of the accessibility bridge, in egui: the view's tree
//! ([`crate::adapter::front_end::View::accessibility`]) placed under the
//! widget's own node, and an incoming action named back to the view by
//! the keys of that tree.
//!
//! The derivation — every visual row of every laid-out block as a
//! [`TextRunNode`] with its value, per-character byte lengths, positions,
//! widths and word starts, chunked at 255 characters, with a table cell's
//! position on the runs that are in one — and the AccessKit nodes built
//! from it are neutral: [`crate::adapter::front_end::a11y`] and the view's
//! tree. What is here is egui.
//!
//! # Where the nodes go, and why it costs a `Ui` each
//!
//! egui builds one AccessKit tree per pass. A widget adds to it with
//! [`egui::Context::accesskit_node_builder`], which takes an
//! [`egui::Id`] and hands back the node for it — creating it, on first
//! use, as a child of *whatever the parenting table says*. That table is
//! written by `Context::register_accesskit_parent`, which is
//! `pub(crate)`: egui's own `TextEdit` calls it directly to hang its text
//! runs off itself, and a widget outside the crate cannot. A node created
//! with no entry in it becomes a child of the **root window node**, which
//! is not where a text run may live — `accesskit_consumer` answers
//! `supports_text_ranges` from a text input's own `TextRun` children, and
//! without it a screen reader reads no selection at all.
//!
//! The one public door to that table is
//! [`egui::UiBuilder::accessibility_parent`]. So each run is given an
//! invisible, zero-sense child [`egui::Ui`] whose id is the run's, whose
//! accessibility parent is the widget's, and whose node this module then
//! overwrites with the view's [`accesskit::Role::TextRun`] node. The tree comes out the
//! right shape — the widget's node with one `TextRun` child per visual
//! row, and a named inline's node over the runs of its characters
//! ([`crate::view::a11y::InlineA11yNode`], whose `Ui` is those runs' accessibility parent) —
//! at the cost of one `Ui` per node per pass, and only while a screen
//! reader is attached.
//!
//! # Stable ids
//!
//! A run's id is the widget's id salted with the block's key across
//! edits, the row and the chunk (`run_id`), so the node for the second
//! row of a paragraph is the same node from pass to pass however the
//! document scrolls, and while blocks above it are added or removed, by
//! the user or by a peer. AccessKit needs that: a node's first appearance
//! produces no event, so ids that churned would mean a selection change
//! that is never announced, and an id keyed on the block's index would go
//! on to carry another paragraph's text.
//!
//! # Coordinates
//!
//! A [`TextRunNode`]'s `bounds` are in **window** coordinates, which for
//! egui means screen coordinates in *points*: egui gives the AccessKit
//! root node a `scale(pixels_per_point)` transform and the platform
//! adapter applies it. So the derivation is called with block origins
//! that already have the widget's origin added, and nothing is scaled
//! here.

use std::collections::HashMap;

use crate::tree::{Tree, TreeNode};
use crate::view::a11y::TextRunNode;
use crate::view::seam::A11yAction;
use egui::accesskit::{self, Action, ActionData};

/// A run node as the widget remembers it between passes: the platform
/// node id of one run, in the order the runs were built.
///
/// The document range is not repeated here. An incoming action names a
/// node, the widget turns that into the view's key for the run, and the
/// view turns the key and the character offset into a document
/// position: the node ids are the only part of the mapping that is a
/// front end's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunSpan {
    /// The AccessKit node id.
    pub node: accesskit::NodeId,
}

crate::model::pub_for_internals_item! {
    /// The stable [`egui::Id`] of the node for `chunk` of `run`'s row: built
    /// from the block's key across edits ([`TextRunNode::block_key`]), not
    /// its index, so it keeps naming the same text while blocks above it are
    /// added or removed.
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
    for action in [
        Action::SetTextSelection,
        Action::ReplaceSelectedText,
        Action::SetValue,
    ] {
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
    let key =
        |node: accesskit::NodeId| keys.iter().find(|(id, _)| *id == node).map(|(_, key)| *key);
    match (&request.action, &request.data) {
        (Action::ScrollIntoView, _) => Some(A11yAction::ScrollIntoView(key(request.target_node)?)),
        (Action::SetTextSelection, Some(ActionData::SetTextSelection(selection))) => {
            Some(A11yAction::SetSelection {
                anchor: (
                    key(selection.anchor.node)?,
                    selection.anchor.character_index,
                ),
                focus: (key(selection.focus.node)?, selection.focus.character_index),
            })
        }
        (Action::ReplaceSelectedText, Some(ActionData::Value(text))) => {
            Some(A11yAction::ReplaceSelection(text))
        }
        (Action::SetValue, Some(ActionData::Value(text))) => Some(A11yAction::SetValue(text)),
        _ => None,
    }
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
