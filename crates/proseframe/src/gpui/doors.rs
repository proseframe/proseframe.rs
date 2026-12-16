use std::rc::Rc;

use gpui::{Bounds, Context, CursorStyle, Pixels, Point, Rgba, Window, WindowAppearance, px};

use crate::gpui::{EditorView, GpuiNodeView};
use crate::model::Range;
use crate::view::clock::Clock;
use crate::view::extension::{BlockRenderer, Extension, InputOwner};
use crate::view::fit::Sizing;
use crate::view::front_end::FrontEnd;
use crate::view::layout::DocumentLayout;
use crate::view::node::{ExposedNode, NodeView};
use crate::view::shaper::Shaper;
use crate::view::theme::Theme;
use crate::view::typography::Typography;

/// How a view looks and behaves, read ([`EditorView::style`]).
#[derive(Debug)]
pub struct ViewStyle<'a> {
    editor: &'a EditorView,
}

impl<'a> ViewStyle<'a> {
    /// How the view takes its height: filling the box its host gives it
    /// (the default) or fitting its content ([`crate::view::fit`]).
    pub fn sizing(&self) -> Sizing {
        self.editor.view.front_end().sizing()
    }

    /// Who handles the input the extensions pass on
    /// ([`ViewStyleMut::set_input_owner`]).
    pub fn input_owner(&self) -> InputOwner {
        self.editor.view.front_end().input_owner()
    }

    /// Whether the caret is kept drawn while the view does not hold focus
    /// ([`ViewStyleMut::set_caret_kept`]).
    pub fn caret_kept(&self) -> bool {
        self.editor.view.front_end().caret_kept()
    }

    /// The motion of hiding and showing ([`ViewStyleMut::set_reflow`]):
    /// whether it is on, its numbers, its clock, and where a motion is now
    /// ([`crate::view::reflow::Driver::moment`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn reflow(&self) -> &'a crate::view::reflow::Driver {
        self.editor.view.front_end().reflow()
    }

    /// The pointer to show over the view
    /// ([`crate::adapter::front_end::FrontEnd::cursor`]); naming GPUI's cursors for it is
    /// this crate's share, and the OS pointer is never hidden.
    pub fn cursor_style(&self) -> CursorStyle {
        crate::gpui::convert::cursor_style(self.editor.view.front_end().cursor())
    }

    /// The page background override, if any.
    pub fn page_colors(&self) -> Option<(Rgba, Rgba)> {
        self.editor.page_colors
    }

    /// Whether extensions should skip animation.
    pub fn reduced_motion(&self) -> bool {
        self.editor.reduced_motion()
    }

    /// The theme for an appearance, honoring the override and the page
    /// colors.
    pub fn effective_theme(&self, appearance: WindowAppearance) -> Theme {
        let (light, dark) = self.editor.themes;
        let mut theme = self.editor.theme_override.unwrap_or(
            match crate::gpui::convert::appearance(appearance) {
                crate::view::theme::Appearance::Light => light,
                crate::view::theme::Appearance::Dark => dark,
            },
        );
        if let Some((light, dark)) = self.editor.page_colors {
            theme.background = crate::gpui::convert::color(if theme.dark { dark } else { light });
        }
        theme
    }
}

/// How a view looks and behaves, set ([`EditorView::style_mut`]): its
/// typography, clock, themes and colors, motion, hint, renderers,
/// presentation and who owns its input.
#[derive(Debug)]
pub struct ViewStyleMut<'a> {
    editor: &'a mut EditorView,
}

