use std::ops::Range as StdRange;
use std::time::Instant;

use crate::engine::{Applied, ClipboardPayload, Command, Editor, Granularity, Keystroke, Outcome};
use crate::model::ModelError;

use crate::view::autoscroll::{DragScroll, autoscroll_velocity, edge_velocity};
use crate::view::blink::Blink;
use crate::view::clipboard::{ClipboardCache, Copied, PastePayload, Pasteboard};
use crate::view::editing::EditState;
use crate::view::extension::{
    Autoscroll, CursorIcon, Dispatch, Effects, Extension, Gesture, GestureChange, GestureEvent,
    Handled, Host, InputOwner, PointerEvent, PointerInput, PointerKind,
};
use crate::view::frame::{self, FrameState};
use crate::view::ime;
use crate::view::input::{Routing, route};
use crate::view::layout::DocumentLayout;
use crate::view::reveal::{Reveal, Scroll};
use crate::view::shaper::Shaper;
use crate::view::theme::Theme;

/// The parts of a view an edit touches: the engine, the layout cache,
/// the interaction state, and the bookkeeping that follows every
/// outcome.
///
/// They are separate fields rather than one borrowed view because the
/// handlers hold several of them mutably at once, exactly as
/// [`crate::extension::frame::Inputs`] does.
#[derive(Debug)]
pub struct Parts<'a> {
    /// The engine.
    pub editor: &'a mut Editor,
    /// The layout cache.
    pub layout: &'a mut DocumentLayout,
    /// The interaction state (affinity, goal column, drag, resize).
    pub edit: &'a mut EditState,
    /// The caret's blink phase.
    pub blink: &'a mut Blink,
    /// What the next frame scrolls into view.
    pub reveal: &'a mut Reveal,
    /// The time of the event being handled, in milliseconds: the
    /// adapter reads its [`crate::view::clock::Clock`] as it builds these parts,
    /// and every handler here gives it to the engine
    /// ([`Editor::set_time_ms`]) before anything else, so a change made
    /// for this event is grouped for undo by when it was made
    /// (prosemirror-state's `tr.time`, `Date.now()` when the transaction
    /// is created). A view mounted on a shared [`crate::Document`]
    /// ([`crate::adapter::front_end::Mount`]) passes the time its session
    /// sampled for the call, so each call reads the clock once.
    pub now_ms: u64,
}

impl<'a> Parts<'a> {
    fn reborrow(&mut self) -> Parts<'_> {
        Parts {
            editor: self.editor,
            layout: self.layout,
            edit: self.edit,
            blink: self.blink,
            reveal: self.reveal,
            now_ms: self.now_ms,
        }
    }

    /// Tell the engine the time of this event, and bring the layout up to
    /// date with whatever changed the document since the last event or
    /// frame (a host's edit, a merge), so the event is resolved against
    /// the text as it stands. Every handler calls it first; calling it
    /// again is harmless.
    pub fn stamp(&mut self) {
        self.editor.set_time_ms(self.now_ms);
        self.sync();
    }

    /// Bring the layout up to date with the document
    /// ([`DocumentLayout::sync`]), so only the blocks the changes name lose
    /// their layout. Cheap when nothing changed; every handler runs it
    /// before it reads the layout and after the engine ran.
    pub fn sync(&mut self) {
        self.layout.sync(self.editor.document());
    }

    /// Run a command and bring the layout up to date with what it did,
    /// whether it succeeded or failed.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]); a refused command is
    /// `Ok(Outcome::Rejected(..))`.
    pub fn execute(&mut self, command: Command) -> crate::model::Result<Outcome> {
        self.stamp();
        #[cfg(feature = "reflow")]
        let history =
            self.layout.animates_undo_redo() && matches!(command, Command::Undo | Command::Redo);
        let outcome = self.editor.execute(command);
        #[cfg(feature = "reflow")]
        if history {
            self.layout.animate_next_edit();
        }
        self.sync();
        let outcome = outcome?;
        self.after_outcome(&outcome);
        Ok(outcome)
    }

    /// Common bookkeeping after any outcome: a document change drops the
    /// goal column, and any change of document or selection restarts the
    /// blink and asks for the caret (and its cell) to be revealed.
    pub fn after_outcome(&mut self, outcome: &Outcome) {
        self.after_change(outcome.document_changed(), outcome.selection_changed());
    }

    fn after_change(&mut self, document_changed: bool, selection_changed: bool) {
        if document_changed {
            self.edit.reset();
        }
        if document_changed || selection_changed {
            self.note_activity();
            self.reveal.caret();
            self.reveal.note_selection(self.editor);
        }
    }

    /// Restart the blink: the caret is solid for one interval after every
    /// edit or movement.
    pub fn note_activity(&mut self) {
        self.blink.note_activity(self.now_ms);
    }
}

/// What an event dispatch needs beside the document: the extensions, the
/// scroll and viewport the frames left behind, the clipboard cache and
/// the text system.
#[derive(Debug)]
pub struct Session<'a> {
    /// The extensions, in the order they were added.
    pub extensions: &'a mut [Box<dyn Extension>],
    /// The state the frame pipeline carries between frames; the scroll
    /// and the last column are read and written here.
    pub state: &'a mut FrameState,
    /// The last copied payload, kept with the token its copy wrote.
    pub cache: &'a mut ClipboardCache,
    /// The text system.
    pub shaper: &'a dyn Shaper,
}

impl<'a> Session<'a> {
    fn reborrow(&mut self) -> Session<'_> {
        Session {
            extensions: self.extensions,
            state: self.state,
            cache: self.cache,
            shaper: self.shaper,
        }
    }
}

/// What the view is while one event is handled.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Posture {
    /// Who handles the input the extensions pass on.
    pub input: InputOwner,
    /// The colors in effect.
    pub theme: Theme,
    /// The platform asks for reduced motion. The view only carries the flag;
    /// an extension that animates reads
    /// [`Host::reduced_motion`](crate::extension::Host::reduced_motion) and
    /// skips its transitions.
    pub reduced_motion: bool,
    /// Typing and the keymap's edits are live: editable, with the view
    /// owning input. Selecting, navigating and copying need only the view
    /// to own input.
    pub accepts_input: bool,
    /// The view is editable. A view whose extensions own input may still
    /// be editable (the extensions edit through commands); a column-edge
    /// hover follows the pointer there as it does while the view owns
    /// input.
    pub editable: bool,
    /// The platform uses the Mac's line-edge convention
    /// (`cmd-left` / `cmd-right`, `cmd-backspace`, `ctrl-k`).
    pub mac: bool,
}

impl Posture {
    /// A view that owns input and is editable, in the light theme, with
    /// motion not reduced; `mac` picks the Mac's line-edge convention.
    pub fn new(mac: bool) -> Posture {
        Posture {
            input: InputOwner::View,
            theme: Theme::light(),
            reduced_motion: false,
            accepts_input: true,
            editable: true,
            mac,
        }
    }
}

