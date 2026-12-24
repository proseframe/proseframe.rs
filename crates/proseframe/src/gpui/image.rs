use std::rc::Rc;

use gpui::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    Style, Window, px, size,
};

use crate::engine::NodeRef;
use crate::view::extension::Frame;
use crate::view::layout::{NodeImage, Rect};
use crate::view::paint::ImageTransform;
use crate::view::theme::Theme;
use crate::view::typography::Typography;

use super::EditorView;
use super::shaper::PaintShaper;
use super::toolkit::GpuiSurface;

/// One node of an [`EditorView`], painted on its own where a host places
/// this element: in an overlay, a `deferred()`, or the view GPUI's own
/// `on_drag` paints at the pointer.
pub struct NodeImageElement {
    view: Entity<EditorView>,
    node: NodeRef,
    held: Option<Rc<NodeImage>>,
    scale: f32,
    opacity: f32,
}

impl std::fmt::Debug for NodeImageElement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeImageElement")
            .field("node", &self.node)
            .field("held", &self.held.is_some())
            .field("scale", &self.scale)
            .field("opacity", &self.opacity)
            .finish_non_exhaustive()
    }
}

impl NodeImageElement {
    /// The image of `node` ([`crate::engine::NodeRef`], as
    /// [`crate::engine::Command::MoveNode`] names it) of `view`, at its own
    /// size and fully opaque.
    pub fn new(view: &Entity<EditorView>, node: NodeRef) -> NodeImageElement {
        NodeImageElement {
            view: view.clone(),
            node,
            held: None,
            scale: 1.0,
            opacity: 1.0,
        }
    }

    /// `image`, made earlier from `view` ([`ViewNodes::node_image`](crate::gpui::ViewNodes::node_image)),
    /// painted as it was made whatever the document holds now: the node it
    /// shows may be gone ([An image the host keeps](Self#an-image-the-host-keeps)).
    /// At its own size and fully opaque.
    pub fn held(view: &Entity<EditorView>, image: Rc<NodeImage>) -> NodeImageElement {
        NodeImageElement {
            view: view.clone(),
            node: image.node(),
            held: Some(image),
            scale: 1.0,
            opacity: 1.0,
        }
    }

    /// Draw it scaled by `scale`, the same on both axes, about its center;
    /// it lays out at its size times `scale`. A scale that is not finite
    /// and above 0 is refused: nothing is drawn.
    #[must_use]
    pub fn scale(mut self, scale: f32) -> NodeImageElement {
        self.scale = scale;
        self
    }

    /// Draw it at `opacity`, 0..1.
    #[must_use]
    pub fn opacity(mut self, opacity: f32) -> NodeImageElement {
        self.opacity = opacity;
        self
    }

    /// How it is drawn, as a transform whose top-left is `(0, 0)`: what
    /// [`ImageTransform::check`] judges (GPUI scales, and rotates nothing).
    pub fn transform(&self) -> ImageTransform {
        ImageTransform::at(0.0, 0.0)
            .scaled(self.scale)
            .with_opacity(self.opacity)
    }

    fn drawable(&self) -> bool {
        self.transform().check(true, false).is_ok()
    }
}

#[cfg(not(feature = "gpui"))]
impl gpui::IntoElement for NodeImageElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// What the element paints: the image and what it is drawn with.
pub struct ImagePrepaint {
    image: Option<(Rc<NodeImage>, Theme, Typography)>,
}

impl std::fmt::Debug for ImagePrepaint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImagePrepaint")
            .field(
                "image",
                &self.image.as_ref().map(|(image, _, _)| image.size()),
            )
            .finish()
    }
}

impl Element for NodeImageElement {
    type RequestLayoutState = ();
    type PrepaintState = ImagePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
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
        let window_ref: &Window = window;
        let node = self.node;
        let (width, height) = if !self.drawable() {
            (0.0, 0.0)
        } else if let Some(held) = &self.held {
            held.size()
        } else {
            self.view
                .update(cx, |view, _| view.nodes().node_image(node, window_ref))
                .map_or((0.0, 0.0), |image| image.size())
        };
        let scale = if self.drawable() { self.scale } else { 0.0 };
        let style = Style {
            size: size(px(width * scale).into(), px(height * scale).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> ImagePrepaint {
        if !self.drawable() {
            return ImagePrepaint { image: None };
        }
        let window_ref: &Window = window;
        let node = self.node;
        let held = self.held.clone();
        let image = self.view.update(cx, |view, _| {
            let image = match held {
                Some(held) => held,
                None => Rc::new(view.nodes().node_image(node, window_ref)?),
            };
            Some((
                image,
                view.view.front_end().theme(),
                view.view.typography().clone(),
            ))
        });
        ImagePrepaint { image }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        prepaint: &mut ImagePrepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some((image, theme, typography)) = &prepaint.image else {
            return;
        };
        let (width, height) = image.size();
        let scale = self.scale;
        let center = bounds.center();
        let origin = (
            f32::from(center.x) - width * scale / 2.0,
            f32::from(center.y) - height * scale / 2.0,
        );
        let mut frame = Frame::new(Rect::new(0.0, 0.0, width, height));
        frame.theme = *theme;
        let shaper = PaintShaper::of(window, typography.clone());
        let mut surface =
            GpuiSurface::new(window, cx, (frame, origin), bounds, typography).scaled(scale);
        let scene = crate::view::seam::Scene {
            frame,
            origin,
            shaper: &shaper,
        };
        crate::view::seam::draw_image(image, self.opacity, scene, typography, &mut surface);
    }
}
