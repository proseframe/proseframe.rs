use std::cell::Cell;
use std::rc::Rc;

use crate::adapter::front_end::View;
use crate::document::Backend;
#[cfg(feature = "internals")]
use crate::document::Read;
use crate::engine::{Command, Editor, Outcome};
use crate::model::{ModelError, Place, TextRange};
use crate::view::a11y::TextRunNode;
use crate::view::extension::PointerKind;
#[cfg(feature = "internals")]
use crate::view::frame::Prepared;
use crate::view::front_end::Bound;
#[cfg(feature = "internals")]
use crate::view::layout::DocumentLayout;
use crate::view::seam::{
    Area, ClipContent, Event, ImeAnswer, ImeQuery, Pointer, Response, Toolkit,
};
use crate::view::shaper::Shaper;
use crate::view::typography::Typography;

use crate::egui::a11y;
use crate::egui::fonts;
use crate::egui::ime;
use crate::egui::input;
use crate::egui::shaper::{EguiShaper, color32};
use crate::egui::toolkit::{EguiClipboard, EguiPlatform, EguiSurface};

#[derive(Clone, Copy, Debug)]
struct LastPress {
    point: (f32, f32),
    time: f64,
    count: usize,
}

#[derive(Clone, Copy, Debug)]
struct ClickTiming {
    max_dist: f32,
    max_delay: f64,
    now: f64,
}

#[derive(Debug, Default)]
struct Taken {
    changed: u64,
    failures: Vec<ModelError>,
    forwarded: Vec<Command>,
    height: Option<f32>,
}

impl Taken {
    fn add(&mut self, response: Response) {
        self.changed += response.changed;
        self.failures.extend(response.failed);
        self.forwarded.extend(response.forwarded);
        if response.height.is_some() {
            self.height = response.height;
        }
    }
}

struct Pass {
    id: egui::Id,
    shaper: Rc<EguiShaper>,
    platform: EguiPlatform,
}

/// An egui widget over the editor.
///
/// Everything a view carries between events beside the engine and the
/// layout is the `FrontEnd` it dereferences to (`widget.set_theme(..)`,
/// `widget.frame_state()`, `widget.input_owner()`,
/// `widget.is_editable()`, `widget.set_clock(..)`,
/// `widget.extension::<E>()`). Three of its settings are kept by the pass:
///
/// - `scale` is egui's `pixels_per_point`, read from the context every
///   pass. A change re-shapes every block, because egui lays a glyph out
///   at a whole **physical** pixel and a galley is only correct at the
///   scale it was made at.
/// - `focused` is egui's own focus, read every pass; setting it is
///   only useful in a headless test that draws without running a pass.
/// - `clock` is the document's session clock ([`crate::document::Session`]),
///   read as each event is handled and as each frame is drawn. A headless test puts a
///   [`crate::view::clock::ManualClock`] there.
///
/// A widget made with [`EditorWidget::new`] shows a shared document: any
/// number of widgets of one document, in one window or several, share its
/// selection, its Undo and its composition, and the focused one takes the
/// keys and the input method. A change made anywhere (another widget, a
/// button, code holding the document) asks egui to repaint the widget's
/// context, even before its first pass. The response is
/// [`egui::Response::changed`] on the pass after a change to the content,
/// whoever made it, so with two widgets of one document one edit is
/// announced by each; work that belongs to the document observes it
/// instead ([`crate::Document::observe`]).
///
/// The widget is Proseframe's egui adapter on the front-end seam
/// ([`crate::adapter::front_end::View`]): each pass hands the view its
/// input events first, then measures a fitted view and allocates its
/// space, then draws one frame.
#[derive(Debug)]
pub struct EditorWidget {
    view: View,
    /// Take focus on the first pass, so the window can be typed in
    /// without being clicked first. egui's focus is otherwise entirely in
    /// charge: clicking another widget takes it away.
    pub autofocus: bool,
    id_salt: Option<egui::Id>,
    shaper: Option<Rc<EguiShaper>>,
    last_press: Option<LastPress>,
    pointer_down: bool,
    focus_requested: bool,
    clipboard: EguiClipboard,
    /// What a screen reader calls the editor.
    pub a11y_label: Option<String>,
    a11y_runs: Vec<a11y::RunSpan>,
    a11y_text_runs: Vec<TextRunNode>,
    a11y_keys: Vec<(egui::accesskit::NodeId, u64)>,
    node_id: Option<egui::Id>,
    rect: Option<egui::Rect>,
    deferred: Option<(u64, Vec<egui::Event>)>,
    pub(super) hosting: super::node::Hosting,
    taken: Taken,
    wakes: Rc<Cell<u64>>,
}

fn kit<'a>(pass: &'a mut Pass, clipboard: &'a mut EguiClipboard) -> Toolkit<'a> {
    Toolkit {
        shaper: pass.shaper.as_ref(),
        clipboard,
        platform: &mut pass.platform,
    }
}

