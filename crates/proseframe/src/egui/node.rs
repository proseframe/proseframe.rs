use std::collections::HashMap;
use std::rc::Rc;

use crate::view::node::{ExposedNode, HostedFocus, NodeInfo, NodeView};
use crate::view::typography::Typography;

use super::EditorWidget;

/// A node view that can also show egui widgets in its node: a code
/// block's copy button, a callout's menu, a task's checkbox, a field in a
/// card's footer. Registered with [`WidgetNodes::set_node_view`](crate::egui::WidgetNodes::set_node_view) by a
/// container or block type name, it keeps room around its node and paints
/// under and over its text as any [`NodeView`] does. [`EguiNodeView::ui`]
/// defaults to showing nothing, so a view that only keeps room and paints
/// implements this trait with an empty body.
///
/// # Where the `Ui` is, and when
///
/// [`EguiNodeView::ui`] is called once per exposed node per pass, after the
/// editor has painted its text and every extension layer, with a child
/// `Ui` whose `max_rect` is the node's frame in screen space, clipped to
/// the editor. It scrolls with the text, follows the motion of hiding and
/// showing (the `reflow` feature), and only the nodes the frame exposes
/// ([`crate::extension::frame::Prepared::nodes`]) get one. The child `Ui`'s id
/// is salted with the node, so a widget's state stays with its node from
/// pass to pass while the node's first block stays.
///
/// # The pointer
///
/// A widget in the child `Ui` is registered after the editor's own
/// response, so egui's hit test puts it on top. The editor takes a press,
/// or treats a move as inside it, only where egui would not give the
/// pointer to a widget shown in a node: a button that senses clicks takes
/// the press from the text under it, while a region that only senses
/// hover lets the text under it take clicks and drags. egui hit-tests
/// against the previous pass's widgets, so a widget takes the pointer from
/// the second pass it is shown on.
///
/// egui's `hovered()` stops at the topmost widget that senses clicks or
/// drags: a region under a button, or under an editor nested in the node,
/// is not hovered while the pointer is over that widget. A card that
/// stays lit over its own controls and fields reads `contains_pointer()`
/// on its full-frame region instead, which is true wherever the pointer
/// is inside it.
///
/// # An editor in a node
///
/// An [`EditorWidget`] shown in a node's `Ui` is an ordinary editor over its
/// own document, and egui already gives keys only to the widget with
/// focus, so nothing it passes on reaches the outer editor. When the
/// keyboard moves from the outer editor to a widget shown in one of its
/// nodes, and back, `EditorWidget::take_hosted_focus` says so; the outer
/// selection is kept meanwhile, drawn as an unfocused editor draws it.
pub trait EguiNodeView: NodeView {
    /// Show the node's widgets in `ui`, a child `Ui` whose `max_rect` is
    /// `frame`: the node's whole frame in screen space, insets included.
    /// `node` carries the same frame in document space, its text frame,
    /// whether it is selected, how opaque it is drawn and its first and
    /// last rows. Called once per exposed node per pass.
    ///
    /// While the motion of hiding and showing fades the node
    /// ([`NodeInfo::opacity`] below 1), the widgets fade their own ink by
    /// that opacity (`ui.multiply_opacity`).
    fn ui(&self, node: &NodeInfo<'_>, ui: &mut egui::Ui, frame: egui::Rect) {
        let _ = (node, ui, frame);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FocusPlace {
    View,
    Hosted,
    #[default]
    Elsewhere,
}

#[derive(Default)]
pub(super) struct Hosting {
    views: HashMap<String, Rc<dyn EguiNodeView>>,
    frames: Vec<egui::Rect>,
    pub(super) nodes: Vec<ExposedNode>,
    place: FocusPlace,
    changes: Vec<HostedFocus>,
}

impl std::fmt::Debug for Hosting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hosting")
            .field("views", &self.views.keys().collect::<Vec<_>>())
            .field("frames", &self.frames)
            .field("place", &self.place)
            .finish_non_exhaustive()
    }
}

impl Hosting {
    pub(super) fn takes(&self, ctx: &egui::Context, own: egui::Id, point: egui::Pos2) -> bool {
        if !self.frames.iter().any(|frame| frame.contains(point)) {
            return false;
        }
        let hits = ctx.viewport(|viewport| viewport.hits.clone());
        [hits.click, hits.drag]
            .into_iter()
            .flatten()
            .any(|widget| widget.id != own && widget.rect.contains(point))
    }