/// What the adapter must do once a handler has returned.
///
/// Everything in it is the platform's: stopping an event, marking the
/// view dirty, moving keyboard focus, asking for another frame. A
/// reveal is *not* here — it is the view's own business and is recorded
/// on [`Reveal`] as the callbacks pass through, and neither is the
/// clipboard, which went out through [`Pasteboard`] at the point in the
/// sequence where it belonged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Response {
    /// The view owns this event: stop it propagating.
    pub consumed: bool,
    /// Something changed: redraw.
    pub redraw: bool,
    /// Take keyboard focus.
    pub focus: bool,
    /// Ask for another animation frame.
    pub animate: bool,
}

impl Response {
    /// Nothing happened: the event was neither taken nor stopped.
    pub fn ignored() -> Response {
        Response::default()
    }

    fn extensions_saw(&mut self, dispatch: Dispatch, pasteboard: &mut dyn Pasteboard) -> bool {
        let effects = dispatch.effects;
        if let Some(text) = effects.clipboard() {
            pasteboard.write_text(text, None);
        }
        self.focus |= effects.focus();
        self.animate |= effects.animate();
        self.redraw |= effects.notify() || effects.animate();
        let consumed = dispatch.handled == Handled::Consumed;
        if consumed {
            self.consumed = true;
            self.redraw = true;
        }
        consumed
    }
}

/// Which pointer shape the view wants, right now.
///
/// A rule, and every term of it is the view's rather than any one
/// framework's:
///
/// 1. the first extension with an opinion
///    ([`Extension::cursor`]) wins, whatever the rest of the
///    rule would have said;
/// 2. else the column-resize cursor, while the view is editable and owns
///    input, and the pointer is either dragging a table column edge or
///    resting on one;
/// 3. else the default of whoever owns input: the I-beam for the view,
///    the arrow for the extensions, whose pointer does not select
///    characters.
///
/// The pointer's position is not an argument because it is already in
/// [`EditState`]: the hover is recorded as the pointer moves, which is
/// also why a resize in progress and a hover over an edge give the same
/// answer.
///
/// An adapter maps the [`CursorIcon`] onto its platform's cursors and
/// sets it; that is all of the cursor that is a front end's.
pub fn cursor(
    input: InputOwner,
    editable: bool,
    edit: &EditState,
    extensions: &[Box<dyn Extension>],
) -> CursorIcon {
    if let Some(icon) = extensions.iter().find_map(|ext| ext.cursor(input)) {
        return icon;
    }
    if input == InputOwner::View && editable && (edit.is_resizing() || edit.hovering_column_edge())
    {
        return CursorIcon::ResizeLeftRight;
    }
    match input {
        InputOwner::View => CursorIcon::IBeam,
        InputOwner::Extensions => CursorIcon::Arrow,
    }
}

/// The effects one frame's [`crate::extension::frame::prepare`] asked for, applied
/// when the adapter paints that frame.
///
/// Not the same application as a handler's own: a redraw is not among
/// them, because the frame they were asked for during is the one being
/// painted.
pub fn apply_prepared(effects: Effects, pasteboard: &mut dyn Pasteboard) -> Response {
    if let Some(text) = effects.clipboard() {
        pasteboard.write_text(text, None);
    }
    Response {
        consumed: false,
        redraw: false,
        focus: effects.focus(),
        animate: effects.animate(),
    }
}

/// The view's input controller: the state one gesture carries across
/// several events, and the sequencing of every key and pointer event
/// over it.
///
/// What it owns is only what no other neutral module already holds: the
/// gesture's last point, the autoscroll velocity, and where document
/// `(0, 0)` sits in the adapter's window — which the pointer handlers
/// need to put an event into document space, and which only the frame
/// that painted knows. Click counts, the drag, the resize preview and
/// the affinity are [`EditState`]; the composition is the engine's.
///
/// It also keeps the **failures** an event met: an engine or store
/// error, which the view cannot show and must not swallow, for the
/// adapter to report ([`Controller::take_failures`]). A refusal is not a
/// failure: a command the engine declines changes nothing and is
/// reported to nobody, as in ProseMirror.
#[derive(Debug, Default)]
pub struct Controller {
    origin: Option<(f32, f32)>,
    drag_point: Option<(f32, f32)>,
    pub(crate) autoscroll: DragScroll,
    failures: Vec<ModelError>,
    forwarded: Vec<Command>,
    gesture: Option<RunningGesture>,
    visible: Option<(f32, f32)>,
    fitted: bool,
    requested: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
struct RunningGesture {
    owner: std::any::TypeId,
    gesture: Gesture,
    point: Option<((f32, f32), bool)>,
}

impl Controller {
    /// How many failures are kept for [`Controller::take_failures`]; an
    /// adapter that never takes them loses the oldest.
    pub const KEPT_FAILURES: usize = 16;

    /// A controller with no gesture in progress and no frame behind it.
    pub fn new() -> Controller {
        Controller::default()
    }

    /// The engine or store errors events met since the last call, oldest
    /// first: what an adapter reports to its host (GPUI's
    /// `EditorEvent::Failed`), since the event itself was handled. A
    /// failed edit leaves the document as the engine left it, and the
    /// layout in step with it.
    pub fn take_failures(&mut self) -> Vec<ModelError> {
        std::mem::take(&mut self.failures)
    }

    /// The commands a bound editor passed on while handling events since
    /// the last call, oldest first ([`Outcome::Forward`]: a field's Undo
    /// and Redo, `crate::adapter::front_end::binding`): what an adapter announces to
    /// its host (GPUI's `EditorEvent::ForwardUndo`), which runs them on the
    /// outer editor. The key that asked was handled and went no further.
    pub fn take_forwarded(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.forwarded)
    }

    /// Keep a failure for [`Controller::take_failures`].
    pub fn note_failure(&mut self, error: ModelError) {
        if self.failures.len() == Controller::KEPT_FAILURES {
            self.failures.remove(0);
        }
        self.failures.push(error);
    }

    pub(crate) fn noted(&mut self, result: crate::model::Result<Outcome>) -> Option<Outcome> {
        let outcome = result.map_err(|error| self.note_failure(error)).ok();
        if let Some(Outcome::Forward(command)) = &outcome {
            self.forwarded.push(command.clone());
        }
        outcome
    }

    /// Tell the controller where document `(0, 0)` ended up in the
    /// window: the adapter's only per-frame arithmetic, and the whole of
    /// what the pointer handlers need from the window.
    pub fn set_origin(&mut self, origin: Option<(f32, f32)>) {
        self.origin = origin;
    }

    pub(crate) fn shift_origin(&mut self, dy: f32) {
        if let Some((_, y)) = &mut self.origin {
            *y += dy;
        }
    }

