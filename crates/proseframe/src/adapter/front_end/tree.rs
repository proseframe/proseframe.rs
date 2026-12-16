use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use accesskit::{Action, ActionData, Node, NodeId, Role, TextPosition, TextSelection};

use crate::adapter::front_end::{A11yAction, Accessible, View};
use crate::view::a11y::{A11yChild, InlineA11yNode, RunPosition, TextRunNode};
use crate::view::accessible::{A11yNode, A11ySnapshot};
use crate::view::inline::InlineRole;
use crate::view::layout::Rect;
use crate::view::seam::run_key;

/// The view's accessibility tree for one frame, as AccessKit nodes:
/// the editor's own node and the nodes below it.
#[derive(Debug, Clone)]
pub struct Tree {
    /// The editor's node: its role, label, value, text selection and
    /// actions. Its children are the top-level nodes' ids. Merge it
    /// into the node the toolkit keeps for the view.
    pub root: Node,
    /// Every other node, in no particular order: a text run per row of
    /// laid-out text (and per line of the rest), and a group per inline
    /// element a view names. Each says whose child it is.
    pub nodes: Vec<TreeNode>,
}

/// One node of a [`Tree`] below the editor's own.
#[derive(Debug, Clone)]
pub struct TreeNode {
    /// The view's key for it, the same from frame to frame while its
    /// text is where it was: what [`crate::adapter::front_end::A11yAction`] names it
    /// by.
    pub key: u64,
    /// The key of the node it is a child of; `None` for a child of the
    /// editor's node.
    pub parent: Option<u64>,
    /// Its id, from the function the toolkit passed.
    pub id: NodeId,
    /// The node.
    pub node: Node,
}

fn tree(
    snapshot: &A11ySnapshot,
    document: A11yNode,
    placeholder: Option<&str>,
    label: &str,
    scale: f32,
    id: &dyn Fn(u64) -> NodeId,
) -> Tree {
    let run_id = |run: &TextRunNode, chunk: usize| id(run_key(run, chunk));
    let child_key = |child: &A11yChild| match *child {
        A11yChild::Run(i) => run_key(&snapshot.runs[i], snapshot.runs[i].chunk),
        A11yChild::Inline(i) => inline_key(&snapshot.inlines[i]),
    };
    let mut root = Node::new(if document.text_input {
        Role::MultilineTextInput
    } else {
        Role::Document
    });
    root.set_label(label);
    if let Some(placeholder) = placeholder {
        root.set_placeholder(placeholder);
    }
    if document.read_only {
        root.set_read_only();
    }
    for &action in root_actions(document.accepts_edits) {
        root.add_action(action);
    }
    let text = snapshot.text();
    if document.text_input && !text.is_empty() {
        root.set_value(text);
    }
    if let Some((anchor, focus)) = snapshot.selection {
        let at = |p: RunPosition| {
            let run = &snapshot.runs[p.run];
            TextPosition {
                node: run_id(run, run.chunk),
                character_index: p.character_index,
            }
        };
        root.set_text_selection(TextSelection {
            anchor: at(anchor),
            focus: at(focus),
        });
    }
    root.set_children(
        snapshot
            .children
            .iter()
            .map(|child| id(child_key(child)))
            .collect::<Vec<NodeId>>(),
    );

    let mut parent_of: Vec<(u64, u64)> = Vec::new();
    for inline in &snapshot.inlines {
        for child in &inline.children {
            parent_of.push((child_key(child), inline_key(inline)));
        }
    }
    let parent = |key: u64| {
        parent_of
            .iter()
            .find(|(child, _)| *child == key)
            .map(|(_, parent)| *parent)
    };

    let mut nodes = Vec::with_capacity(snapshot.runs.len() + snapshot.inlines.len());
    for run in &snapshot.runs {
        let mut node = Node::new(Role::TextRun);
        set_text_run_properties(&mut node, run, |chunk| run_id(run, chunk), scale);
        let key = run_key(run, run.chunk);
        nodes.push(TreeNode {
            key,
            parent: parent(key),
            id: id(key),
            node,
        });
    }
    for inline in &snapshot.inlines {
        let mut node = Node::new(Role::Group);
        set_inline_properties(&mut node, inline, |child| id(child_key(child)), scale);
        let key = inline_key(inline);
        nodes.push(TreeNode {
            key,
            parent: parent(key),
            id: id(key),
            node,
        });
    }
    Tree { root, nodes }
}