    fn views_for(&self, nodes: &[ExposedNode]) -> Vec<(usize, Rc<dyn EguiNodeView>)> {
        if self.views.is_empty() {
            return Vec::new();
        }
        nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let view = self.views.get(&node.type_name)?;
                let same = std::ptr::addr_eq(Rc::as_ptr(view), Rc::as_ptr(&node.view));
                same.then(|| (index, view.clone()))
            })
            .collect()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        own: egui::Id,
        nodes: &[ExposedNode],
        typography: &Typography,
        origin: (f32, f32),
        clip: egui::Rect,
    ) {
        self.nodes = nodes.to_vec();
        self.frames.clear();
        for (index, view) in self.views_for(nodes) {
            let node = &nodes[index];
            let frame = egui::Rect::from_min_size(
                egui::pos2(origin.0 + node.frame.x, origin.1 + node.frame.y),
                egui::vec2(node.frame.width, node.frame.height),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("proseframe-node", node.key))
                    .max_rect(frame)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(clip);
            view.ui(&node.info(typography), &mut child, frame);
            self.frames.push(frame);
        }
        let place = self.place_of(ui.ctx(), own);
        match (self.place, place) {
            (FocusPlace::View, FocusPlace::Hosted) => self.changes.push(HostedFocus::Left),
            (FocusPlace::Hosted, FocusPlace::View) => self.changes.push(HostedFocus::Returned),
            _ => {}
        }
        self.place = place;
    }

    fn place_of(&self, ctx: &egui::Context, own: egui::Id) -> FocusPlace {
        let Some(focused) = ctx.memory(|memory| memory.focused()) else {
            return FocusPlace::Elsewhere;
        };
        if focused == own {
            return FocusPlace::View;
        }
        let inside = ctx.read_response(focused).is_some_and(|response| {
            let center = response.rect.center();
            self.frames.iter().any(|frame| frame.contains(center))
        });
        if inside {
            FocusPlace::Hosted
        } else {
            FocusPlace::Elsewhere
        }
    }
}

/// Node views.
impl EditorWidget {
    pub(crate) fn set_node_view(
        &mut self,
        type_name: impl Into<String>,
        view: Rc<dyn EguiNodeView>,
    ) -> Option<Rc<dyn EguiNodeView>> {
        let type_name = type_name.into();
        let plain: Rc<dyn NodeView> = view.clone();
        self.view_mut()
            .layout_mut()
            .set_node_view(type_name.clone(), plain);
        self.hosting.views.insert(type_name, view)
    }

    pub(crate) fn remove_node_view(&mut self, type_name: &str) -> Option<Rc<dyn EguiNodeView>> {
        self.view_mut().layout_mut().remove_node_view(type_name);
        self.hosting.views.remove(type_name)
    }

    /// The nodes a view is registered for that the last pass exposed, in
    /// **document space**, outer before inner
    /// ([`crate::extension::frame::Prepared::nodes`]; while text moves, where the
    /// motion had them).
    #[cfg(feature = "internals")]
    pub fn exposed_nodes(&self) -> &[ExposedNode] {
        &self.hosting.nodes
    }

    pub(crate) fn invalidate_node_insets(&mut self, node: &crate::view::node::NodeRef) -> bool {
        self.view_mut().layout_mut().invalidate_node_insets(node)
    }

    /// A handle that asks for nodes' insets again from anywhere
    /// ([`crate::extension::node::InsetsInvalidator`]), the widget borrowed or
    /// not: what a node's view holds to report its furniture's new size
    /// from [`EguiNodeView::ui`], where it learns it.
    ///
    /// A request made while the widget shows its nodes' `Ui`s is taken
    /// into the same frame: the widget asks egui to discard the pass and
    /// run it again (`Context::request_discard`), and the layout takes the
    /// new room in that pass. egui runs a frame's passes up to its
    /// `max_passes` option (two by default); a request when none is left
    /// waits for the next frame, which the widget asks for.
    #[cfg(feature = "internals")]
    pub fn insets_invalidator(&self) -> crate::view::node::InsetsInvalidator {
        self.layout().insets_invalidator()
    }

    pub(crate) fn node_frame(&mut self, node: &crate::view::node::NodeRef) -> Option<egui::Rect> {
        let frame = self.view_mut().layout_mut().node_frame(node)?;
        let (x, y) = self.origin();
        Some(egui::Rect::from_min_size(
            egui::pos2(x + frame.x, y + frame.y),
            egui::vec2(frame.width, frame.height),
        ))
    }

    /// The moves of the keyboard between this editor and a widget shown in
    /// one of its nodes since the last call, oldest first:
    /// [`HostedFocus::Left`] when a node's widget took it from the editor,
    /// [`HostedFocus::Returned`] when the editor took it back. The
    /// editor's selection is kept meanwhile.
    #[cfg(feature = "internals")]
    pub fn take_hosted_focus(&mut self) -> Vec<HostedFocus> {
        std::mem::take(&mut self.hosting.changes)
    }
}