impl EditorWidget {
    /// A widget over a shared document, set in the faces this crate ships
    /// ([`fonts::typography`]; [`WidgetStyleMut::set_typography`](crate::egui::WidgetStyleMut::set_typography) for other
    /// sizes): one view of `doc` among any number. It keeps `ctx`, the
    /// context it is shown in, and asks it for a repaint for every change to
    /// the document made outside its own pass, even before the first one.
    /// Dropping the widget ends its subscription.
    ///
    /// ```ignore
    /// let mut widget = EditorWidget::new(doc.clone(), ui.ctx());
    /// widget.ui(ui);
    /// ```
    ///
    /// The faces are added to the context on the first pass
    /// ([`crate::egui::fonts`]); there is no font step.
    ///
    /// # Panics
    ///
    /// When made from inside a call on the document (an edit's closure).
    pub fn new<B: Backend>(doc: crate::Document<B>, ctx: &egui::Context) -> EditorWidget {
        let wakes = Rc::new(Cell::new(0));
        let wake = {
            let (ctx, wakes) = (ctx.clone(), wakes.clone());
            move || {
                wakes.set(wakes.get() + 1);
                ctx.request_repaint();
            }
        };
        let view = View::new(&doc, fonts::typography(), wake);
        EditorWidget::assemble(view, wakes)
    }

    fn assemble(view: View, wakes: Rc<Cell<u64>>) -> EditorWidget {
        EditorWidget {
            view,
            autofocus: true,
            id_salt: None,
            shaper: None,
            last_press: None,
            pointer_down: false,
            focus_requested: false,
            clipboard: EguiClipboard::default(),
            a11y_label: Some("Document".to_owned()),
            a11y_runs: Vec::new(),
            a11y_text_runs: Vec::new(),
            a11y_keys: Vec::new(),
            node_id: None,
            rect: None,
            deferred: None,
            hosting: super::node::Hosting::default(),
            taken: Taken::default(),
            wakes,
        }
    }

    /// The layout cache: this widget's, as of its last pass or the last
    /// question asked of it.
    #[cfg(feature = "internals")]
    pub fn layout(&self) -> &DocumentLayout {
        self.view.layout()
    }

    /// The layout cache, mutably.
    #[cfg(feature = "internals")]
    pub fn layout_mut(&mut self) -> &mut DocumentLayout {
        self.view.layout_mut()
    }

    /// `f` over the layout and the document, the layout first brought up to
    /// date with it: for a geometry question between passes
    /// (`layout.bounds_for_position(&doc, pos, shaper)`).
    ///
    /// # Panics
    ///
    /// From inside a call on the widget's shared document.
    #[cfg(feature = "internals")]
    pub fn with_layout<R>(&mut self, f: impl FnOnce(&mut DocumentLayout, Read<'_>) -> R) -> R {
        self.bound(|bound| f(bound.layout, Read::new(bound.editor)))
    }

    /// How many repaints the widget asked egui for because its document
    /// changed outside its own pass, over its life.
    #[doc(hidden)]
    pub fn document_wakes(&self) -> u64 {
        self.wakes.get()
    }

    pub(crate) fn read_engine<R>(&mut self, f: impl FnOnce(&Editor) -> R) -> R {
        self.bound(|bound| f(bound.editor))
    }

    #[cfg(feature = "internals")]
    pub(crate) fn with_engine<R>(&mut self, f: impl FnOnce(&mut Editor) -> R) -> R {
        self.bound(|bound| f(bound.editor))
    }

    /// Make the widget's egui id from `salt` within the `Ui` it is shown
    /// in, as `TextEdit::id_salt` does.
    ///
    /// Without one the widget takes the `Ui`'s next automatic id, so two
    /// widgets in one `Ui` never share an id (and with it egui's focus,
    /// and every key typed into either). An automatic id belongs to the
    /// widget's place among the `Ui`'s widgets, so a host whose widgets
    /// can change order between passes gives each its own salt; focus
    /// then stays with the same document.
    #[must_use]
    pub fn id_salt(mut self, salt: impl egui::AsIdSalt) -> EditorWidget {
        self.id_salt = Some(egui::Id::new(salt));
        self
    }

    fn pass_id(&self, ui: &mut egui::Ui) -> egui::Id {
        match self.id_salt {
            Some(salt) => ui.make_persistent_id(salt),
            None => {
                let id = ui.next_auto_id();
                ui.skip_ahead_auto_ids(1);
                id
            }
        }
    }

    fn bound<R>(&mut self, f: impl FnOnce(&mut Bound<'_>) -> R) -> R {
        self.view.with_bound(f)
    }

    pub(crate) fn view_mut(&mut self) -> &mut View {
        &mut self.view
    }

    pub(crate) fn set_typography(&mut self, typography: Typography) {
        self.view.layout_mut().set_typography(typography);
    }

    pub(crate) fn set_empty_hint(&mut self, hint: Option<String>) {
        self.view.layout_mut().set_empty_hint(hint);
    }

    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub(crate) fn set_reflow(&mut self, on: bool) {
        self.bound(|bound| bound.set_reflow(on));
    }

    /// Animate the changes to the document the view takes in until its
    /// next frame ([`Bound::animate_next_edit`]): call it before an edit
    /// of the host's own (a paragraph split or joined, words moved to the
    /// next block) and the page slides and fades from what it was to what
    /// the edit made of it, in one motion with any change of what is
    /// hidden or of the presentation made with it. Nothing with the motion
    /// off; typing and the view's own commands never animate.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn animate_next_edit(&mut self) {
        self.bound(|bound| bound.animate_next_edit());
    }

    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub(crate) fn set_animate_undo_redo(&mut self, on: bool) {
        self.bound(|bound| bound.set_animate_undo_redo(on));
    }

    /// Run the last motion of hiding and showing again from its start, if
    /// the page it ended on is still the one on screen
    /// ([`Bound::replay_reflow`]). Answers whether it did; egui is asked
    /// for a pass.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn replay_reflow(&mut self) -> bool {
        let replayed = self.bound(|bound| bound.replay_reflow());
        if replayed && let Some(shaper) = &self.shaper {
            shaper.context().request_repaint();
        }
        replayed
    }