    /// Where document `(0, 0)` is in the window, `None` before the first
    /// frame.
    #[cfg_attr(
        not(feature = "internals"),
        allow(dead_code, reason = "the GPUI adapter calls it")
    )]
    pub fn origin(&self) -> Option<(f32, f32)> {
        self.origin
    }

    /// A window point in document space. `None` before the first frame
    /// has fixed the column.
    pub fn to_document(&self, window_point: (f32, f32)) -> Option<(f32, f32)> {
        let (x, y) = self.origin?;
        Some((window_point.0 - x, window_point.1 - y))
    }

    /// Whether a drag is scrolling the page: the pointer is where it
    /// scrolls, or the page is still on its way.
    pub fn wants_autoscroll(&self, edit: &EditState) -> bool {
        (self.autoscroll.speed() != 0.0 || self.autoscroll.is_moving())
            && (edit.is_drag_selecting() || self.gesture.is_some())
    }

    pub(crate) fn keeps_scrolling(
        &self,
        edit: &EditState,
        state: &FrameState,
        layout: &DocumentLayout,
    ) -> bool {
        self.wants_autoscroll(edit) && self.autoscroll.wants_frames(self.room(state, layout))
    }

    /// Begin a gesture owned by the extension of concrete type `owner`
    /// ([`Gesture`]), replacing any running: what [`Host::begin_gesture`]
    /// and a front end's `begin_gesture::<E>` come to. Any drag selection
    /// or column resize under way ends first.
    pub fn begin_gesture(
        &mut self,
        owner: std::any::TypeId,
        gesture: Gesture,
        edit: &mut EditState,
        layout: &mut DocumentLayout,
    ) {
        edit.end_drag();
        edit.cancel_resize(layout);
        self.drag_point = None;
        self.autoscroll.stop();
        self.gesture = Some(RunningGesture {
            owner,
            gesture,
            point: None,
        });
    }

    /// End the running gesture, telling its owner nothing.
    pub fn end_gesture(&mut self) {
        if self.gesture.take().is_some() {
            self.autoscroll.stop();
        }
    }

    /// The gesture running, if one is.
    pub fn gesture(&self) -> Option<Gesture> {
        self.gesture.map(|g| g.gesture)
    }

    /// The concrete type of the extension that owns the running gesture.
    pub fn gesture_owner(&self) -> Option<std::any::TypeId> {
        self.gesture.map(|g| g.owner)
    }

    /// Where the view shows on screen, as the window `y` of its visible
    /// top and bottom, for an adapter whose view a host's scroller clips
    /// (a view fitted to its content inside a scrolled page): a drag
    /// autoscrolls at those edges.
    pub fn set_visible(&mut self, visible: Option<(f32, f32)>) {
        self.visible = visible;
    }

    /// Tell the controller whether the view fits its content: a drag's
    /// autoscroll then asks the host's scroller
    /// ([`Controller::take_autoscroll_request`]) where the view cannot
    /// scroll itself (it scrolls inside only at its maximum height).
    pub fn set_fitted(&mut self, fitted: bool) {
        self.fitted = fitted;
    }

    /// How far drags over a view fitted to its content asked
    /// the host's scroller to scroll since the last call, positive down:
    /// GPUI's `EditorEvent::AutoscrollRequested`, egui's enclosing
    /// `ScrollArea`.
    pub fn take_autoscroll_request(&mut self) -> Option<f32> {
        self.requested.take()
    }

    pub(crate) fn take_gesture(
        &mut self,
        effects: &Effects,
        edit: &mut EditState,
        layout: &mut DocumentLayout,
    ) {
        match effects.gesture {
            Some(GestureChange::Begin {
                owner: Some(owner),
                gesture,
            }) => self.begin_gesture(owner, gesture, edit, layout),
            Some(GestureChange::End) => self.end_gesture(),
            _ => {}
        }
    }

    fn gesture_event(
        &self,
        kind: PointerKind,
        (window_point, inside): ((f32, f32), bool),
        input: Option<PointerInput>,
        parts: &mut Parts<'_>,
        shaper: &dyn Shaper,
    ) -> Option<PointerEvent> {
        let (x, y) = self.to_document(window_point)?;
        let (pos, affinity) = parts.layout.hit_test(parts.editor.document(), x, y, shaper);
        let inline = parts
            .layout
            .inline_hit(parts.editor.document(), x, y, shaper);
        Some(PointerEvent {
            kind,
            window_point,
            point: (x, y),
            pos,
            affinity,
            button: input.and_then(|i| i.button),
            click_count: input.map_or(0, |i| i.click_count),
            modifiers: input.map(|i| i.modifiers).unwrap_or_default(),
            inside,
            dragging: kind == PointerKind::Move,
            inline,
        })
    }

    fn deliver_gesture(
        &mut self,
        event: GestureEvent,
        mut parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
    ) -> Dispatch {
        let Some(owner) = self.gesture_owner() else {
            return Dispatch::pass();
        };
        let dispatch = self.deliver(parts.reborrow(), session, posture, |ext, host| {
            if (&*ext as &dyn std::any::Any).type_id() == owner {
                ext.gesture(event, host);
                Handled::Consumed
            } else {
                Handled::Pass
            }
        });
        self.take_gesture(&dispatch.effects, parts.edit, parts.layout);
        dispatch
    }

    fn gesture_move(
        &mut self,
        point: ((f32, f32), bool),
        input: Option<PointerInput>,
        mut parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
        pasteboard: &mut dyn Pasteboard,
    ) -> Response {
        let mut response = Response::ignored();
        if let Some(gesture) = &mut self.gesture {
            gesture.point = Some(point);
        }
        self.update_autoscroll(point.0.1, session.state, parts.layout);
        let Some(event) =
            self.gesture_event(PointerKind::Move, point, input, &mut parts, session.shaper)
        else {
            return response;
        };
        let dispatch = self.deliver_gesture(GestureEvent::Move(event), parts, session, posture);
        response.extensions_saw(dispatch, pasteboard);
        response.consumed = false;
        response
    }

    fn update_autoscroll(&mut self, window_y: f32, state: &FrameState, layout: &DocumentLayout) {
        let scale = layout.typography().autoscroll_speed;
        let mode = self
            .gesture
            .map_or(Autoscroll::OutsideViewport, |g| g.gesture.autoscroll);
        let speed = match (mode, self.visible_band(state, layout)) {
            (Autoscroll::Off, _) | (_, None) => 0.0,
            (Autoscroll::OutsideViewport, Some((top, bottom))) => {
                autoscroll_velocity(window_y, top, bottom, scale)
            }
            (Autoscroll::NearEdge(zone), Some((top, bottom))) => {
                edge_velocity(window_y, top, bottom, zone, scale)
            }
        };
        self.autoscroll.set_speed(speed);
    }

    fn visible_band(&self, state: &FrameState, layout: &DocumentLayout) -> Option<(f32, f32)> {
        self.visible.or_else(|| self.view_band(state, layout))
    }

    fn view_band(&self, state: &FrameState, layout: &DocumentLayout) -> Option<(f32, f32)> {
        let (_, origin_y) = self.origin?;
        let viewport = state.viewport()?;
        let top = origin_y + state.scroll_y() - layout.typography().padding;
        Some((top, top + viewport.height))
    }

    fn room(&self, state: &FrameState, layout: &DocumentLayout) -> (f32, f32) {
        let (up, down) = state.scroll_room();
        if !self.fitted {
            return (up, down);
        }
        if self.gesture.is_some() {
            return (f32::NEG_INFINITY, f32::INFINITY);
        }
        match (self.visible, self.view_band(state, layout)) {
            (Some((top, bottom)), Some((view_top, view_bottom))) => (
                up - (top - view_top).max(0.0),
                down + (view_bottom - bottom).max(0.0),
            ),
            _ => (up, down),
        }
    }

    /// The page moved under a gesture's pointer (a wheel): its owner hears
    /// a move at the same window point, so its target follows the page.
    pub fn gesture_scrolled(
        &mut self,
        parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
        pasteboard: &mut dyn Pasteboard,
    ) -> Response {
        match self.gesture.and_then(|g| g.point) {
            Some(point) => self.gesture_move(point, None, parts, session, posture, pasteboard),
            None => Response::ignored(),
        }
    }

    /// Cancel the running gesture: its owner hears
    /// [`GestureEvent::Cancel`], and it ends.
    pub fn cancel_gesture(
        &mut self,
        parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
        pasteboard: &mut dyn Pasteboard,
    ) -> Response {
        let mut response = Response::ignored();
        if self.gesture.is_none() {
            return response;
        }
        let dispatch = self.deliver_gesture(GestureEvent::Cancel, parts, session, posture);
        self.end_gesture();
        response.extensions_saw(dispatch, pasteboard);
        response.consumed = true;
        response.redraw = true;
        response
    }

    fn deliver(
        &self,
        mut parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
        f: impl FnMut(&mut dyn Extension, &mut Host<'_>) -> Handled,
    ) -> Dispatch {
        parts.stamp();
        let info = frame::host_info(
            session.state,
            parts.layout.typography().padding,
            posture.input,
            posture.theme,
            (posture.reduced_motion, posture.accepts_input),
        );
        let dispatch = frame::deliver(
            session.extensions,
            parts.editor,
            parts.layout,
            session.shaper,
            parts.reveal,
            info,
            f,
        );
        parts.after_change(dispatch.effects.edited, dispatch.effects.selected);
        dispatch
    }

    /// Deliver a key to the extensions and answer their verdict. What
    /// the view does next is [`Controller::key_down`].
    pub fn dispatch_key(
        &self,
        key: &Keystroke,
        parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
    ) -> Dispatch {
        self.deliver(parts, session, posture, |ext, host| ext.key_down(key, host))
    }

    /// Resolve a pointer event against the layout and deliver it to the
    /// extensions. Passes without an extension, or before the first
    /// frame fixed the column.
    pub fn pointer_event(
        &self,
        input: PointerInput,
        mut parts: Parts<'_>,
        mut session: Session<'_>,
        posture: Posture,
    ) -> Dispatch {
        if session.extensions.is_empty() {
            return Dispatch::pass();
        }
        let Some((x, y)) = self.to_document(input.window_point) else {
            return Dispatch::pass();
        };
        let (pos, affinity) = parts
            .layout
            .hit_test(parts.editor.document(), x, y, session.shaper);
        let inline = parts
            .layout
            .inline_hit(parts.editor.document(), x, y, session.shaper);
        let event = PointerEvent {
            kind: input.kind,
            window_point: input.window_point,
            point: (x, y),
            pos,
            affinity,
            button: input.button,
            click_count: input.click_count,
            modifiers: input.modifiers,
            inside: input.inside,
            dragging: input.dragging,
            inline,
        };
        self.deliver(
            parts.reborrow(),
            session.reborrow(),
            posture,
            |ext, host| match event.kind {
                PointerKind::Down => ext.mouse_down(&event, host),
                PointerKind::Move => ext.mouse_move(&event, host),
                PointerKind::Up => ext.mouse_up(&event, host),
            },
        )
    }

    /// One key press, from the extensions' first look to the engine's
    /// keymap.
    ///
    /// The adapter has already turned its platform keystroke into an
    /// [`crate::engine::Keystroke`]; everything after that is here. What
    /// `route` answers is one of the arms at the end: rows, pages, a
    /// modified arrow, row edges, row-edge deletion, paste, and whatever
    /// the keymap binds.
    pub fn key_down(
        &mut self,
        key: &Keystroke,
        mut parts: Parts<'_>,
        mut session: Session<'_>,
        posture: Posture,
        pasteboard: &mut dyn Pasteboard,
    ) -> Response {
        parts.stamp();
        let mut response = Response::ignored();
        if self.gesture.is_some()
            && key.key == "escape"
            && !key.cmd
            && !key.ctrl
            && !key.alt
            && !key.shift
        {
            return self.cancel_gesture(parts, session, posture, pasteboard);
        }
        if key.key == "escape" && parts.edit.is_drag_selecting() {
            parts.edit.end_drag();
            self.autoscroll.stop();
            self.drag_point = None;
            response.consumed = true;
            response.redraw = true;
        }
        if !session.extensions.is_empty() {
            let dispatch = self.dispatch_key(key, parts.reborrow(), session.reborrow(), posture);
            self.take_gesture(&dispatch.effects, parts.edit, parts.layout);
            if response.extensions_saw(dispatch, pasteboard) {
                return response;
            }
        }
        if posture.input != InputOwner::View {
            return response;
        }
        if key.key == "escape"
            && !key.cmd
            && !key.ctrl
            && !key.alt
            && parts.editor.cell_selection().is_some()
        {
            let pos = parts.editor.selection().from();
            let outcome = parts.execute(Command::MoveTo { pos, extend: false });
            self.noted(outcome);
            parts.note_activity();
            response.consumed = true;
            response.redraw = true;
            return response;
        }
        let command = parts.editor.config().keymap.lookup(key);
        let routing = route(key, posture.mac, command.is_some());
        if routing == Routing::Unhandled {
            return response;
        }
        if !posture.accepts_input
            && match routing {
                Routing::DeleteToRowEdge { .. } | Routing::Paste { .. } => true,
                Routing::Engine => parts.editor.command_for_key(key).is_none_or(|command| {
                    crate::engine::Access::ReadOnly.refuses(parts.editor.effect(&command))
                }),
                _ => false,
            }
        {
            return response;
        }
        let viewport = session.state.viewport().map(|v| v.height).unwrap_or(600.0);
        let shaper = session.shaper;
        let result = match routing {
            Routing::Vertical { rows, extend } => {
                parts
                    .edit
                    .move_vertical(parts.editor, parts.layout, shaper, rows, extend)
            }
            Routing::Page { down, extend } => {
                let outcome = parts.edit.move_page(
                    parts.editor,
                    parts.layout,
                    shaper,
                    viewport,
                    down,
                    extend,
                );
                let dy = if down { viewport } else { -viewport };
                session.state.scroll_by(dy);
                outcome
            }
            Routing::ModArrow { forward, extend } => {
                parts
                    .edit
                    .move_mod_arrow(parts.editor, parts.layout, shaper, forward, extend)
            }
            Routing::RowEdge { end, extend } => {
                parts
                    .edit
                    .move_to_row_edge(parts.editor, parts.layout, shaper, end, extend)
            }
            Routing::DeleteToRowEdge { end } => {
                parts
                    .edit
                    .delete_to_row_edge(parts.editor, parts.layout, shaper, end)
            }
            Routing::Paste { plain } => paste(&mut parts, session.cache, pasteboard, plain),
            Routing::Engine => match arrow_by_direction(key, &mut parts, shaper) {
                Some(moved) => moved,
                None => {
                    #[cfg(feature = "reflow")]
                    let history = parts.layout.animates_undo_redo()
                        && matches!(
                            parts.editor.config().keymap.lookup(key),
                            Some(Command::Undo | Command::Redo)
                        );
                    let outcome = parts.editor.handle_key(key);
                    #[cfg(feature = "reflow")]
                    if history {
                        parts.layout.animate_next_edit();
                    }
                    parts.sync();
                    if let Ok(outcome) = &outcome {
                        take_clipboard(session.cache, outcome, pasteboard);
                    }
                    outcome
                }
            },
            Routing::Unhandled => unreachable!(),
        };
        if let Some(outcome) = self.noted(result) {
            parts.after_outcome(&outcome);
        }
        parts.note_activity();
        parts.reveal.caret();
        response.consumed = true;
        response.redraw = true;
        response
    }

    /// A paste the framework **delivered**, for a platform that does not
    /// lend a clipboard to read.
    ///
    /// Everything after the payload is the paste keystroke's own
    /// sequence, run by [`Controller::key_down`]: the extensions see
    /// `mod-v` first and may consume it; a read-only view, or one whose
    /// extensions own input, refuses; the in-process fragment is
    /// preferred when the payload carries the token of the copy it was
    /// made with ([`PastePayload::token`]), then the payload's HTML, then
    /// its text.
    ///
    /// The extensions **do** see it as the keystroke. Which key means
    /// paste is the platform's business, but "an extension sees the
    /// event before the view does" is the view's rule, and an extension
    /// bound to `mod-v` has to behave the same under a front end whose
    /// framework reads the clipboard for it and one whose does not.
    ///
    /// The second half of the answer is what the *adapter* must put on
    /// the system clipboard: an extension may write to it while handling
    /// the key, and a front end that cannot be written to from inside a
    /// handler has to carry that out afterwards. `None` when nothing
    /// asked.
    pub fn paste(
        &mut self,
        payload: PastePayload,
        parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
    ) -> (Response, Option<Copied>) {
        let key = crate::view::input::paste_keystroke(posture.mac);
        self.pushed(&key, Some(payload), parts, session, posture)
    }

    /// A copy the framework **requested**, for a platform that takes a
    /// payload rather than lending a clipboard to write to.
    ///
    /// The `mod-c` sequence, whole: the extensions first, then the
    /// engine's own `Copy`. The [`Copied`] that comes back is what the
    /// adapter puts on the system clipboard — the text, and the same
    /// selection as HTML for the platforms that carry a second flavor.
    /// A front end with one flavor drops `html` and should say so out
    /// loud rather than silently.
    ///
    /// `None` means nothing was copied: an empty selection, a surface
    /// that refuses, or a view that does not accept input.
    pub fn copy(
        &mut self,
        parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
    ) -> (Response, Option<Copied>) {
        let key = crate::view::input::copy_keystroke(posture.mac);
        self.pushed(&key, None, parts, session, posture)
    }

    /// A cut the framework **requested**: [`Controller::copy`] and the
    /// deletion, one undo entry, because it is the engine's own `Cut`
    /// command that runs.
    pub fn cut(
        &mut self,
        parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
    ) -> (Response, Option<Copied>) {
        let key = crate::view::input::cut_keystroke(posture.mac);
        self.pushed(&key, None, parts, session, posture)
    }

    fn pushed(
        &mut self,
        key: &Keystroke,
        incoming: Option<PastePayload>,
        parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
    ) -> (Response, Option<Copied>) {
        let mut board = Capture {
            incoming,
            outgoing: None,
        };
        let response = self.key_down(key, parts, session, posture, &mut board);
        (response, board.outgoing)
    }

    /// A button press inside the view.
    ///
    /// The adapter has already focused itself: both input owners focus on
    /// a press so keys arrive, and a read-only view focuses and dispatches
    /// too — the extension sees the press, and the
    /// [`Posture::accepts_input`] gate below is what keeps the character
    /// selection from starting.
    ///
    /// A press on a selectable leaf (a rule, an image, an inline atom)
    /// places a caret like any press; it is the **release** that selects
    /// the leaf, if the press stayed a click ([`Controller::mouse_up`],
    /// prosemirror-view's `MouseDown`).
    pub fn mouse_down(
        &mut self,
        input: PointerInput,
        mut parts: Parts<'_>,
        mut session: Session<'_>,
        posture: Posture,
        pasteboard: &mut dyn Pasteboard,
    ) -> Response {
        parts.stamp();
        let mut response = Response::ignored();
        if self.gesture.is_some() {
            response.consumed = true;
            return response;
        }
        if !session.extensions.is_empty() {
            let dispatch = self.pointer_event(input, parts.reborrow(), session.reborrow(), posture);
            self.take_gesture(&dispatch.effects, parts.edit, parts.layout);
            if response.extensions_saw(dispatch, pasteboard) || self.gesture.is_some() {
                response.consumed = true;
                return response;
            }
        }
        if posture.input != InputOwner::View {
            return response;
        }
        let Some((x, y)) = self.to_document(input.window_point) else {
            return response;
        };
        if posture.accepts_input && parts.edit.begin_resize(parts.layout, x, y) {
            self.drag_point = Some(input.window_point);
            response.consumed = true;
            response.redraw = true;
            return response;
        }
        let outcome = parts.edit.press(
            parts.editor,
            parts.layout,
            session.shaper,
            (x, y),
            input.click_count,
            input.modifiers.shift,
            posture.editable,
        );
        if let Some(outcome) = self.noted(outcome) {
            parts.after_outcome(&outcome);
        }
        self.drag_point = Some(input.window_point);
        parts.note_activity();
        response.consumed = true;
        response.redraw = true;
        response
    }

    /// A pointer move the view itself sees — over the element while
    /// hovering, and anywhere while a button it owns is down.
    ///
    /// The extensions are not dispatched to from here:
    /// [`Controller::pointer_move_any`] is their move, because a
    /// hover-leave happens where this one is no longer delivered.
    pub fn mouse_move(
        &mut self,
        input: PointerInput,
        mut parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
    ) -> Response {
        parts.stamp();
        let mut response = Response::ignored();
        if self.gesture.is_some() {
            return response;
        }
        if parts.edit.is_resizing() {
            if !posture.accepts_input {
                parts.edit.cancel_resize(parts.layout);
                response.redraw = true;
                return response;
            }
            if !input.dragging {
                return response;
            }
            if let Some((x, _)) = self.to_document(input.window_point)
                && parts.edit.resize_to(parts.layout, x)
            {
                response.redraw = true;
            }
            return response;
        }
        if !input.dragging {
            if posture.editable
                && let Some((x, y)) = self.to_document(input.window_point)
                && parts.edit.hover(parts.layout, x, y)
            {
                response.redraw = true;
            }
            return response;
        }
        if !parts.edit.is_drag_selecting() {
            return response;
        }
        self.drag_point = Some(input.window_point);
        self.update_autoscroll(input.window_point.1, session.state, parts.layout);
        if self.drag_to(input.window_point, parts.reborrow(), session.shaper) {
            response.redraw = true;
            if self.autoscroll.speed() != 0.0 {
                parts.reveal.forget_caret();
            } else if !self.fitted {
                self.reveal_dragged(parts.reborrow(), &session, posture);
            }
        }
        response.redraw |= self.wants_autoscroll(parts.edit);
        response
    }

    /// A button release, inside the view or out of it.
    pub fn mouse_up(
        &mut self,
        input: PointerInput,
        mut parts: Parts<'_>,
        mut session: Session<'_>,
        posture: Posture,
        pasteboard: &mut dyn Pasteboard,
    ) -> Response {
        parts.stamp();
        let mut response = Response::ignored();
        if self.gesture.is_some() {
            let point = (input.window_point, input.inside);
            let event = self.gesture_event(
                PointerKind::Up,
                point,
                Some(input),
                &mut parts,
                session.shaper,
            );
            if let Some(event) = event {
                let dispatch =
                    self.deliver_gesture(GestureEvent::End(event), parts, session, posture);
                response.extensions_saw(dispatch, pasteboard);
            }
            self.end_gesture();
            response.consumed = true;
            response.redraw = true;
            return response;
        }
        if !session.extensions.is_empty() {
            let dispatch = self.pointer_event(input, parts.reborrow(), session.reborrow(), posture);
            self.take_gesture(&dispatch.effects, parts.edit, parts.layout);
            if response.extensions_saw(dispatch, pasteboard) {
                return response;
            }
        }
        if parts.edit.is_resizing() {
            if !posture.accepts_input {
                parts.edit.cancel_resize(parts.layout);
            } else if let Err(error) = parts.edit.end_resize(parts.editor, parts.layout) {
                self.note_failure(error);
            }
            self.drag_point = None;
            response.redraw = true;
            return response;
        }
        let was_selecting = parts.edit.is_drag_selecting();
        match parts.edit.release(parts.editor, parts.layout) {
            Ok(Some(outcome)) => {
                parts.after_outcome(&outcome);
                parts.note_activity();
                response.consumed = true;
                response.redraw = true;
            }
            Ok(None) => {}
            Err(error) => self.note_failure(error),
        }
        if was_selecting {
            self.autoscroll.stop();
            self.drag_point = None;
            response.redraw = true;
        }
        response
    }

    /// Every pointer move in the window, for the extensions. An
    /// element's own move listener only fires while it is hovered, which
    /// is right for the drag but not for a hover-leave.
    ///
    /// It is also where the view follows what the pointer is over among
    /// the inline nodes, extensions or not
    /// ([`crate::adapter::front_end::FrameState::inline_hover`]): a move that
    /// changes it asks for a redraw when a view on either side of the
    /// change paints state.
    pub fn pointer_move_any(
        &mut self,
        input: PointerInput,
        mut parts: Parts<'_>,
        mut session: Session<'_>,
        posture: Posture,
        pasteboard: &mut dyn Pasteboard,
    ) -> Response {
        let mut response = Response::ignored();
        response.redraw = self.follow_inline_hover(&input, &mut parts, &mut session);
        if session.extensions.is_empty() {
            return response;
        }
        if self.gesture.is_some() {
            parts.stamp();
            let point = (input.window_point, input.inside);
            return self.gesture_move(point, Some(input), parts, session, posture, pasteboard);
        }
        let dispatch = self.pointer_event(input, parts.reborrow(), session.reborrow(), posture);
        self.take_gesture(&dispatch.effects, parts.edit, parts.layout);
        response.extensions_saw(dispatch, pasteboard);
        response
    }

    fn follow_inline_hover(
        &self,
        input: &PointerInput,
        parts: &mut Parts<'_>,
        session: &mut Session<'_>,
    ) -> bool {
        if !parts.layout.has_inline_views() {
            session.state.set_inline_hover(None);
            return false;
        }
        let hover = match self.to_document(input.window_point) {
            Some((x, y)) if input.inside => {
                parts
                    .layout
                    .inline_hover_at(parts.editor.document(), x, y, session.shaper)
            }
            _ => None,
        };
        let before = session.state.inline_hover().cloned();
        if !session.state.set_inline_hover(hover) {
            return false;
        }
        let layout = &*parts.layout;
        let paints = |hover: Option<&crate::view::inline::InlineHover>| {
            hover.is_some_and(|hover| {
                hover
                    .nodes
                    .iter()
                    .map(|(id, _)| id)
                    .chain(hover.atom.iter())
                    .any(|id| {
                        layout
                            .inline_view(id.family())
                            .is_some_and(|view| view.paints_state())
                    })
            })
        };
        paints(before.as_ref()) || paints(session.state.inline_hover())
    }

    /// One frame of a drag that scrolls the page: scroll it by the time
    /// since the last one, then re-run the hit test at the same point. The
    /// adapter calls it once per frame while
    /// [`Controller::wants_autoscroll`] holds, with the instant the frame
    /// is drawn at.
    pub fn autoscroll_step(
        &mut self,
        now: Instant,
        mut parts: Parts<'_>,
        session: Session<'_>,
        posture: Posture,
    ) -> Response {
        parts.stamp();
        let mut response = Response::ignored();
        if !self.wants_autoscroll(parts.edit) {
            return response;
        }
        let before = session.state.scroll_y();
        let room = self.room(session.state, parts.layout);
        let dy = self
            .autoscroll
            .step(now, before, room, posture.reduced_motion);
        let (up, down) = session.state.scroll_room();
        let inside = dy.clamp(up, down);
        session.state.scroll_by(inside);
        if session.state.scroll_y() != before {
            response.redraw = true;
            self.shift_origin(before - session.state.scroll_y());
        }
        if self.fitted && dy != inside {
            *self.requested.get_or_insert(0.0) += dy - inside;
            self.autoscroll.asked_host(dy - inside);
        }
        if self.gesture.is_some() {
            let mut board = Capture {
                incoming: None,
                outgoing: None,
            };
            let moved = self.gesture_scrolled(parts, session, posture, &mut board);
            response.redraw |= moved.redraw;
            response.animate |= moved.animate;
        } else if let Some(point) = self.drag_point
            && self.drag_to(point, parts.reborrow(), session.shaper)
        {
            parts.reveal.forget_caret();
            response.redraw = true;
        }
        response
    }

    fn reveal_dragged(&mut self, parts: Parts<'_>, session: &Session<'_>, posture: Posture) {
        let Some(viewport) = session.state.viewport().filter(|_| posture.accepts_input) else {
            return;
        };
        let caret = parts
            .edit
            .caret_rect(parts.editor, parts.layout, session.shaper);
        let y = session.state.scroll_y();
        let scroll = Scroll {
            y,
            max: session.state.max_scroll(),
            padding: parts.layout.typography().padding,
            height: viewport.height,
        };
        let revealed = parts.reveal.apply(
            parts.editor,
            parts.layout,
            session.shaper,
            Some(caret),
            scroll,
        );
        self.autoscroll.reveal(revealed.scroll_y - y);
    }

    fn drag_to(
        &mut self,
        window_point: (f32, f32),
        mut parts: Parts<'_>,
        shaper: &dyn Shaper,
    ) -> bool {
        let Some((x, y)) = self.to_document(window_point) else {
            return false;
        };
        match parts.edit.drag_to(parts.editor, parts.layout, shaper, x, y) {
            Ok(Some(outcome)) => {
                parts.after_outcome(&outcome);
                true
            }
            Ok(None) => false,
            Err(error) => {
                self.note_failure(error);
                false
            }
        }
    }

    /// Input changed hands.
    ///
    /// Handing it to the extensions ends any drag and cancels any
    /// composition in progress; the engine's selection is left as it is
    /// (an extension sets or clears it). Taking it back resets the
    /// interaction state and reveals the caret. The extensions are told
    /// afterwards, by the caller.
    pub fn input_owner_changed(&mut self, input: InputOwner, mut parts: Parts<'_>) {
        parts.stamp();
        if input == InputOwner::Extensions {
            parts.edit.end_drag();
            parts.edit.cancel_resize(parts.layout);
            self.drag_point = None;
            self.autoscroll.stop();
            if parts.editor.is_composing() {
                let canceled = parts.editor.cancel_composition();
                parts.sync();
                self.noted(canceled);
            }
        } else {
            parts.edit.reset();
            parts.note_activity();
            parts.reveal.caret();
        }
    }
}

