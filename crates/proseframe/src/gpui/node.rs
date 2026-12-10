use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Context, Div, Element, ElementId, Entity, FocusHandle,
    Focusable, GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, LayoutId,
    ParentElement, Pixels, Subscription, Window, div, point, px, size,
};

use crate::gpui::compat;
use crate::view::node::{ExposedNode, NodeInfo, NodeView};
use crate::view::typography::Typography;

use super::{EditorEvent, EditorView};

/// A node view that can also put a live GPUI element in its node each
/// frame: a code block's copy button, a callout's menu, a task's checkbox,
/// a field in a card's footer. Registered with
/// [`ViewNodes::set_node_view`](crate::gpui::ViewNodes::set_node_view) by a container or block type name, it
/// keeps room around its node and paints under and over its text as any
/// [`NodeView`] does. [`GpuiNodeView::element`] defaults to none, so a view
/// that only keeps room and paints implements this trait with an empty
/// body.
///
/// # Where the element is, and when
///
/// The editor's element (`super::EditorElement`) lays the element out at
/// the node's frame ([`NodeInfo::frame`], document space) in the frame the
/// text moved, so it is never a frame behind: laid out as a root in the
/// frame's size, prepainted after the editor's own hitbox and painted
/// after the text and every extension layer, inside the editor's content
/// mask. It scrolls with the text, follows the motion of hiding and
/// showing (the `reflow` feature), and is built only for the nodes the
/// frame exposes ([`crate::extension::frame::Prepared::nodes`]): one that
/// scrolls off is dropped and built again when it comes back. Per-node
/// state belongs outside the element, keyed by the node
/// ([`NodeInfo::id`], [`NodeInfo::node`]), as a GPUI view keeps any.
///
/// # The pointer
///
/// GPUI's hitbox rules decide it, and the element is inserted after the
/// editor's hitbox, so it is on top:
///
/// - **What the element occludes never reaches the editor**: a press on a
///   button with `.occlude()` neither focuses the editor nor moves its
///   selection, and the editor sees the pointer as outside
///   ([`crate::extension::PointerEvent::inside`] false). Prefer
///   `.block_mouse_except_scroll()`, which occludes the same way but lets
///   the wheel still scroll the page under the pointer.
/// - **What it does not occlude passes through**: a full-frame hover
///   region with an ordinary hitbox (`div().id(..).size_full().hover(..)`)
///   gets the hover state for the whole node while the text under it
///   still takes clicks and drags.
/// - **What stops a press keeps everyone's hover**: an element that stops
///   the press's propagation (`cx.stop_propagation()` in a bubble-phase
///   `on_any_mouse_down`, as [`nested_editor`]'s slot does) keeps the
///   press from the editor and from every element around it, while the
///   pointer over it still hovers them all. Occlusion hides every hitbox
///   inserted before the occluding one, the element's own ancestors
///   included, so an occluding field turns its card's hover off.
///
/// # Accessibility
///
/// What the element adds to the accessibility tree is a child of the
/// editor's document node, read right after its node's text (after the
/// rows of the node's last block, and after the element of a node inside
/// it that ends there too), as a footer is. The element is laid out in a
/// slot that adds one node assistive technology does not see (a generic
/// container), which is how the editor finds what each element added.
///
/// # An editor in a node
///
/// An [`EditorView`] nested in a node (a caption, a field) is an ordinary
/// editor over its own document. Put it in [`nested_editor`]'s slot, which
/// stops a press in it there, so the press never reaches the outer
/// editor, while the pointer over it still hovers what the slot is in (a
/// card's hover region, and the outer editor, whose extensions see the
/// move as inside). Keys stay
/// in it: an editor handles a key only while its own focus handle is
/// focused, so a key the inner editor passes on (Backspace in an empty
/// field, an arrow at its edge) does not reach the outer one on its way
/// up the focus path. When the keyboard moves from the outer editor to an
/// element hosted in it the outer editor emits
/// [`super::EditorEvent::FocusLeft`], and [`super::EditorEvent::FocusReturned`]
/// when it comes back; its selection is kept meanwhile, drawn as a blurred
/// view draws it.
pub trait GpuiNodeView: NodeView {
    /// The element to host in the node this frame, or none. Called once
    /// per exposed node per frame, after the frame is laid out: `node`
    /// carries the node's whole frame and its text frame (document space),
    /// whether it is selected, how opaque it is drawn and its first and
    /// last rows. The element is laid out as a root in the frame's size at
    /// the frame's top-left corner, so `size_full()` fills the frame;
    /// anything it draws outside the frame is clipped to the editor.
    ///
    /// While the motion of hiding and showing fades the node
    /// ([`NodeInfo::opacity`] below 1), the element fades its own ink by
    /// that opacity: GPUI has no group opacity to apply for it.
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
///
/// The slot holds the press and nothing else. It does not occlude: the
/// pointer over it still hovers every element it is inside (a card's own
/// hover region stays lit while the pointer is over its field) and the
/// outer editor, and the wheel still scrolls the outer page. The nested
/// editor takes the press first (GPUI's bubble phase runs from the
/// innermost element out), then the slot stops it before any element
/// around the slot, the outer editor included, hears it. Releases are not
/// stopped, so a drag the outer editor began ends wherever it is
/// released.
///
/// A slot that occluded instead (`block_mouse_except_scroll`) would hide
/// every hitbox GPUI inserted before it, so the elements it is inside
/// would stop being hovered while the pointer is over the nested editor.
pub fn nested_editor(editor: &Entity<EditorView>) -> Div {
    div()
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
        .child(editor.clone())
}

#[derive(Default)]
pub(super) struct Hosting {
    views: HashMap<String, Rc<dyn GpuiNodeView>>,
    pub(super) subscriptions: Vec<Subscription>,
    pub(super) hosted_focus: bool,
}

impl std::fmt::Debug for Hosting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hosting")
            .field("views", &self.views.keys().collect::<Vec<_>>())
            .field("hosted_focus", &self.hosted_focus)
            .finish_non_exhaustive()
    }
}