    /// How many HTML flavors the seam offered that egui had nowhere to
    /// put, over the widget's life: the measure of what this clipboard
    /// cannot carry, for the tests.
    #[doc(hidden)]
    pub fn dropped_html(&self) -> usize {
        self.clipboard.dropped_html
    }

    /// The front end the widget keeps, whole: what a test reads beside the
    /// widget's own calls.
    #[cfg(feature = "internals")]
    pub fn front_end(&self) -> &crate::view::front_end::FrontEnd {
        self.view.front_end()
    }

    /// The front end the widget keeps, to change.
    #[cfg(feature = "internals")]
    pub fn front_end_mut(&mut self) -> &mut crate::view::front_end::FrontEnd {
        self.view.front_end_mut()
    }

    pub(crate) fn set_theme(&mut self, theme: crate::view::theme::Theme) {
        self.view.front_end_mut().set_theme(theme);
    }

    pub(crate) fn set_text_input(&mut self, on: bool) {
        self.view.front_end_mut().set_text_input(on);
    }

    pub(crate) fn set_input_owner(&mut self, input: crate::view::extension::InputOwner) {
        self.bound(|bound| bound.set_input_owner(input));
    }

    /// Run a command, as a toolbar button does: the change records go to
    /// the layout, so only the blocks the model reports as changed lose
    /// their layout, and then the caret is revealed, the blink restarts
    /// and the goal column is dropped as after a keystroke. The engine is told the
    /// widget's clock first, for undo grouping. GPUI's
    /// `EditorView::execute` is the same call.
    ///
    /// A command that changed the document makes the next pass's
    /// response [`egui::Response::changed`], and egui is asked for that
    /// pass: a button drawn after the widget would otherwise leave the
    /// change on screen only when something else wakes the window.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]); a refused command is
    /// `Ok(Outcome::Rejected(..))`.
    pub fn execute(&mut self, command: Command) -> crate::model::Result<Outcome> {
        self.bound(|bound| bound.parts().execute(command))
    }

    /// The shaper the last frame used, for a geometry query outside one.
    #[cfg(feature = "internals")]
    pub fn shaper(&self) -> Option<Rc<EguiShaper>> {
        self.shaper.clone()
    }

    /// The engine or store errors the passes met since the last call
    /// (`FrontEnd::take_failures`): an edit a keystroke, typed, pasted
    /// or composed text, a pointer gesture or an assistive technology's
    /// action asked for that failed. A command the engine refuses is not a
    /// failure.
    pub fn take_failures(&mut self) -> Vec<ModelError> {
        let mut failures = std::mem::take(&mut self.taken.failures);
        failures.extend(self.view.front_end_mut().take_failures());
        failures
    }

    /// The commands the passes handed on since the last call, for a
    /// widget bound to a field of another document
    /// (`FrontEnd::take_forwarded`).
    pub fn take_forwarded(&mut self) -> Vec<Command> {
        let mut forwarded = std::mem::take(&mut self.taken.forwarded);
        forwarded.extend(self.view.front_end_mut().take_forwarded());
        forwarded
    }

    /// The new height of a widget fitted to its content, when it changed
    /// since the last call (`FrontEnd::take_height_change`).
    pub fn take_height_change(&mut self) -> Option<f32> {
        let stashed = self.taken.height.take();
        self.view.front_end_mut().take_height_change().or(stashed)
    }

    /// The place a screen point hits, as of the last pass: in the
    /// paragraph under it, at the nearest caret stop.
    pub fn place_for_point(&mut self, point: egui::Pos2, shaper: &dyn Shaper) -> Place {
        let origin = self.origin();
        let (x, y) = (point.x - origin.0, point.y - origin.1);
        self.bound(|bound| {
            let doc = bound.editor.document();
            doc.place_at_position(bound.layout.position_for_point(doc, x, y, shaper))
        })
    }