impl ViewStyleMut<'_> {
    /// Set the view in `typography`, families included: the view stops
    /// taking its families from the element it is placed in. Every block
    /// is laid out again.
    pub fn set_typography(&mut self, typography: Typography) {
        self.editor.inherit_fonts = false;
        self.editor.view.layout_mut().set_typography(typography);
    }

    /// Read the time from `clock` instead of the wall clock: event times
    /// (undo grouping), the caret's blink and the frames' `dt`. A headless
    /// test's [`crate::view::clock::ManualClock`], so none of them depends
    /// on how fast the test runs, or a host's animation clock.
    pub fn set_clock(&mut self, clock: impl Clock + 'static) {
        self.editor.view.front_end_mut().set_clock(clock);
    }

    /// Make the view a stop in the window's Tab order, where it falls among
    /// its host's stops. Off by default: a host that wants Tab to reach the
    /// text turns it on.
    pub fn set_tab_stop(&mut self, tab_stop: bool) {
        self.editor.tab_stop = tab_stop;
    }

    /// Make the view interactive or only drawn: on by default. A view that
    /// is not takes no pointer and no focus: presses, moves and the wheel
    /// reach the elements around it as if the text were not there, the
    /// pointer shown is the host's, and neither a press nor Tab focuses
    /// it, so it starts no selection and takes no keys. Assistive
    /// technology still reads it. For text a host draws inside its own
    /// control, such as a quotation in a card that is chosen by a click.
    pub fn set_interactive(&mut self, on: bool) {
        self.editor.interactive = on;
    }

    /// Show `hint` ("Add a note…") while the document is empty, in the
    /// theme's empty-hint ink, and announce it to assistive technology as
    /// the field's placeholder; `None` shows nothing
    /// ([`DocumentLayout::set_empty_hint`]).
    pub fn set_empty_hint(&mut self, hint: Option<String>) {
        self.editor.view.layout_mut().set_empty_hint(hint);
    }

    /// Hand input to the extensions or take it back. Handing it over
    /// ends any drag and cancels any composition in progress; the
    /// engine's selection is left as it is (an extension sets or clears
    /// it). Taking it back resets the interaction state and reveals the
    /// caret. Every extension is told afterwards.
    pub fn set_input_owner(&mut self, input: InputOwner) {
        self.editor
            .view
            .with_bound(|bound| bound.set_input_owner(input));
    }

    /// Fill the host or fit the content from the next frame on
    /// ([`crate::view::fit::Sizing`]). A fitted view announces its height
    /// ([`crate::gpui::EditorEvent::HeightChanged`]).
    pub fn set_sizing(&mut self, sizing: Sizing) {
        self.editor.view.front_end_mut().set_sizing(sizing);
    }

    /// Keep the caret drawn, steady, while the view does not hold focus,
    /// or stop. For a host whose own field takes the keyboard for a moment
    /// on the document's behalf, where the document's caret still says
    /// where the result goes: a search popover opened at the caret. Off
    /// by default; with focus back the caret blinks as before.
    pub fn set_caret_kept(&mut self, kept: bool) {
        self.editor.view.front_end_mut().set_caret_kept(kept);
    }

    /// Make the view a text input or stop: on by default. A view that is
    /// none takes no typing, keys or input method, and is drawn and named
    /// to assistive technology as a view of a read-only document, while
    /// the document stays writable: the application's own edits
    /// ([`crate::Document::edit`]) and its other views still write. It
    /// still selects, navigates and copies. This is how a host shows a
    /// document it edits itself but its reader may not type in;
    /// [`crate::document::Access::ReadOnly`] refuses the host's edits too.
    pub fn set_text_input(&mut self, on: bool) {
        self.editor.view.front_end_mut().set_text_input(on);
    }

    /// Override the page background (light, dark) while keeping the rest
    /// of the theme. `None` restores the theme's.
    pub fn set_page_colors(&mut self, colors: Option<(Rgba, Rgba)>) {
        self.editor.page_colors = colors;
    }

    /// Force reduced motion on or off; `None` follows the platform
    /// (`App::reduce_motion`).
    pub fn set_reduced_motion(&mut self, reduced: Option<bool>) {
        self.editor.reduced_motion_override = reduced;
        let reduced = self.editor.reduced_motion();
        self.editor.view.front_end_mut().set_reduced_motion(reduced);
    }

    /// Animate hiding and showing ([`crate::view::reflow`]), with
    /// Proseframe's own numbers, or stop: from the next change of what is
    /// hidden on, the text slides and fades to its new place rather than
    /// snapping, the caret and the selection are hidden while it does,
    /// and a key, a click, a scroll or the input method finishes the
    /// motion before it is handled. Off by default; the platform's
    /// reduced motion snaps. The numbers, the clock and where the motion
    /// is now are the view's [`ViewStyle::reflow`] and
    /// [`ViewStyleMut::reflow_mut`]; a fitted view's height in between is
    /// announced frame by frame ([`crate::gpui::EditorEvent::HeightChanged`]) and the
    /// height it ends at once ([`crate::gpui::EditorEvent::SettledHeightChanged`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_reflow(&mut self, on: bool) {
        self.editor.view.with_bound(|bound| bound.set_reflow(on));
    }

    /// The motion of hiding and showing, to change: its numbers
    /// ([`crate::view::reflow::Driver::tuning_mut`]), its clock, a host's
    /// progress, finishing it. Turning it on or off is
    /// [`ViewStyleMut::set_reflow`].
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn reflow_mut(&mut self) -> &mut crate::view::reflow::Driver {
        self.editor.view.front_end_mut().reflow_mut()
    }

    /// Animate the view's own Undo and Redo as a host's edit is
    /// ([`crate::adapter::front_end::Bound::set_animate_undo_redo`]). Off by default.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_animate_undo_redo(&mut self, on: bool) {
        self.editor
            .view
            .with_bound(|bound| bound.set_animate_undo_redo(on));
    }

    /// Let an application draw a block **kind** itself, keyed by the
    /// block type's *name* (`Block::type_name`) so a
    /// type this crate has never heard of can be claimed. The renderer
    /// gives the block its height and paints its box; see
    /// [`BlockRenderer`]. Every block is re-laid-out. Returns the
    /// renderer this one replaced.
    pub fn set_block_renderer(
        &mut self,
        type_name: impl Into<String>,
        renderer: Rc<dyn BlockRenderer>,
    ) -> Option<Rc<dyn BlockRenderer>> {
        self.editor
            .view
            .layout_mut()
            .set_block_renderer(type_name, renderer)
    }

    /// Force a scheme instead of following the window appearance.
    pub fn set_theme_override(&mut self, theme: Option<Theme>) {
        self.editor.theme_override = theme;
    }

    /// The schemes the window appearance chooses between: `light` for a
    /// light appearance, `dark` for a dark one. A host's look is these two
    /// themes; the default is [`Theme::light`] and [`Theme::dark`].
    pub fn set_themes(&mut self, light: Theme, dark: Theme) {
        self.editor.themes = (light, dark);
    }

    /// Show the document as `presentation` says from the next frame on
    /// ([`crate::view::presentation`]): nodes dimmed or collapsed and gaps
    /// open, for a host's gesture. A collapse or a gap moves through the
    /// motion of hiding and showing while it is on ([`ViewStyleMut::set_reflow`](crate::gpui::ViewStyleMut::set_reflow)).
    pub fn set_presentation(
        &mut self,
        presentation: crate::view::presentation::Presentation,
        cx: &mut Context<EditorView>,
    ) {
        self.editor.view.set_presentation(presentation);
        cx.notify();
    }

    /// Blocks beyond the viewport, in pixels, that are laid out ahead.
    pub fn set_overscan(&mut self, overscan: f32) {
        self.editor
            .view
            .front_end_mut()
            .frame_state_mut()
            .set_overscan(overscan);
    }

    /// Draw again, from the frame before, every part of a frame's paint
    /// that did not change, rather than painting it: a run of the view's
    /// own drawing (the glyphs, the selection, the blocks' boxes) when
    /// nothing the view draws it from changed, and an extension slot when
    /// every extension painting it answers
    /// [`crate::extension::Extension::repaints`] with `false`. A
    /// frame where only one extension's slot moves, then, paints that slot
    /// and draws the rest again. Off by default.
    ///
    /// Each unchanged part is a GPUI view of its own drawn cached, so
    /// GPUI's rules for cached views hold. A cached view that GPUI draws
    /// afresh draws every cached view inside it afresh: inside an ancestor
    /// drawn cached, the parts are drawn again only in frames that ancestor
    /// is drawn again whole. A host that draws the view through a cached
    /// ancestor in some frames and outside one in others calls
    /// [`ViewStyleMut::forget_replays`] in each frame it goes from the
    /// first to the second.
    pub fn set_replay_unchanged(&mut self, on: bool) {
        if self.editor.replay_on != on {
            self.editor.replay_on = on;
            self.editor.view.seam.replay.on = on;
            self.editor.view.seam.replay.forget = true;
        }
    }

    /// Paint every part of the next frame afresh, with nothing drawn again
    /// from the frame before ([`ViewStyleMut::set_replay_unchanged`]). Call
    /// it in the frame a host goes from drawing the view through a cached
    /// ancestor (`.cached(..)`) to drawing it outside one: what GPUI kept of
    /// each part names places in a frame the ancestor drew again, not the
    /// one before.
    pub fn forget_replays(&mut self) {
        self.editor.view.seam.replay.forget = true;
    }
}

