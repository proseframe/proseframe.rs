use std::rc::Rc;

use crate::egui::{EditorWidget, EguiNodeView};
use crate::view::typography::Typography;

/// How a widget looks and behaves, set ([`EditorWidget::style_mut`]):
/// its typography, empty hint, presentation, motion and who owns its
/// input.
#[derive(Debug)]
pub struct WidgetStyleMut<'a> {
    view: &'a mut EditorWidget,
}

impl WidgetStyleMut<'_> {
    /// Set the page in `typography` from the next pass on: the layout,
    /// the shaper and the caret's blink all read it from the layout.
    pub fn set_typography(&mut self, typography: Typography) {
        self.view.set_typography(typography)
    }

    /// Show `hint` ("Add a note…") while the document is empty, in the
    /// theme's empty-hint ink, and announce it to assistive technology as
    /// the field's placeholder; `None` shows nothing
    /// ([`crate::extension::layout::DocumentLayout::set_empty_hint`]).
    pub fn set_empty_hint(&mut self, hint: Option<String>) {
        self.view.set_empty_hint(hint)
    }

    /// Paint in `theme` from the next pass on. egui does not announce a
    /// change of its color scheme, so a host sets this each frame from
    /// `ui.visuals().dark_mode`.
    pub fn set_theme(&mut self, theme: crate::view::theme::Theme) {
        self.view.set_theme(theme);
    }

    /// Ease the page as a drag scrolls it
    /// ([`FrontEnd::set_autoscroll_easing`](crate::adapter::front_end::FrontEnd::set_autoscroll_easing)).
    pub fn set_autoscroll_easing<E>(&mut self, start: impl Fn() -> E + 'static)
    where
        E: FnMut(crate::view::autoscroll::AutoscrollStep) -> f32 + 'static,
    {
        self.view.front_end_mut().set_autoscroll_easing(start);
    }

    /// Hand input to the extensions or take it back
    /// ([`crate::adapter::front_end::Bound::set_input_owner`]).
    pub fn set_input_owner(&mut self, input: crate::view::extension::InputOwner) {
        self.view.set_input_owner(input)
    }

    /// Make the widget a text input or stop: on by default. A widget that
    /// is none takes no typing, keys or input method, and is drawn and
    /// named to assistive technology as a view of a read-only document,
    /// while the document stays writable: the application's own edits
    /// ([`crate::Document::edit`]) and its other views still write. It
    /// still selects, navigates and copies. This is how a host shows a
    /// document it edits itself but its reader may not type in;
    /// [`crate::document::Access::ReadOnly`] refuses the host's edits too.
    pub fn set_text_input(&mut self, on: bool) {
        self.view.set_text_input(on)
    }

    /// Show the document as `presentation` says from the next pass on
    /// ([`crate::view::presentation`]): nodes dimmed or collapsed and gaps
    /// open, for a host's gesture.
    pub fn set_presentation(&mut self, presentation: crate::view::presentation::Presentation) {
        self.view.set_presentation(presentation)
    }

    /// Animate hiding and showing ([`crate::view::reflow`]), with
    /// Proseframe's own numbers, or stop ([`crate::adapter::front_end::Bound::set_reflow`]): from the
    /// next change of what is hidden on, the text slides and fades to its
    /// new place rather than snapping, the caret and the selection are
    /// hidden while it does, and a key, a click, the wheel or the input
    /// method finishes the motion before it is handled. Off by default;
    /// egui's reduced motion (`FrontEnd::set_reduced_motion`) snaps. The
    /// numbers, the clock and where the motion is now are
    /// [`crate::adapter::front_end::FrontEnd::reflow`] and [`crate::adapter::front_end::FrontEnd::reflow_mut`]; a fitted
    /// widget's height in between is [`crate::adapter::front_end::FrontEnd::fitted_height`], the one
    /// it ends at [`crate::adapter::front_end::FrontEnd::settled_height`].
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_reflow(&mut self, on: bool) {
        self.view.set_reflow(on)
    }

    /// Animate the view's own Undo and Redo as a host's edit is
    /// ([`crate::adapter::front_end::Bound::set_animate_undo_redo`]). Off by default.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_animate_undo_redo(&mut self, on: bool) {
        self.view.set_animate_undo_redo(on)
    }
}

/// A widget's node views ([`EditorWidget::nodes`]): the views it hosts
/// for node types, and the frames and room of the nodes it shows.
#[derive(Debug)]
pub struct WidgetNodes<'a> {
    view: &'a mut EditorWidget,
}

impl WidgetNodes<'_> {
    /// Register the node view for a container or block **type name**
    /// ([`EguiNodeView`], [`crate::extension::node`]): its nodes
    /// keep the room it asks for, are painted by it, and show the widgets
    /// it shows. Replaces the view registered for the name (the built-in
    /// `blockquote`'s is [`crate::extension::node::QuoteView`]) and lays every
    /// block out again. Answers the egui view it replaced, if one was
    /// registered here.
    pub fn set_node_view(
        &mut self,
        type_name: impl Into<String>,
        view: Rc<dyn EguiNodeView>,
    ) -> Option<Rc<dyn EguiNodeView>> {
        self.view.set_node_view(type_name, view)
    }

    /// Remove the node view for a type name: its nodes keep no room, are
    /// painted by nobody and show nothing. Answers the egui view it
    /// removed, if one was registered here.
    pub fn remove_node_view(&mut self, type_name: &str) -> Option<Rc<dyn EguiNodeView>> {
        self.view.remove_node_view(type_name)
    }

    /// Ask one node's view for its insets again at the next layout
    /// ([`crate::extension::layout::DocumentLayout::invalidate_node_insets`]):
    /// its furniture changed size for a reason of the host's own. Answers
    /// whether the layout has such a node. Not from inside the widget's
    /// pass, where the widget is borrowed.
    pub fn invalidate_node_insets(&mut self, node: &crate::view::node::NodeRef) -> bool {
        self.view.invalidate_node_insets(node)
    }

    /// A node's whole frame on the **screen**, from the current layout and
    /// the column's place as of the last pass
    /// ([`crate::extension::layout::DocumentLayout::node_frame`]). `None` for a
    /// node no view is registered for, and for one hidden whole.
    pub fn node_frame(&mut self, node: &crate::view::node::NodeRef) -> Option<egui::Rect> {
        self.view.node_frame(node)
    }

    /// The room `node` takes in the flow where it stands, its blocks laid
    /// out with `ctx`'s fonts: its frame and the gap it leaves after itself
    /// ([`crate::extension::layout::DocumentLayout::node_room`]). What a host that
    /// opens or closes a gap of its own for a node arriving or leaving moves
    /// it to or from. `None` when the node is not found.
    pub fn node_room(&mut self, ctx: &egui::Context, node: crate::engine::NodeRef) -> Option<f32> {
        self.view.node_room(ctx, node)
    }
}

impl EditorWidget {
    /// Set how the widget looks and behaves.
    pub fn style_mut(&mut self) -> WidgetStyleMut<'_> {
        WidgetStyleMut { view: self }
    }

    /// The widget's node views.
    pub fn nodes(&mut self) -> WidgetNodes<'_> {
        WidgetNodes { view: self }
    }
}