/// Text arriving from the platform input method (typing, a dead key's
/// composed character, an IME commit), optionally replacing a UTF-16
/// range of the caret's block. Answers whether the view took it —
/// `false` unless it accepts input, which is how a read-only view and
/// extensions that own input disable typing — or the engine's or the
/// store's error, when it took it and the edit failed. A refusal is
/// taken and quiet.
///
/// The sequence, including the commit that closes a composition in two
/// engine calls, is [`ime::insert_text`].
///
/// # Errors
///
/// The engine's or the store's error ([`crate::model::ModelError`]).
pub fn insert_from_input(
    mut parts: Parts<'_>,
    accepts_input: bool,
    range_utf16: Option<StdRange<usize>>,
    text: &str,
) -> crate::model::Result<bool> {
    if !accepts_input {
        return Ok(false);
    }
    parts.stamp();
    let outcome = ime::insert_text(parts.editor, parts.layout, range_utf16, text);
    if let Ok(outcome) = &outcome {
        parts.after_outcome(outcome);
    }
    parts.note_activity();
    parts.reveal.caret();
    outcome.map(|_| true)
}

/// Marked text arriving from the input method: open the session if none
/// is open, set what is marked, and close it again when the input method
/// gave up (an empty string). Answers whether the view took it, or the
/// engine's or the store's error ([`insert_from_input`]).
///
/// # Errors
///
/// The engine's or the store's error ([`crate::model::ModelError`]).
pub fn replace_and_mark(
    mut parts: Parts<'_>,
    accepts_input: bool,
    range_utf16: Option<StdRange<usize>>,
    new_text: &str,
    new_selected_range_utf16: Option<StdRange<usize>>,
) -> crate::model::Result<bool> {
    if !accepts_input {
        return Ok(false);
    }
    parts.stamp();
    let outcome = ime::replace_and_mark(
        parts.editor,
        parts.layout,
        range_utf16,
        new_text,
        new_selected_range_utf16,
    );
    if let Ok(outcome) = &outcome {
        parts.after_outcome(outcome);
    }
    let ended = if new_text.is_empty() && parts.editor.is_composing() {
        ime::end_composition(parts.editor, parts.layout).map(|_| ())
    } else {
        Ok(())
    };
    parts.note_activity();
    parts.reveal.caret();
    outcome.and(ended).map(|()| true)
}