/// A view's node views ([`EditorView::nodes`]): the views it hosts for
/// node types, the nodes it exposes, and their frames, images and room.
#[derive(Debug)]
pub struct ViewNodes<'a> {
    editor: &'a mut EditorView,
}

impl ViewNodes<'_> {
    /// Register the node view for a container or block **type name**
    /// ([`GpuiNodeView`], [`crate::extension::node`]): its nodes
    /// keep the room it asks for, are painted by it, and host the element
    /// it builds. Replaces the view registered for the name (the built-in
    /// `blockquote`'s is [`crate::extension::node::QuoteView`]) and lays every
    /// block out again. Answers the GPUI view it replaced, if one was
    /// registered here.
    pub fn set_node_view(
        &mut self,
        type_name: impl Into<String>,
        view: Rc<dyn GpuiNodeView>,
    ) -> Option<Rc<dyn GpuiNodeView>> {
        let plain: Rc<dyn NodeView> = view.clone();
        let editor = &mut *self.editor;
        editor
            .hosting
            .views
            .set(&mut editor.view, type_name.into(), view, plain)
    }

    /// Remove the node view for a type name: its nodes keep no room, are
    /// painted by nobody and host nothing. Answers the GPUI view it
    /// removed, if one was registered here.
    pub fn remove_node_view(&mut self, type_name: &str) -> Option<Rc<dyn GpuiNodeView>> {
        let editor = &mut *self.editor;
        editor.hosting.views.remove(&mut editor.view, type_name)
    }

    /// Ask one node's view for its insets again at the next layout
    /// ([`crate::extension::layout::DocumentLayout::invalidate_node_insets`]):
    /// its furniture changed size for a reason of the host's own. Answers
    /// whether the layout has such a node. Call `cx.notify()` after it, as
    /// after any change to the view; from inside the editor's frame, where
    /// the view is borrowed, ask through [`ViewGeometry::insets_invalidator`](crate::extension::ViewGeometry::insets_invalidator)
    /// instead.
    pub fn invalidate_node_insets(&mut self, node: &crate::view::node::NodeRef) -> bool {
        self.editor.view.layout_mut().invalidate_node_insets(node)
    }

    /// A node's whole frame in the **window**, from the current layout and
    /// the column's place as of the last frame
    /// ([`crate::extension::layout::DocumentLayout::node_frame`]): what a host
    /// pins an overlay to, the twin of
    /// [`ViewGeometry::laid_out_bounds_for_range`](crate::extension::ViewGeometry::laid_out_bounds_for_range) for a node. `None` before
    /// the first frame, for a node no view is registered for, and for one
    /// hidden whole.
    pub fn node_frame(&mut self, node: &crate::view::node::NodeRef) -> Option<Bounds<Pixels>> {
        let frame = self.editor.view.layout_mut().node_frame(node)?;
        self.editor.to_window(frame)
    }

    /// The image of `node` ([`crate::extension::layout::NodeImage`]) as the
    /// layout has it now, shaped by the window's text system: its size, its
    /// blocks and its steps, for a host that sizes its own chrome around a
    /// lifted node. [`NodeImageElement`](super::NodeImageElement) paints
    /// one. `None` when the node is not found.
    pub fn node_image(
        &mut self,
        node: crate::engine::NodeRef,
        window: &Window,
    ) -> Option<crate::view::layout::NodeImage> {
        let shaper = self.editor.shaper(window);
        self.editor.view.node_image(node, &shaper)
    }

    /// The room `node` takes in the flow where it stands, its blocks laid
    /// out by the window's text system: its frame and the gap it leaves
    /// after itself ([`crate::extension::layout::DocumentLayout::node_room`]).
    /// What a host that opens or closes a gap of its own for a node
    /// arriving or leaving moves it to or from. `None` when the node is not
    /// found.
    pub fn node_room(&mut self, node: crate::engine::NodeRef, window: &Window) -> Option<f32> {
        let shaper = self.editor.shaper(window);
        self.editor.view.node_room(node, &shaper)
    }
}

