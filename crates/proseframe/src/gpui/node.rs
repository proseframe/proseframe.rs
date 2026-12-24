use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Context, Div, Element, ElementId, Entity, FocusHandle,
    Focusable, GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, LayoutId,
    ParentElement, Pixels, Subscription, Window, div, point, px, size,
};

use crate::gpui::compat;
use crate::view::node::{ExposedNode, NodeInfo, NodeView};
use crate::view::typography::Typography;
use crate::view_adapters::NodeViews;

use super::{EditorEvent, EditorView};

/// A node view that can also put a live GPUI element in its node each
/// frame: a code block's copy button, a callout's menu, a task's checkbox,
/// a field in a card's footer.
pub trait GpuiNodeView: NodeView {
    /// The element to host in the node this frame, or none.
    fn element(
        &self,
        node: &NodeInfo<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let _ = (node, window, cx);
        None
    }
}

/// A slot for an editor nested in a node: `editor` in a box where a press
/// stops, so a press in the nested editor never focuses the outer one or
/// moves its selection. Size and place the slot as any `Div`.
pub fn nested_editor(editor: &Entity<EditorView>) -> Div {
    div()
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
        .child(editor.clone())
}

#[derive(Default)]
pub(super) struct Hosting {
    pub(super) views: NodeViews<dyn GpuiNodeView>,
    pub(super) subscriptions: Vec<Subscription>,
    pub(super) hosted_focus: bool,
}

impl std::fmt::Debug for Hosting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hosting")
            .field("views", &self.views)
            .field("hosted_focus", &self.hosted_focus)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
pub(super) struct Hosted(Vec<(u64, AnyElement)>);

impl std::fmt::Debug for Hosted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Hosted").field(&self.0.len()).finish()
    }
}

impl Hosted {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn paint(&mut self, mask: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if self.0.is_empty() {
            return;
        }
        window.with_content_mask(Some(compat::content_mask(mask)), |window| {
            for (key, element) in &mut self.0 {
                window.with_element_namespace(namespace(*key), |window| element.paint(window, cx));
            }
        });
    }
}

struct Slot {
    child: AnyElement,
}

#[cfg(not(feature = "gpui"))]
impl gpui::IntoElement for Slot {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Slot {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("proseframe-node-slot".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }

    #[cfg(feature = "gpui")]
    fn a11y_role(&self) -> Option<gpui::accesskit::Role> {
        Some(gpui::accesskit::Role::GenericContainer)
    }
}

fn namespace(key: u64) -> ElementId {
    ElementId::NamedInteger("proseframe-node".into(), key)
}

pub(super) fn host(
    view: &Entity<EditorView>,
    nodes: &[ExposedNode],
    origin: (f32, f32),
    mask: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Hosted {
    let (views, typography, order): (_, Typography, _) = {
        let editor = view.read(cx);
        let order = editor.a11y_hosted.clone();
        order.borrow_mut().clear();
        let views = editor.hosting.views.for_nodes(nodes);
        if views.is_empty() {
            return Hosted::default();
        }
        (views, editor.view.typography().clone(), order)
    };
    let mut hosted = Vec::with_capacity(views.len());
    window.with_content_mask(Some(compat::content_mask(mask)), |window| {
        for (index, node_view) in views {
            let node = &nodes[index];
            let info = node.info(&typography);
            let Some(element) = node_view.element(&info, window, cx) else {
                continue;
            };
            let mut element = Slot { child: element }.into_any_element();
            let frame = node.frame;
            window.with_element_namespace(namespace(node.key), |window| {
                element.layout_as_root(
                    size(
                        AvailableSpace::Definite(px(frame.width)),
                        AvailableSpace::Definite(px(frame.height)),
                    ),
                    window,
                    cx,
                );
                element.prepaint_at(
                    point(px(origin.0 + frame.x), px(origin.1 + frame.y)),
                    window,
                    cx,
                );
            });
            hosted.push((node.key, element));
            order
                .borrow_mut()
                .push((node.blocks.end.saturating_sub(1), node.level));
        }
    });
    Hosted(hosted)
}

impl EditorView {
    /// How many node elements the last frame hosted.
    #[cfg(feature = "internals")]
    pub fn hosted_count(&self) -> usize {
        self.last_hosted
    }

    pub(super) fn hosted_focus_listeners(
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        vec![
            cx.on_blur(focus, window, |view, window, cx| {
                if view.focus_handle(cx).contains_focused(window, cx) {
                    view.hosting.hosted_focus = true;
                    cx.emit(EditorEvent::FocusLeft);
                }
            }),
            cx.on_focus(focus, window, |view, _, cx| {
                if std::mem::take(&mut view.hosting.hosted_focus) {
                    cx.emit(EditorEvent::FocusReturned);
                }
            }),
            cx.on_focus_out(focus, window, |view, _, _, _| {
                view.hosting.hosted_focus = false;
            }),
        ]
    }
}