/// End the composition and **keep** what was composed: the marked text
/// becomes ordinary text and the session closes. Answers whether there
/// was a session to close.
///
/// This is AppKit's `unmarkText`, which is defined as *accepting* the
/// marked text, and the pair to read it against is
/// [`replace_and_mark`]: marking the **empty** string is how an input
/// method says it gave up and its text goes with it. Choosing the wrong
/// one of the two fails silently — a candidate the user escaped out of
/// stays in the paragraph — which is why they are not named as if they
/// were opposites.
///
/// # Errors
///
/// The engine's or the store's error ([`crate::model::ModelError`]).
pub fn accept_marked_text(mut parts: Parts<'_>) -> crate::model::Result<bool> {
    if !parts.editor.is_composing() {
        return Ok(false);
    }
    parts.stamp();
    let outcome = ime::end_composition(parts.editor, parts.layout);
    if let Ok(outcome) = &outcome {
        parts.after_outcome(outcome);
    }
    parts.note_activity();
    outcome.map(|_| true)
}

/// The input method asked for the text around the caret to be removed
/// before its own goes in ([`ime::delete_surrounding`]): IBus and
/// Wayland's `text-input-v3` correct text this way. The counts are
/// characters (`text-input-v3` sends bytes, which its adapter converts).
/// Answers whether the view took it, or the engine's or the store's
/// error ([`insert_from_input`]).
///
/// # Errors
///
/// The engine's or the store's error ([`crate::model::ModelError`]).
pub fn delete_surrounding(
    mut parts: Parts<'_>,
    accepts_input: bool,
    before: usize,
    after: usize,
) -> crate::model::Result<bool> {
    if !accepts_input {
        return Ok(false);
    }
    parts.stamp();
    let outcome = ime::delete_surrounding(parts.editor, parts.layout, before, after);
    if let Ok(Some(outcome)) = &outcome {
        parts.after_outcome(outcome);
    }
    parts.note_activity();
    parts.reveal.caret();
    outcome.map(|_| true)
}