    /// The caret rectangle at `place`, in screen coordinates as of the
    /// last pass. `None` for a place whose paragraph changed or went.
    pub fn bounds_for_place(&mut self, place: &Place, shaper: &dyn Shaper) -> Option<egui::Rect> {
        let rect = self.bound(|bound| {
            let doc = bound.editor.document();
            let pos = doc.place_position(place).ok()?;
            Some(bound.layout.bounds_for_position(doc, pos, shaper))
        })?;
        Some(self.on_screen(rect))
    }

    /// The selection rectangles of `range`, in screen coordinates as of
    /// the last pass. None for a range whose ends' paragraphs changed or
    /// went.
    pub fn rects_for(&mut self, range: &TextRange, shaper: &dyn Shaper) -> Vec<egui::Rect> {
        let rects = self.bound(|bound| {
            let doc = bound.editor.document();
            match doc.range_positions(range) {
                Ok(range) => bound.layout.rects_for_range(doc, range, shaper),
                Err(_) => Vec::new(),
            }
        });
        rects.into_iter().map(|r| self.on_screen(r)).collect()
    }

    /// Ask the next pass to scroll `range` into view.
    ///
    /// # Errors
    ///
    /// The [`crate::model::PlaceError`] of an end whose paragraph changed
    /// or went.
    pub fn reveal(&mut self, range: &TextRange) -> Result<(), crate::model::PlaceError> {
        let range = self.read_engine(|editor| editor.document().range_positions(range))?;
        self.view.front_end_mut().reveal.range(range);
        Ok(())
    }

    fn on_screen(&self, rect: crate::view::layout::Rect) -> egui::Rect {
        let origin = self.origin();
        egui::Rect::from_min_size(
            egui::pos2(origin.0 + rect.x, origin.1 + rect.y),
            egui::vec2(rect.width, rect.height),
        )
    }

    /// The run nodes of the last pass that built an accessibility tree.
    #[cfg(feature = "internals")]
    pub fn a11y_runs(&self) -> &[a11y::RunSpan] {
        &self.a11y_runs
    }

    /// The runs those node ids name, in the same order: the neutral
    /// description [`crate::adapter::front_end::a11y`] built, which an incoming
    /// request's positions are mapped back through.
    #[cfg(feature = "internals")]
    pub fn a11y_text_runs(&self) -> &[TextRunNode] {
        &self.a11y_text_runs
    }

    /// The editor's own node in the last pass's AccessKit tree: the
    /// `MultilineTextInput` the run nodes hang off and every action is
    /// aimed at. `None` before the first pass.
    #[cfg(feature = "internals")]
    pub fn a11y_node(&self) -> Option<egui::accesskit::NodeId> {
        self.node_id.map(|id| id.accesskit_id())
    }

    /// The widget's own egui id, as of the last pass. A run node's id is
    /// derived from it ([`crate::egui::a11y::run_id`]).
    #[cfg(feature = "internals")]
    pub fn node_id(&self) -> Option<egui::Id> {
        self.node_id
    }