/// The geometry of a view that an extension reads: its layout, where the
/// document sits in it, the frames of gaps and ranges, and the rows and
/// glyphs of a range laid out with a shaper of the caller's.
pub trait ViewGeometry {
    /// The layout cache: this view's, as of its last frame or the last
    /// question asked of it.
    fn layout(&self) -> &DocumentLayout;

    /// The layout cache, mutably.
    fn layout_mut(&mut self) -> &mut DocumentLayout;

    /// Lay out again only the blocks whose colors registered under `name`
    /// changed ([`DocumentLayout::recolor_changed`]), asked of the document
    /// as it is now. Answers how many blocks lost their layout; the host
    /// notifies the view when it is not about to draw anyway.
    fn recolor_changed(&mut self, name: &str) -> usize;

    /// The place between blocks nearest a document-space point and where
    /// its line is drawn (`DocumentLayout::boundary_at`), for a drag of a
    /// node ([`crate::engine::Command::MoveNode`]).
    fn boundary_at(&mut self, x: f32, y: f32) -> Option<crate::view::layout::BoundaryLine>;

    /// Where document `(0, 0)` lies in the window as of the last frame:
    /// the column's left edge and the top padding less the scroll. A host
    /// placing an overlay in document space (handles on an extension's
    /// shapes) adds it to document coordinates. `None` before the first
    /// frame.
    fn document_origin(&self) -> Option<Point<Pixels>>;