#[cfg(feature = "internals")]
/// An assistive technology set the selection: the anchor first, then the
/// focus as an extension of it, so a collapsed request stays collapsed.
/// The caret is revealed, as after any move: a selection a screen reader
/// sets in text that is not laid out (a reader's say-all moves it as it
/// reads) brings that text on screen, laid out, in the next frame.
/// Mapping its text positions back to document positions is the
/// adapter's, because the run nodes are the platform's. The error is the
/// engine's or the store's ([`insert_from_input`]).
///
/// # Errors
///
/// The engine's or the store's error ([`crate::model::ModelError`]).
pub fn set_selection_from_a11y(
    parts: Parts<'_>,
    anchor: usize,
    focus: usize,
) -> crate::model::Result<Response> {
    use crate::engine::drawn::TextEnd;
    set_selection_from_a11y_at(parts, TextEnd::at(anchor), TextEnd::at(focus))
}

pub(crate) fn set_selection_from_a11y_at(
    mut parts: Parts<'_>,
    anchor: crate::engine::drawn::TextEnd,
    focus: crate::engine::drawn::TextEnd,
) -> crate::model::Result<Response> {
    parts.execute(Command::MoveToEnd {
        end: anchor,
        extend: false,
    })?;
    if focus != anchor {
        parts.execute(Command::MoveToEnd {
            end: focus,
            extend: true,
        })?;
    }
    parts.reveal.caret();
    Ok(Response {
        redraw: true,
        ..Response::default()
    })
}

