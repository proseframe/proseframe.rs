use crate::view::node::{ExposedNode, HostedFocus, NodeInfo, NodeView};
use crate::view::typography::Typography;
use crate::view_adapters::NodeViews;

use super::EditorWidget;

/// A node view that can also show egui widgets in its node: a code
/// block's copy button, a callout's menu, a task's checkbox, a field in a
/// card's footer.
pub trait EguiNodeView: NodeView {
    /// Show the node's widgets in `ui`, a child `Ui` whose `max_rect` is
    /// `frame`: the node's whole frame in screen space, insets included.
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
    pub(super) views: NodeViews<dyn EguiNodeView>,
    frames: Vec<egui::Rect>,
    pub(super) nodes: Vec<ExposedNode>,
    place: FocusPlace,
    changes: Vec<HostedFocus>,
}

impl std::fmt::Debug for Hosting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hosting")
            .field("views", &self.views)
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
        for (index, view) in self.views.for_nodes(nodes) {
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

impl EditorWidget {
    /// The nodes a view is registered for that the last pass exposed, in
    /// **document space**, outer before inner
    /// ([`crate::extension::frame::Prepared::nodes`]; while text moves, where the
    /// motion had them).
    #[cfg(feature = "internals")]
    pub fn exposed_nodes(&self) -> &[ExposedNode] {
        &self.hosting.nodes
    }

    /// A handle that asks for nodes' insets again from anywhere
    /// ([`crate::extension::node::InsetsInvalidator`]), the widget borrowed or
    /// not: what a node's view holds to report its furniture's new size
    /// from [`EguiNodeView::ui`], where it learns it.
    #[cfg(feature = "internals")]
    pub fn insets_invalidator(&self) -> crate::view::node::InsetsInvalidator {
        self.layout().insets_invalidator()
    }

    /// The moves of the keyboard between this editor and a widget shown in
    /// one of its nodes since the last call, oldest first:
    /// [`HostedFocus::Left`] when a node's widget took it from the editor,
    /// [`HostedFocus::Returned`] when the editor took it back.
    #[cfg(feature = "internals")]
    pub fn take_hosted_focus(&mut self) -> Vec<HostedFocus> {
        std::mem::take(&mut self.hosting.changes)
    }
}