impl Hosting {
    fn views_for(&self, nodes: &[ExposedNode]) -> Vec<(usize, Rc<dyn GpuiNodeView>)> {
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
        let views = editor.hosting.views_for(nodes);
        if views.is_empty() {
            return Hosted::default();
        }
        (views, editor.layout().typography().clone(), order)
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

/// Node views.
impl EditorView {
    pub(crate) fn set_node_view(
        &mut self,
        type_name: impl Into<String>,
        view: Rc<dyn GpuiNodeView>,
    ) -> Option<Rc<dyn GpuiNodeView>> {
        let type_name = type_name.into();
        let plain: Rc<dyn NodeView> = view.clone();
        self.layout_mut().set_node_view(type_name.clone(), plain);
        self.hosting.views.insert(type_name, view)
    }

    pub(crate) fn remove_node_view(&mut self, type_name: &str) -> Option<Rc<dyn GpuiNodeView>> {
        self.layout_mut().remove_node_view(type_name);
        self.hosting.views.remove(type_name)
    }

    pub(crate) fn exposed_nodes(&self) -> &[ExposedNode] {
        &self.last_nodes
    }

    /// How many node elements the last frame hosted.
    #[cfg(feature = "internals")]
    pub fn hosted_count(&self) -> usize {
        self.last_hosted
    }

    pub(crate) fn invalidate_node_insets(&mut self, node: &crate::view::node::NodeRef) -> bool {
        self.layout_mut().invalidate_node_insets(node)
    }

    pub(crate) fn insets_invalidator(&self) -> crate::view::node::InsetsInvalidator {
        self.layout().insets_invalidator()
    }

    pub(crate) fn node_frame(
        &mut self,
        node: &crate::view::node::NodeRef,
    ) -> Option<Bounds<Pixels>> {
        let frame = self.layout_mut().node_frame(node)?;
        self.to_window(frame)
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