crate::model::pub_for_internals_item! {
    /// An assistive technology replaced the selected text, as typing or
    /// pasting it would (AccessKit's `ReplaceSelectedText`). Ignored unless
    /// the view accepts input, as typing is: a read-only view and one whose
    /// extensions own input take no edit from assistive technology either.
    /// The error is the engine's or the store's ([`insert_from_input`]).
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn replace_from_a11y(
        mut parts: Parts<'_>,
        accepts_input: bool,
        text: &str,
    ) -> crate::model::Result<Response> {
        if !accepts_input {
            return Ok(Response::ignored());
        }
        parts.execute(Command::InsertText(text.to_owned()))?;
        Ok(Response {
            redraw: true,
            ..Response::default()
        })
    }
}

crate::model::pub_for_internals_item! {
    /// An assistive technology set the editor's value (AccessKit's
    /// `SetValue`, which is what macOS's `setAccessibilityValue:` and
    /// Windows's `IValueProvider::SetValue` send): the whole text becomes
    /// `text`, a paragraph per line, as a plain-text paste over everything
    /// would leave it, with the caret at its end. An empty
    /// value empties the document. One undo entry. Ignored unless the view
    /// accepts input, as [`replace_from_a11y`] is. The error is the engine's
    /// or the store's ([`insert_from_input`]).
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn set_value_from_a11y(
        mut parts: Parts<'_>,
        accepts_input: bool,
        text: &str,
    ) -> crate::model::Result<Response> {
        if !accepts_input {
            return Ok(Response::ignored());
        }
        parts.execute(Command::SelectAll)?;
        parts.execute(Command::DeleteBackward(Granularity::Grapheme))?;
        if !text.is_empty() {
            parts.execute(Command::Paste(ClipboardPayload::plain(text)))?;
        }
        Ok(Response {
            redraw: true,
            ..Response::default()
        })
    }
}