    /// The range's box from the current layout, without shaping more text
    /// after prepaint. Unmeasured blocks use their estimated boxes: they
    /// are offscreen, but an overlay can still pin to the viewport edge.
    fn laid_out_bounds_for_range(
        &mut self,
        range: Range,
        window: &Window,
    ) -> Option<Bounds<Pixels>>;

    /// The gap cursor's line as the frame draws it, in window coordinates: `None`
    /// when the selection is not a valid gap cursor, when the view takes
    /// no input (the frame draws none then), and before the first frame.
    fn gap_cursor_frame(&mut self) -> Option<Bounds<Pixels>>;

    /// The gaps the presentation opens, as the last frame placed them, in
    /// the **window** ([`crate::extension::layout::DocumentLayout::gap_frames`]):
    /// each one's index in the presentation's gaps and its frame.
    fn gap_frames(&mut self) -> Vec<(usize, Bounds<Pixels>)>;

    /// Height of the element as of the last frame.
    fn viewport_height(&self) -> Option<f32>;

    /// The largest scroll offset as of the last frame.
    fn max_scroll(&self) -> f32;

    /// Glyph-box rectangles of a range with block metadata, with the
    /// given shaper (`DocumentLayout::glyph_rects_for_range`; headless
    /// use and tests — extensions get the same through `Host`).
    fn glyph_rects_for_range_with(
        &mut self,
        range: Range,
        shaper: &dyn Shaper,
    ) -> Vec<crate::view::layout::GlyphRect>;

    /// The rows a range touches, with the given shaper.
    fn rows_for_range_with(
        &mut self,
        range: Range,
        shaper: &dyn Shaper,
    ) -> Vec<crate::view::layout::RowRef>;