fn set_text_run_properties(
    node: &mut Node,
    run: &TextRunNode,
    chunk_id: impl Fn(usize) -> NodeId,
    scale: f32,
) {
    node.set_role(Role::TextRun);
    node.set_text_direction(if run.right_to_left {
        accesskit::TextDirection::RightToLeft
    } else {
        accesskit::TextDirection::LeftToRight
    });
    node.set_value(run.value.clone());
    node.set_character_lengths(run.character_lengths.clone());
    node.set_word_starts(run.word_starts.clone());
    match &run.geometry {
        Some(geometry) => {
            node.set_character_positions(
                geometry
                    .character_positions
                    .iter()
                    .map(|x| x * scale)
                    .collect::<Vec<f32>>(),
            );
            node.set_character_widths(
                geometry
                    .character_widths
                    .iter()
                    .map(|w| w * scale)
                    .collect::<Vec<f32>>(),
            );
            node.set_bounds(node_rect(geometry.bounds, scale));
        }
        None => {
            node.clear_character_positions();
            node.clear_character_widths();
            node.clear_bounds();
        }
    }
    if let Some(table) = &run.table {
        node.set_row_index(table.row);
        node.set_column_index(table.column);
        node.set_row_span(table.row_span);
        node.set_column_span(table.column_span);
    }
    let described: Vec<&str> = run
        .marker
        .iter()
        .chain(
            run.table
                .as_ref()
                .and_then(|table| table.description.as_ref()),
        )
        .map(String::as_str)
        .collect();
    if !described.is_empty() {
        node.set_description(described.join(", "));
    }
    if run.chunk > 0 {
        node.set_previous_on_line(chunk_id(run.chunk - 1));
    }
    if run.chunk + 1 < run.chunks_in_row {
        node.set_next_on_line(chunk_id(run.chunk + 1));
    }
}

fn set_inline_properties(
    node: &mut Node,
    inline: &InlineA11yNode,
    child_id: impl Fn(&A11yChild) -> NodeId,
    scale: f32,
) {
    node.set_role(match inline.role {
        InlineRole::Group => Role::Group,
        InlineRole::BibliographyReference => Role::DocBiblioRef,
        InlineRole::NoteReference => Role::DocNoteRef,
    });
    node.set_label(inline.name.clone());
    match inline.bounds {
        Some(bounds) => node.set_bounds(node_rect(bounds, scale)),
        None => node.clear_bounds(),
    }
    node.set_children(
        inline
            .children
            .iter()
            .map(child_id)
            .collect::<Vec<NodeId>>(),
    );
}

pub(crate) fn root_actions(accepts_edits: bool) -> &'static [Action] {
    if accepts_edits {
        &[
            Action::SetTextSelection,
            Action::ReplaceSelectedText,
            Action::SetValue,
        ]
    } else {
        &[Action::SetTextSelection]
    }
}

pub(crate) fn action<'a>(
    action: Action,
    data: Option<&'a ActionData>,
    target: Option<NodeId>,
    keys: &[(NodeId, u64)],
) -> Option<A11yAction<'a>> {
    let key = |node: NodeId| keys.iter().find(|(id, _)| *id == node).map(|(_, key)| *key);
    match (action, data) {
        (Action::ScrollIntoView, _) => Some(A11yAction::ScrollIntoView(key(target?)?)),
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

fn node_rect(rect: Rect, scale: f32) -> accesskit::Rect {
    let side = |v: f32| f64::from(v * scale);
    accesskit::Rect {
        x0: side(rect.x),
        y0: side(rect.y),
        x1: side(rect.right()),
        y1: side(rect.bottom()),
    }
}

fn inline_key(inline: &InlineA11yNode) -> u64 {
    let mut hasher = DefaultHasher::new();
    ("proseframe-inline", &inline.id).hash(&mut hasher);
    hasher.finish()
}

impl View {
    /// The last snapshot's accessibility tree, as AccessKit nodes: the
    /// editor's node labeled `label`, and a node below it per run and per
    /// named inline, each with the id `id` gives its key. Bounds are
    /// multiplied by `scale` (physical pixels, for a toolkit whose tree
    /// is in them). `None` before a frame took a snapshot. With `egui` or
    /// `gpui-crates`, whose AccessKit it builds in.
    pub fn accessibility(
        &self,
        label: &str,
        scale: f32,
        id: &dyn Fn(u64) -> NodeId,
    ) -> Option<Tree> {
        self.seam
            .accessible
            .as_ref()
            .map(|accessible| accessible.tree(label, scale, id))
    }
}

impl Accessible {
    /// The tree for this snapshot, as [`View::accessibility`] builds it.
    /// With `egui` or `gpui-crates`.
    pub fn tree(&self, label: &str, scale: f32, id: &dyn Fn(u64) -> NodeId) -> Tree {
        tree(
            &self.snapshot,
            self.node,
            self.placeholder.as_deref(),
            label,
            scale,
            id,
        )
    }
}