    /// Show the document in the space the `Ui` has left, and take its
    /// input. The response is [`egui::Response::changed`] on a pass in
    /// which the document changed (one or more transactions: a keystroke,
    /// typed or pasted text, an undo, a change the host or an extension
    /// made since the last pass), and not for a selection that only
    /// moved ([`crate::extension::layout::DocumentLayout::document_changes`]).
    ///
    /// Fitted to its content (`FrontEnd::set_sizing`), the widget takes
    /// the `Ui`'s available width and the height its content takes at it
    /// once the pass's events are handled, so an edit that adds or removes
    /// a line takes its new height in the pass of the edit, and the
    /// widgets after it are laid out below that height in the same pass.
    /// The pass's pointer events are resolved against the rectangle the
    /// last pass drew in, which is where they landed. The response's
    /// rectangle is the new size, a change of height is also
    /// [`EditorWidget::take_height_change`]'s to announce, and what it
    /// reveals (the caret, below the maximum height) goes to the enclosing
    /// `ScrollArea` through [`egui::Ui::scroll_to_rect`].
    ///
    /// An engine or store error one of the pass's events met (a keystroke,
    /// typed, pasted or composed text, a pointer gesture, an assistive
    /// technology's action whose edit failed) does not stop the pass: it
    /// is kept for [`EditorWidget::take_failures`], which a host asks
    /// after the pass to log or report it. A command the engine refuses is
    /// not a failure.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> egui::Response {
        if self.view.front_end().sizing().fit().is_none() {
            let (_, rect) = ui.allocate_space(ui.available_size());
            return self.show_in(ui, rect);
        }
        let id = match self.id_salt {
            Some(salt) => ui.make_persistent_id(salt),
            None => {
                ui.skip_ahead_auto_ids(1);
                ui.next_auto_id()
            }
        };
        self.pass(ui, id, None)
    }

    /// Show the document in a rectangle of the `Ui`'s layer, and take its
    /// input. The response is `changed()` as [`EditorWidget::ui`]'s is.
    pub fn show_in(&mut self, ui: &mut egui::Ui, rect: egui::Rect) -> egui::Response {
        let id = self.pass_id(ui);
        self.pass(ui, id, Some(rect))
    }

    fn fallback_height(&self) -> f32 {
        self.view.front_end().fitted_height().unwrap_or_else(|| {
            let typography = self.view.typography();
            let fit = self.view.front_end().sizing().fit().unwrap_or_default();
            fit.clamp(typography.body_line_height + 2.0 * typography.padding)
        })
    }

    fn pass(&mut self, ui: &mut egui::Ui, id: egui::Id, at: Option<egui::Rect>) -> egui::Response {
        self.node_id = Some(id);
        let ctx = ui.ctx().clone();
        if !fonts::ensure(&ctx) {
            let rect = at.unwrap_or_else(|| {
                let size = egui::vec2(ui.available_width(), self.fallback_height());
                ui.allocate_space(size).1
            });
            let response = ui.interact(rect, id, egui::Sense::click_and_drag());
            ui.painter().with_clip_rect(rect).rect_filled(
                rect,
                0,
                color32(self.view.front_end().theme().background),
            );
            let pass = ctx.cumulative_pass_nr();
            let events = ui.input(|i| i.events.clone());
            self.deferred = Some((pass, events));
            ctx.request_discard("proseframe adds its fonts");
            ctx.request_repaint();
            return response;
        }

        let scale = ctx.pixels_per_point();
        self.view.front_end_mut().set_scale(scale);
        let shaper = Rc::new(EguiShaper::new(ctx.clone(), self.view.typography().clone()));
        self.shaper = Some(Rc::clone(&shaper));
        let mut pass = Pass {
            id,
            shaper,
            platform: EguiPlatform::new(ctx.clone(), id),
        };
        let mut taken = Taken::default();
        let interacted = at.map(|rect| ui.interact(rect, id, egui::Sense::click_and_drag()));
        let seen = at.or(self.rect);

        self.wheel(ui, seen, &mut pass, &mut taken);
        self.take_focus_state(ui, &mut pass, &mut taken);
        let a11y_on = a11y::active(&ctx, id);
        self.handle_events(ui, seen, &mut pass, &mut taken);

        let rect = match at {
            Some(rect) => rect,
            None => {
                let width = ui.available_width();
                let mut kit = kit(&mut pass, &mut self.clipboard);
                let height = self.view.measure(width, &mut kit).height;
                ui.allocate_space(egui::vec2(width, height)).1
            }
        };
        let response =
            interacted.unwrap_or_else(|| ui.interact(rect, id, egui::Sense::click_and_drag()));
        self.rect = Some(rect);

        let visible = ui.clip_rect().intersect(rect);
        let mut area = Area::new((rect.left(), rect.top()), (rect.width(), rect.height()));
        area.scale = scale;
        area.window_focused = ui.input(|i| i.focused);
        area.visible = Some((visible.top(), visible.bottom()));
        area.accessible = a11y_on;
        let mut surface = EguiSurface::new(ui.painter().clone());
        let framed = {
            let mut kit = kit(&mut pass, &mut self.clipboard);
            self.view.frame(area, &mut kit, &mut surface)
        };
        if let Some(reveal) = framed.host_reveal {
            ui.scroll_to_rect(
                egui::Rect::from_min_size(
                    rect.min + egui::vec2(reveal.x, reveal.y),
                    egui::vec2(reveal.width, reveal.height),
                ),
                None,
            );
        }
        if let Some(dy) = framed.host_scroll {
            ui.scroll_with_delta_animation(
                egui::vec2(0.0, -dy),
                egui::style::ScrollAnimation::none(),
            );
            ctx.request_repaint();
        }

        if self.view.front_end().is_focused() && self.view.front_end().accepts_input() {
            let mut kit = kit(&mut pass, &mut self.clipboard);
            if let ImeAnswer::Rect(caret) = self.view.ime_query(ImeQuery::CandidateRect, &mut kit) {
                ui.output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput {
                        purpose: egui::IMEPurpose::Normal,
                        rect,
                        cursor_rect: egui::Rect::from_min_size(
                            egui::pos2(caret.x, caret.y),
                            egui::vec2(caret.width, caret.height),
                        ),
                        should_interrupt_composition: false,
                    });
                });
            }
        }

        let clip = ui.clip_rect().intersect(rect);
        let typography = self.view.typography().clone();
        self.hosting
            .show(ui, id, &framed.nodes, &typography, framed.origin, clip);
        if framed.again() {
            ctx.request_discard("proseframe asks a node's insets again");
            ctx.request_repaint();
        }

        if a11y_on && let Some(accessible) = &framed.accessible {
            self.expose_a11y(ui, id, &accessible.snapshot.runs);
        }

        if let Some(text) = self.clipboard.copied.take() {
            ctx.copy_text(text);
        }
        if response.contains_pointer() {
            ctx.set_cursor_icon(input::cursor_icon(pass.platform.cursor));
        }
        taken.add(framed.response);
        let changed = taken.changed > 0;
        self.taken.failures.append(&mut taken.failures);
        self.taken.forwarded.append(&mut taken.forwarded);
        if taken.height.is_some() {
            self.taken.height = taken.height;
        }
        let mut response = response;
        if changed {
            response.mark_changed();
        }
        response
    }

    fn expose_a11y(&mut self, ui: &mut egui::Ui, id: egui::Id, runs: &[TextRunNode]) {
        let label = self.a11y_label.clone();
        let Some(tree) = self
            .view
            .accessibility(label.as_deref().unwrap_or(""), 1.0, &|key| {
                id.with(key).accesskit_id()
            })
        else {
            return;
        };
        a11y::push_tree(ui, id, &tree, label.as_deref());
        self.a11y_keys = tree.nodes.iter().map(|node| (node.id, node.key)).collect();
        self.a11y_runs = a11y::spans(id, runs);
        self.a11y_text_runs = runs.to_vec();
    }

    fn wheel(
        &mut self,
        ui: &mut egui::Ui,
        rect: Option<egui::Rect>,
        pass: &mut Pass,
        taken: &mut Taken,
    ) {
        let Some(rect) = rect else {
            return;
        };
        if !ui.rect_contains_pointer(rect) {
            return;
        }
        let delta = ui.input_mut(|i| {
            let delta = i.smooth_scroll_delta.y;
            i.smooth_scroll_delta.y = 0.0;
            delta
        });
        if delta != 0.0 {
            let mut kit = kit(pass, &mut self.clipboard);
            taken.add(self.view.event(Event::Wheel { dy: -delta }, &mut kit));
        }
    }

    fn take_focus_state(&mut self, ui: &mut egui::Ui, pass: &mut Pass, taken: &mut Taken) {
        let id = pass.id;
        if self.autofocus && !self.focus_requested {
            self.focus_requested = true;
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focused = ui.memory(|m| m.has_focus(id));
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
        }
        if focused != self.view.front_end().is_focused() {
            let mut kit = kit(pass, &mut self.clipboard);
            taken.add(self.view.event(Event::Focus(focused), &mut kit));
        }
    }

    fn handle_events(
        &mut self,
        ui: &mut egui::Ui,
        rect: Option<egui::Rect>,
        pass: &mut Pass,
        taken: &mut Taken,
    ) {
        let deferred = match self.deferred.take() {
            Some((at, events)) if at + 1 == ui.ctx().cumulative_pass_nr() => events,
            _ => Vec::new(),
        };
        let earlier = deferred.len();
        let mut events = deferred;
        events.extend(ui.input(|i| i.events.clone()));
        if events.is_empty() {
            return;
        }
        let mac = self.view.front_end().platform().is_mac();
        let modifiers = ui.input(|i| i.modifiers);
        let now = ui.input(|i| i.time);
        let (max_dist, max_delay) = ui.ctx().options(|o| {
            (
                o.input_options.max_click_dist,
                o.input_options.max_double_click_delay,
            )
        });
        let timing = ClickTiming {
            max_dist,
            max_delay,
            now,
        };
        let id = pass.id;
        let inside = |ui: &egui::Ui, hosting: &super::node::Hosting, at: egui::Pos2| {
            rect.is_some_and(|rect| is_mine(ui, rect, at)) && !hosting.takes(ui.ctx(), id, at)
        };

        let mut consumed = vec![false; events.len()];
        let mut ime_took_text = false;
        for (i, event) in events.iter().enumerate() {
            let focused = self.view.front_end().is_focused();
            let response = match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let inside = inside(ui, &self.hosting, *pos);
                    let kind = if *pressed {
                        PointerKind::Down
                    } else {
                        PointerKind::Up
                    };
                    let mut pointer = Pointer::new(kind, (pos.x, pos.y));
                    pointer.button = input::pointer_button(*button);
                    pointer.modifiers = input::modifiers(*modifiers, mac);
                    pointer.inside = inside;
                    if *pressed {
                        if !inside {
                            continue;
                        }
                        self.pointer_down = true;
                        pointer.clicks = Some(self.click_count((pos.x, pos.y), timing));
                    } else {
                        self.pointer_down = false;
                    }
                    let mut kit = kit(pass, &mut self.clipboard);
                    self.view.event(Event::Pointer(pointer), &mut kit)
                }
                egui::Event::PointerMoved(pos) => {
                    let mut pointer = Pointer::new(PointerKind::Move, (pos.x, pos.y));
                    pointer.button = self
                        .pointer_down
                        .then_some(crate::view::extension::PointerButton::Left);
                    pointer.modifiers = input::modifiers(modifiers, mac);
                    pointer.inside = inside(ui, &self.hosting, *pos);
                    let mut kit = kit(pass, &mut self.clipboard);
                    let mut response = self.view.event(Event::Pointer(pointer), &mut kit);
                    response.consumed = false;
                    response
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let Some(keystroke) = input::to_engine_keystroke(*key, *modifiers, mac) else {
                        continue;
                    };
                    let mut kit = kit(pass, &mut self.clipboard);
                    self.view.event(Event::Key(keystroke), &mut kit)
                }
                egui::Event::Text(text) if focused => {
                    let alt_graph = modifiers.alt && modifiers.ctrl && !modifiers.mac_cmd;
                    let shortcut =
                        !alt_graph && (modifiers.ctrl || modifiers.mac_cmd || modifiers.command);
                    if shortcut || ime_took_text || !input::is_typable(text) {
                        continue;
                    }
                    let mut kit = kit(pass, &mut self.clipboard);
                    self.view.event(Event::Text(text.clone()), &mut kit)
                }
                egui::Event::Paste(text) if focused => {
                    let content = ClipContent {
                        text: Some(text.clone()),
                        ..ClipContent::default()
                    };
                    let mut kit = kit(pass, &mut self.clipboard);
                    self.view.event(Event::Paste(content), &mut kit)
                }
                egui::Event::Copy if focused => {
                    let mut kit = kit(pass, &mut self.clipboard);
                    self.view.event(Event::Copy, &mut kit)
                }
                egui::Event::Cut if focused => {
                    let mut kit = kit(pass, &mut self.clipboard);
                    self.view.event(Event::Cut, &mut kit)
                }
                egui::Event::Ime(event) if focused => {
                    let mut kit = kit(pass, &mut self.clipboard);
                    let composing = matches!(
                        self.view.ime_query(ImeQuery::Marked, &mut kit),
                        ImeAnswer::Marked(Some(_))
                    );
                    let Some(step) = ime::intent(event, composing).map(ime::Intent::into_event)
                    else {
                        continue;
                    };
                    let response = self.view.ime(step, &mut kit);
                    ime_took_text |=
                        response.consumed && matches!(event, egui::ImeEvent::Commit(_));
                    response
                }
                egui::Event::AccessKitActionRequest(request)
                    if request.target_tree == egui::accesskit::TreeId::ROOT
                        && (request.target_node == id.accesskit_id()
                            || (request.action == egui::accesskit::Action::ScrollIntoView
                                && self
                                    .a11y_runs
                                    .iter()
                                    .any(|r| r.node == request.target_node))) =>
                {
                    let Some(action) = a11y::action(request, &self.a11y_keys) else {
                        continue;
                    };
                    let mut kit = kit(pass, &mut self.clipboard);
                    let mut response = self.view.accessibility_action(action, &mut kit);
                    response.consumed = true;
                    response
                }
                _ => continue,
            };
            consumed[i] = response.consumed;
            taken.add(response);
        }

        if consumed[earlier..].iter().any(|c| *c) {
            let mut taken = consumed.into_iter().skip(earlier);
            ui.input_mut(|i| {
                if i.events.len() == events.len() - earlier {
                    i.events.retain(|_| !taken.next().unwrap_or(false));
                }
            });
        }
    }

    fn click_count(&mut self, point: (f32, f32), timing: ClickTiming) -> usize {
        let ClickTiming {
            max_dist,
            max_delay,
            now,
        } = timing;
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1) <= max_dist;
        let count = match self.last_press {
            Some(last) if now - last.time <= max_delay && near(last.point, point) => last.count + 1,
            _ => 1,
        };
        self.last_press = Some(LastPress {
            point,
            time: now,
            count,
        });
        count
    }

    /// Begin a gesture owned by the installed extension of type `E`
    /// ([`crate::extension::Gesture`]): what a widget shown in a node
    /// calls from its own press (a grip), since it may stop being shown
    /// before the drag ends (scrolled off, collapsed). The editor widget
    /// takes egui's drag (`Context::set_dragged_id`) and holds it until the
    /// release, so the drag outlives the widget it started on; every move
    /// and the release reach `E`'s
    /// [`crate::extension::Extension::gesture`] wherever the pointer
    /// is, the editor takes no press, and Escape cancels it (the editor
    /// takes focus). Answers false when no extension of type `E` is
    /// installed, or before the widget's first pass.
    #[cfg(feature = "internals")]
    pub fn begin_gesture<E: crate::view::extension::Extension>(
        &mut self,
        gesture: crate::view::extension::Gesture,
        ctx: &egui::Context,
    ) -> bool {
        let Some(id) = self.node_id else {
            return false;
        };
        if !self.bound(|bound| bound.begin_gesture::<E>(gesture)) {
            return false;
        }
        ctx.set_dragged_id(id);
        ctx.memory_mut(|memory| memory.request_focus(id));
        self.view.front_end_mut().set_focused(true);
        self.pointer_down = true;
        ctx.request_repaint();
        true
    }

    pub(crate) fn node_room(
        &mut self,
        ctx: &egui::Context,
        node: crate::engine::NodeRef,
    ) -> Option<f32> {
        let shaper = self.shaper_for(ctx);
        self.bound(|bound| {
            bound
                .layout
                .node_room(bound.editor.document(), node, &shaper)
        })
    }

    /// Paint the image of `node` ([`crate::extension::layout::NodeImage`]) on
    /// `painter`, any layer the host picks (a `Foreground` or `Tooltip`
    /// order layer that follows the pointer while it drags the node), its
    /// node-local `(0, 0)` and its scale where `transform` puts them, at
    /// `opacity`: what a host's lifted card draws. Its text, marks, atoms,
    /// tables, renderers and node views' drawing at the node's current wrap
    /// width; never the caret, the selection, an extension's layer or a
    /// node's widgets. Clipped only by `painter`. Nothing is drawn for a
    /// node not found.
    ///
    /// # Errors
    ///
    /// [`crate::adapter::front_end::paint::ImageRefusal::Scale`] for a scale that is not
    /// finite and above 0, and `Translation` for a place that is not
    /// finite: egui's `TSTransform` has no rotation, so none is offered.
    #[cfg(feature = "internals")]
    pub fn paint_node_image(
        &mut self,
        painter: &egui::Painter,
        node: crate::engine::NodeRef,
        transform: egui::emath::TSTransform,
        opacity: f32,
    ) -> Result<(), crate::view::paint::ImageRefusal> {
        crate::view::paint::ImageTransform::at(transform.translation.x, transform.translation.y)
            .scaled(transform.scaling)
            .with_opacity(opacity)
            .check(true, false)?;
        let shaper = self.shaper_for(painter.ctx());
        let Some(image) = self.bound(|bound| {
            bound
                .layout
                .node_image(bound.editor.document(), node, &shaper)
        }) else {
            return Ok(());
        };
        let (width, height) = image.size();
        let mut frame = crate::view::extension::Frame::new(crate::view::layout::Rect::new(
            0.0, 0.0, width, height,
        ));
        frame.theme = self.view.front_end().theme();
        let mut surface = EguiSurface::new(painter.clone()).transformed(transform);
        crate::view::seam::paint_image(
            &image,
            (frame, (0.0, 0.0), opacity),
            self.view.typography(),
            &shaper,
            &mut surface,
        );
        Ok(())
    }

    pub(crate) fn set_presentation(
        &mut self,
        presentation: crate::view::presentation::Presentation,
    ) {
        self.bound(|bound| bound.set_presentation(presentation));
    }

    /// The gaps the presentation opens, as the last pass placed them, on
    /// the **screen** ([`crate::extension::layout::DocumentLayout::gap_frames`]):
    /// each one's index in the presentation's gaps and its frame.
    #[cfg(feature = "internals")]
    pub fn gap_frames(&mut self) -> Vec<(usize, egui::Rect)> {
        let (x, y) = self.origin();
        self.view
            .layout_mut()
            .gap_frames()
            .into_iter()
            .map(|(gap, frame)| {
                (
                    gap,
                    egui::Rect::from_min_size(
                        egui::pos2(x + frame.x, y + frame.y),
                        egui::vec2(frame.width, frame.height),
                    ),
                )
            })
            .collect()
    }

    /// The gap cursor's line as the pass draws it
    /// ([`crate::adapter::front_end::editing::EditState::gap_cursor_rect`]), on the
    /// **screen**: `None` when the selection is not a valid gap cursor or
    /// the widget takes no input (the pass draws none then). From the
    /// current layout and the column's place as of the last pass.
    #[cfg(feature = "internals")]
    pub fn gap_cursor_frame(&mut self) -> Option<egui::Rect> {
        if !self.view.front_end().accepts_input() {
            return None;
        }
        let rect =
            self.bound(|bound| bound.core.edit.gap_cursor_rect(bound.editor, bound.layout))?;
        let (x, y) = self.origin();
        Some(egui::Rect::from_min_size(
            egui::pos2(x + rect.x, y + rect.y),
            egui::vec2(rect.width, rect.height),
        ))
    }
}