    /// The position under a document-space point and the affinity a click
    /// there implies, with the given shaper (`DocumentLayout::hit_test`;
    /// extensions get the same through `Host::hit_test`): every point
    /// resolves, outside a row to the nearest position on the nearest row.
    fn hit_test_with(
        &mut self,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> (usize, crate::view::layout::Affinity);

    /// The nodes a view is registered for that the last frame exposed, in
    /// **document space**, outer before inner: what was painted and what
    /// hosted elements ([`crate::extension::frame::Prepared::nodes`]; while text
    /// moves, where the motion had them).
    fn exposed_nodes(&self) -> &[ExposedNode];

    /// A handle that asks for nodes' insets again from anywhere
    /// ([`crate::extension::node::InsetsInvalidator`]), the view borrowed or
    /// not: what a node's element holds to report its furniture's new size
    /// from where it learns it, as it is laid out or prepainted.
    ///
    /// A request made while the editor's element hosts the nodes' elements
    /// is taken into the same frame: the element lays the page out again
    /// with the new room and hosts the elements again, before anything is
    /// painted (one more pass at most per frame; a request the second pass
    /// makes waits for the next frame, which the element asks for). The
    /// first pass's hitboxes, dispatch nodes and text layouts are taken
    /// back (`Window::transact`); the work of building the elements and of
    /// the extensions' `prepaint` is done twice that frame.
    ///
    /// While assistive technology is connected the request is taken in the
    /// next frame instead, so that frame draws once with the old room:
    /// GPUI cannot take back the accessibility nodes the first pass's
    /// elements added. A view fitted to its content
    /// ([`FrontEnd::set_sizing`](crate::adapter::front_end::FrontEnd::set_sizing)) takes the new room in the same frame,
    /// but GPUI fixed the element's own height before the frame was laid
    /// out, so the height follows in the next frame.
    fn insets_invalidator(&self) -> crate::view::node::InsetsInvalidator;

    /// The row a caret on `row` moves to going up or down, keeping
    /// `goal_x`, with the given shaper (`DocumentLayout::adjacent_row`;
    /// `Host::adjacent_row` for extensions). `None` at the top or bottom
    /// of the document.
    fn adjacent_row_with(
        &mut self,
        row: crate::view::layout::RowRef,
        up: bool,
        goal_x: f32,
        shaper: &dyn Shaper,
    ) -> Option<crate::view::layout::RowRef>;

    /// The positions a row holds, with the given shaper
    /// (`DocumentLayout::row_range`; `Host::row_range` for extensions).
    fn row_range_with(&mut self, row: crate::view::layout::RowRef, shaper: &dyn Shaper) -> Range;
}

impl ViewGeometry for EditorView {
    fn layout(&self) -> &DocumentLayout {
        &self.view.layout
    }

    fn layout_mut(&mut self) -> &mut DocumentLayout {
        self.view.layout_mut()
    }

    fn recolor_changed(&mut self, name: &str) -> usize {
        self.view
            .query(|editor, layout| layout.recolor_changed(name, editor.document()))
    }

    fn boundary_at(&mut self, x: f32, y: f32) -> Option<crate::view::layout::BoundaryLine> {
        self.view
            .query(|editor, layout| layout.boundary_at(editor.document(), x, y))
    }

    fn document_origin(&self) -> Option<Point<Pixels>> {
        self.view
            .front_end()
            .controller()
            .origin()
            .map(|(x, y)| gpui::point(px(x), px(y)))
    }

    fn laid_out_bounds_for_range(
        &mut self,
        range: Range,
        window: &Window,
    ) -> Option<Bounds<Pixels>> {
        let shaper = self.shaper(window);
        let mut rects = self.view.query(|editor, layout| {
            (layout.block_count() > 0)
                .then(|| layout.laid_out_rects_for_range(editor.document(), range, &shaper))
        })?;
        let layout = self.view.layout_mut();
        let first = layout.block_at_position(range.start);
        let last = layout.block_at_position(range.end.saturating_sub(1));
        for block in first..=last {
            if layout.block_layout(block).is_none() {
                rects.push(layout.block_bounds(block));
            }
        }
        rects
            .into_iter()
            .filter_map(|r| self.to_window(r))
            .reduce(|a, b| a.union(&b))
    }

    fn gap_cursor_frame(&mut self) -> Option<Bounds<Pixels>> {
        let rect = self.view.gap_cursor_rect()?;
        self.to_window(rect)
    }