struct Capture {
    incoming: Option<PastePayload>,
    outgoing: Option<Copied>,
}

impl Pasteboard for Capture {
    fn read_text(&mut self) -> Option<String> {
        self.incoming.as_ref().map(|payload| payload.text.clone())
    }

    fn read_html(&mut self) -> Option<String> {
        self.incoming.as_ref().and_then(|p| p.html.clone())
    }

    fn read_token(&mut self) -> Option<String> {
        self.incoming.as_ref().and_then(|p| p.token.clone())
    }

    fn write_text(&mut self, text: &str, token: Option<&str>) {
        self.outgoing = Some(Copied {
            text: text.to_owned(),
            html: None,
            token: token.map(str::to_owned),
        });
    }

    fn write_html(&mut self, html: &str) {
        if let Some(copied) = &mut self.outgoing {
            copied.html = Some(html.to_owned());
        }
    }
}

fn take_clipboard(cache: &mut ClipboardCache, outcome: &Outcome, pasteboard: &mut dyn Pasteboard) {
    let Some(copied) = cache.copied(outcome) else {
        return;
    };
    pasteboard.write_text(&copied.text, copied.token.as_deref());
    if let Some(html) = &copied.html {
        pasteboard.write_html(html);
    }
}

fn paste(
    parts: &mut Parts<'_>,
    cache: &mut ClipboardCache,
    pasteboard: &mut dyn Pasteboard,
    plain: bool,
) -> crate::model::Result<Outcome> {
    let payload = if plain {
        pasteboard
            .read_text()
            .filter(|text| !text.is_empty())
            .map(|text| crate::engine::ClipboardPayload {
                text,
                fragment: None,
                html: None,
            })
    } else {
        let token = pasteboard.read_token();
        let text = pasteboard.read_text().unwrap_or_default();
        cache.to_paste(token.as_deref(), text, || pasteboard.read_html())
    };
    let Some(payload) = payload else {
        return Ok(Outcome::Applied(Applied::default()));
    };
    let outcome = parts.editor.execute(Command::Paste(payload));
    parts.sync();
    outcome
}

fn arrow_by_direction(
    key: &Keystroke,
    parts: &mut Parts<'_>,
    shaper: &dyn Shaper,
) -> Option<crate::model::Result<Outcome>> {
    if !matches!(key.key.as_str(), "left" | "right") {
        return None;
    }
    let Some(&Command::MoveBy { unit, extend, .. }) = parts.editor.config().keymap.lookup(key)
    else {
        return None;
    };
    if !matches!(
        unit,
        crate::engine::MoveUnit::Grapheme | crate::engine::MoveUnit::Word
    ) {
        return None;
    }
    parts.edit.move_horizontal(
        parts.editor,
        parts.layout,
        shaper,
        (key.key == "right", unit, extend),
    )
}