impl EditorWidget {
    crate::model::pub_for_internals! {
        fn origin(&self) -> (f32, f32) {
            self.view.origin()
        }

        fn shaper_for(&self, ctx: &egui::Context) -> EguiShaper {
            EguiShaper::new(ctx.clone(), self.view.typography().clone())
        }

    }

    /// How tall the widget is at `width` fitted to its content, laid out
    /// with `ctx`'s fonts: what its next pass allocates. `None` before
    /// the fonts are in.
    #[cfg(feature = "internals")]
    pub fn measure(&mut self, ctx: &egui::Context, width: f32) -> Option<crate::view::fit::Fitted> {
        if !fonts::ensure(ctx) {
            return None;
        }
        self.view.front_end_mut().set_scale(ctx.pixels_per_point());
        let id = self.node_id.unwrap_or(egui::Id::NULL);
        let mut pass = Pass {
            id,
            shaper: Rc::new(self.shaper_for(ctx)),
            platform: EguiPlatform::new(ctx.clone(), id),
        };
        let mut kit = kit(&mut pass, &mut self.clipboard);
        Some(self.view.measure(width, &mut kit))
    }

    /// A frame that draws nothing, at `size`, with `shaper`: its
    /// [`Prepared`] handed back, for a test to read the steps and the
    /// geometry a pass would have painted.
    #[cfg(feature = "internals")]
    pub fn prepare(&mut self, shaper: &dyn Shaper, size: (f32, f32)) -> Prepared {
        self.bound(|bound| bound.prepare(shaper, size))
    }
}

fn is_mine(ui: &egui::Ui, rect: egui::Rect, point: egui::Pos2) -> bool {
    ui.clip_rect().intersect(rect).contains(point)
        && ui.ctx().layer_id_at(point) == Some(ui.layer_id())
}