    fn gap_frames(&mut self) -> Vec<(usize, Bounds<Pixels>)> {
        let frames = self.view.layout_mut().gap_frames();
        frames
            .into_iter()
            .filter_map(|(gap, frame)| Some((gap, self.to_window(frame)?)))
            .collect()
    }

    fn viewport_height(&self) -> Option<f32> {
        self.view
            .front_end()
            .frame_state()
            .viewport()
            .map(|v| v.height)
    }

    fn max_scroll(&self) -> f32 {
        self.view.front_end().frame_state().max_scroll()
    }

    fn glyph_rects_for_range_with(
        &mut self,
        range: Range,
        shaper: &dyn Shaper,
    ) -> Vec<crate::view::layout::GlyphRect> {
        self.view
            .query(|editor, layout| layout.glyph_rects_for_range(editor.document(), range, shaper))
    }

    fn rows_for_range_with(
        &mut self,
        range: Range,
        shaper: &dyn Shaper,
    ) -> Vec<crate::view::layout::RowRef> {
        self.view
            .query(|editor, layout| layout.rows_for_range(editor.document(), range, shaper))
    }

    fn hit_test_with(
        &mut self,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> (usize, crate::view::layout::Affinity) {
        self.view
            .query(|editor, layout| layout.hit_test(editor.document(), x, y, shaper))
    }

    fn exposed_nodes(&self) -> &[ExposedNode] {
        &self.last_nodes
    }

    fn insets_invalidator(&self) -> crate::view::node::InsetsInvalidator {
        self.view.layout.insets_invalidator()
    }

    fn adjacent_row_with(
        &mut self,
        row: crate::view::layout::RowRef,
        up: bool,
        goal_x: f32,
        shaper: &dyn Shaper,
    ) -> Option<crate::view::layout::RowRef> {
        self.view
            .query(|editor, layout| layout.adjacent_row(editor.document(), row, up, goal_x, shaper))
    }

    fn row_range_with(&mut self, row: crate::view::layout::RowRef, shaper: &dyn Shaper) -> Range {
        self.view
            .query(|editor, layout| layout.row_range(editor.document(), row, shaper))
    }
}

/// The front end a view keeps, reached whole ([`FrontEnd`]): what a test
/// reads and drives beside the view's own calls. A host reaches an extension through
/// [`EditorView::extension`] and [`EditorView::extension_mut`], and the
/// view's settings through [`EditorView::style`] and
/// [`EditorView::style_mut`].
#[cfg_attr(
    not(feature = "internals"),
    allow(dead_code, unreachable_pub, reason = "a reach-in for tests")
)]
pub trait ViewFrontEnd {
    /// The front end the view keeps: its theme, clock, sizing, caret,
    /// motion, gesture and extensions.
    fn front_end(&self) -> &FrontEnd;

    /// The front end the view keeps, to change.
    fn front_end_mut(&mut self) -> &mut FrontEnd;
}

impl ViewFrontEnd for EditorView {
    fn front_end(&self) -> &FrontEnd {
        self.view.front_end()
    }

    fn front_end_mut(&mut self) -> &mut FrontEnd {
        self.view.front_end_mut()
    }
}

impl EditorView {
    /// How the view looks and behaves: its cursor, page colors, reduced
    /// motion and theme.
    pub fn style(&self) -> ViewStyle<'_> {
        ViewStyle { editor: self }
    }

    /// Set how the view looks and behaves.
    pub fn style_mut(&mut self) -> ViewStyleMut<'_> {
        ViewStyleMut { editor: self }
    }

    /// The view's node views.
    pub fn nodes(&mut self) -> ViewNodes<'_> {
        ViewNodes { editor: self }
    }

    /// The view's first extension of type `E`: how a host drives the
    /// state of an extension its document's features gave the view
    /// ([`crate::Feature::extension`]). `None` when it has none.
    pub fn extension<E: Extension>(&self) -> Option<&E> {
        self.view.front_end().extension::<E>()
    }

    /// The view's first extension of type `E`, to change. Call
    /// `cx.notify()` after a change that shows.
    pub fn extension_mut<E: Extension>(&mut self) -> Option<&mut E> {
        self.view.front_end_mut().extension_mut::<E>()
    }
}
