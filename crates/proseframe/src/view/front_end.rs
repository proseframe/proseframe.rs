use std::ops::Range as StdRange;
use std::time::Duration;

use crate::engine::{Editor, Keystroke, Platform, Selection, SurfaceConfig};
use crate::model::{Cursor, Document};

use crate::view::autoscroll::AutoscrollStep;
use crate::view::blink::Blink;
use crate::view::clipboard::{ClipboardCache, Copied, PastePayload, Pasteboard};
use crate::view::clock::{Clock, SystemClock};
use crate::view::control::{self, Controller, Parts, Posture, Response, Session};
use crate::view::editing::EditState;
use crate::view::extension::{
    self, CursorIcon, Extension, Gesture, InputOwner, PointerInput, PointerKind,
};
use crate::view::fit::{self, Fitted, Sizing};
use crate::view::frame::{self, Conditions, FrameState, Inputs, Prepared, Viewport};
use crate::view::ime;
use crate::view::layout::{DocumentLayout, Rect};
use crate::view::reveal::Reveal;
use crate::view::shaper::Shaper;
use crate::view::theme::Theme;
use crate::view::typography::Typography;

/// The state every front end carries between events beside the engine and
/// its layout. See the [module documentation](crate::adapter::front_end) for how an adapter
/// holds it and what is left to the adapter.
#[derive(Debug)]
pub struct FrontEnd {
    pub(crate) edit: EditState,
    pub(crate) extensions: Vec<Box<dyn Extension>>,
    pub(crate) picked: Picked,
    pub(crate) reveal: Reveal,
    pub(crate) state: FrameState,
    pub(crate) blink: Blink,
    pub(crate) control: Controller,
    pub(crate) clipboard: ClipboardCache,
    pub(crate) theme: Theme,
    pub(crate) input: InputOwner,
    pub(crate) editable: bool,
    text_input: bool,
    pub(crate) focused: bool,
    caret_kept: bool,
    caret_steady: bool,
    pub(crate) scale: f32,
    pub(crate) reduced_motion: bool,
    pub(crate) clock: Box<dyn Clock>,
    platform: Platform,
    announced_changes: u64,
    sizing: Sizing,
    fitted_height: Option<f32>,
    announced_height: Option<f32>,
    marked: Option<MarkedText>,
    composing_elsewhere: bool,
    session_time: bool,
    #[cfg(feature = "reflow")]
    pub(crate) reflow: crate::view::reflow::Driver,
    #[cfg(feature = "reflow")]
    settled_height: Option<f32>,
    #[cfg(feature = "reflow")]
    announced_settled: Option<f32>,
}

#[derive(Debug, Default)]
pub(crate) struct Picked {
    pub(crate) seen: Option<u64>,
    pub(crate) owners: Vec<Option<u64>>,
    pub(crate) parts: Vec<PickedParts>,
}

#[derive(Debug, Default)]
pub(crate) struct PickedParts {
    pub(crate) serial: u64,
    pub(crate) block_renderers: Vec<String>,
    pub(crate) inline_renderers: Vec<String>,
    pub(crate) inline_views: Vec<String>,
    pub(crate) text_colors: Vec<String>,
    pub(crate) block_parts: Vec<String>,
    pub(crate) annotations: Vec<String>,
    pub(crate) mark_looks: Vec<String>,
    pub(crate) annotation_looks: Vec<String>,
}

#[derive(Clone, Debug)]
struct MarkedText {
    start: Cursor,
    text: String,
}

impl FrontEnd {
    /// How many frames [`Bound::prepare_settled`] prepares while the
    /// scroll is still moving. A reveal converges in two or three; more
    /// than this many means it is not converging at all.
    pub const SETTLE_PASSES: usize = 8;

    crate::model::pub_for_internals_item! {
        /// A document opened for a front end: the engine over it, configured
        /// by `config`; its layout in `typography`, in step with it; and the
        /// front end's state ([`FrontEnd::new`]).
        pub fn open(
            document: Document,
            config: SurfaceConfig,
            typography: Typography,
        ) -> (Editor, DocumentLayout, FrontEnd) {
            let mut document = document;
            document.take_changes();
            let mut layout = DocumentLayout::new(typography);
            layout.sync(&document);
            let editor = Editor::with_document(document, config);
            layout.set_hiding(Some(editor.hiding().clone()));
            let core = FrontEnd::new(&editor, &layout);
            (editor, layout, core)
        }
    }

    crate::model::pub_for_internals_item! {
        /// The state of a front end over `editor` and `layout`: focused,
        /// editable, the view owning input, the light theme, scale 1, motion
        /// not reduced, the wall clock, the blink at the layout's caret
        /// interval and the keymap's platform.
        pub fn new(editor: &Editor, layout: &DocumentLayout) -> FrontEnd {
            let clock = SystemClock::new();
            let mut blink = Blink::with_interval(layout.typography().caret.blink_interval);
            blink.note_activity(clock.now_ms());
            FrontEnd {
                edit: EditState::new(),
                extensions: Vec::new(),
                picked: Picked::default(),
                reveal: Reveal::new(),
                state: FrameState::default(),
                blink,
                control: Controller::new(),
                clipboard: ClipboardCache::new(),
                theme: Theme::light(),
                input: InputOwner::View,
                editable: editor.access().is_writable(),
                text_input: true,
                focused: true,
                caret_kept: false,
                caret_steady: false,
                scale: 1.0,
                reduced_motion: false,
                clock: Box::new(clock),
                platform: editor.config().keymap.platform(),
                announced_changes: layout.document_changes(),
                sizing: Sizing::Fill,
                fitted_height: None,
                announced_height: None,
                marked: None,
                composing_elsewhere: false,
                session_time: false,
                #[cfg(feature = "reflow")]
                reflow: crate::view::reflow::Driver::default(),
                #[cfg(feature = "reflow")]
                settled_height: None,
                #[cfg(feature = "reflow")]
                announced_settled: None,
            }
        }
    }

    /// How the view takes its height: filling the box its host gives it
    /// (the default) or fitting its content ([`crate::view::fit`]).
    pub fn sizing(&self) -> Sizing {
        self.sizing
    }

    /// Fill the host or fit the content from the next frame on. A front
    /// end asks for its size again when this changes.
    pub fn set_sizing(&mut self, sizing: Sizing) {
        self.sizing = sizing;
        if sizing.fit().is_none() {
            self.fitted_height = None;
        }
    }

    /// The height the last frame fitted the view to, while it fits its
    /// content ([`Prepared::fitted`]); `None` while it fills its host, and
    /// before the first frame. While a motion of hiding and showing runs
    /// (the `reflow` feature), the height it drew in between;
    /// `FrontEnd::settled_height` is the one it is moving to.
    pub fn fitted_height(&self) -> Option<f32> {
        self.fitted_height
    }

    /// The height the view comes to rest at while it fits its content:
    /// [`FrontEnd::fitted_height`] at rest, and while a motion of hiding
    /// and showing runs, the height it ends at. `None` while the view
    /// fills its host.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn settled_height(&self) -> Option<f32> {
        self.settled_height
    }

    /// The height the view comes to rest at, when the frames since the
    /// last call changed it ([`FrontEnd::settled_height`]), while the
    /// motion of hiding and showing is on: once when a motion starts (the
    /// height it ends at), beside the height of each frame it draws, which
    /// [`FrontEnd::take_height_change`] reports. A host that lays out
    /// around a note box and wants to know at once where it ends up asks
    /// this; one that follows the box frame by frame asks the other.
    /// Always `None` with the motion off, and while the view fills its
    /// host. GPUI announces it as `EditorEvent::SettledHeightChanged`.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn take_settled_height_change(&mut self) -> Option<f32> {
        if !self.reflow.is_enabled() {
            return None;
        }
        let now = self.settled_height?;
        if self.announced_settled == Some(now) {
            return None;
        }
        self.announced_settled = Some(now);
        Some(now)
    }

    /// Smooth reflow when what is hidden changes ([`crate::view::reflow`]):
    /// whether it is on, its numbers, its clock, and where a motion is now
    /// ([`crate::view::reflow::Driver::moment`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn reflow(&self) -> &crate::view::reflow::Driver {
        &self.reflow
    }

    /// The motion's state, to change: its numbers
    /// ([`crate::view::reflow::Driver::tuning_mut`]), its clock, a host's
    /// progress, finishing it. Turning it on or off is
    /// [`Bound::set_reflow`] (or a front end's `set_reflow`), which tells
    /// the layout too.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn reflow_mut(&mut self) -> &mut crate::view::reflow::Driver {
        &mut self.reflow
    }

    /// The view's new height, when the frames since the last call changed
    /// it, for a host that lays out around a view fitted to its content
    /// (the rows below a note box move as it grows). Once per change: the
    /// first frame's height, then each frame that drew a different one,
    /// which while a motion of hiding and showing runs is every frame of
    /// it (the `reflow` feature; `FrontEnd::take_settled_height_change`
    /// says apart where it ends).
    /// What changes it is anything that changes the content's height at
    /// the view's width (an edit that adds or removes a line, a new width,
    /// a typography or an empty hint) or the bounds; an edit that changes
    /// no line does not. Always `None` while the view fills its host.
    ///
    /// A notification of its own rather than part of
    /// [`FrontEnd::take_document_changes`]: most document changes leave the
    /// height alone, and a height changes for reasons that are not
    /// document changes at all. A front end asks after every frame and
    /// announces the answer (GPUI's `EditorEvent::HeightChanged`).
    pub fn take_height_change(&mut self) -> Option<f32> {
        let now = self.fitted_height?;
        if self.announced_height == Some(now) {
            return None;
        }
        self.announced_height = Some(now);
        Some(now)
    }

    /// The transactions that changed the document since the last call (or
    /// since this state was made), for a front end's "on change"
    /// notification: GPUI's `EditorEvent::Changed`, egui's
    /// `Response::changed`. What counts as one is
    /// [`DocumentLayout::document_changes`]: document edits only, one per
    /// transaction, never a selection move. A front end asks after every
    /// event it delivers and every frame, and announces each.
    pub fn take_document_changes(&mut self, layout: &DocumentLayout) -> u64 {
        let now = layout.document_changes();
        let new = now.saturating_sub(self.announced_changes);
        self.announced_changes = now;
        new
    }

    crate::model::pub_for_internals_item! {
        /// This state joined to the engine and the layout the front end keeps
        /// beside it, for the calls that need all three.
        pub fn bind<'a>(
            &'a mut self,
            editor: &'a mut Editor,
            layout: &'a mut DocumentLayout,
        ) -> Bound<'a> {
            self.editable = editor.access().is_writable();
            Bound {
                core: self,
                editor,
                layout,
            }
        }
    }

    /// The first installed extension of this concrete type: how a host
    /// drives the state of an extension it installed.
    pub fn extension<E: Extension>(&self) -> Option<&E> {
        extension::find(&self.extensions)
    }

    /// The first installed extension of this concrete type, mutably.
    pub fn extension_mut<E: Extension>(&mut self) -> Option<&mut E> {
        extension::find_mut(&mut self.extensions)
    }

    /// Typing and the keymap's edits are live: editable, with the view
    /// owning input. Selecting, navigating and copying need only the view
    /// to own input.
    pub fn accepts_input(&self) -> bool {
        self.is_editable() && self.input == InputOwner::View
    }

    /// The engine or store errors the events delivered since the last
    /// call met, oldest first: an adapter
    /// asks after every event it delivers and reports each to its host.
    /// A refusal is not one.
    pub fn take_failures(&mut self) -> Vec<crate::model::ModelError> {
        self.control.take_failures()
    }

    /// The commands a field's view passed on while handling events since
    /// the last call, oldest first: the field's Undo and Redo
    /// ([`crate::document::Field`]), which the host runs on the outer
    /// document. An adapter asks after every event it delivers.
    pub fn take_forwarded(&mut self) -> Vec<crate::engine::Command> {
        self.control.take_forwarded()
    }

    /// Whether the caret blinks now: while the view takes typing and
    /// holds focus, and its window holds the platform's focus too (an
    /// active window). A window in the background shows no caret and is
    /// not woken for one.
    pub fn caret_blinks(&self, window_focused: bool) -> bool {
        self.accepts_input() && self.focused && window_focused
    }

    /// Whether the caret is drawn this instant: while it blinks
    /// ([`FrontEnd::caret_blinks`]) and its [`FrontEnd::blink`] is in an
    /// on phase, which it is for one whole interval after any edit or
    /// movement; and, steady, while it is kept
    /// ([`FrontEnd::caret_kept_visible`]).
    pub fn caret_visible(&self, window_focused: bool) -> bool {
        self.caret_kept_visible(window_focused)
            || (self.caret_blinks(window_focused) && self.blink.on(self.clock.now_ms()))
    }

    /// Whether the caret is drawn steady because it is kept
    /// ([`FrontEnd::set_caret_kept`]): the view takes typing but does not
    /// hold focus, in an active window. It does not blink, so it asks for
    /// no frames.
    pub fn caret_kept_visible(&self, window_focused: bool) -> bool {
        self.caret_kept && !self.focused && window_focused && self.accepts_input()
    }

    /// Whether the caret is kept drawn while the view does not hold focus
    /// ([`FrontEnd::set_caret_kept`]).
    pub fn caret_kept(&self) -> bool {
        self.caret_kept
    }

    /// Keep the caret drawn, steady, while the view does not hold focus,
    /// or stop. For a host whose own field takes the keyboard for a moment
    /// on the document's behalf, where the document's caret still says
    /// where the result goes: a search popover opened at the caret. Off
    /// by default; with focus back the caret blinks as before.
    pub fn set_caret_kept(&mut self, kept: bool) {
        self.caret_kept = kept;
    }

    /// Whether the caret is held steady, never blinking, whatever the
    /// typography's [`CaretStyle::blink_interval`]
    /// ([`FrontEnd::set_caret_steady`]).
    ///
    /// [`CaretStyle::blink_interval`]: crate::view::typography::CaretStyle::blink_interval
    pub fn caret_steady(&self) -> bool {
        self.caret_steady
    }

    /// Hold the caret steady, as a zero blink interval does: drawn
    /// whenever it would be, and no timer asked for. Off again, it blinks
    /// at the typography's interval from the next frame.
    /// For a host-wide "don't blink the caret" setting (an accessibility
    /// preference, or a headless capture that must not depend on where in
    /// the blink it lands). Off by default: the caret blinks at the
    /// typography's interval. The GPUI adapter sets it every render from
    /// the app's `CaretBlink` global (`proseframe::gpui::CaretBlink`).
    pub fn set_caret_steady(&mut self, steady: bool) {
        self.caret_steady = steady;
        if steady {
            self.blink.set_interval(Duration::ZERO);
        }
    }

    /// How long until the caret's next phase, for the adapter's timer to
    /// ask for the frame that draws it, and no frames in between. `None`
    /// while the caret does not blink, and for a caret whose interval is
    /// zero, which never changes.
    pub fn next_blink(&self, window_focused: bool) -> Option<Duration> {
        if self.caret_blinks(window_focused) {
            self.blink.next_toggle(self.clock.now_ms())
        } else {
            None
        }
    }

    /// The keymap's platform: the Mac's line-edge convention or the
    /// others'.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    crate::model::pub_for_internals! {
        fn posture(&self) -> Posture {
            Posture {
                input: self.input,
                theme: self.theme,
                reduced_motion: self.reduced_motion,
                accepts_input: self.accepts_input(),
                editable: self.is_editable(),
                mac: self.platform.is_mac(),
            }
        }
    }

    /// What the paint borrows from this front end for one frame
    /// ([`crate::adapter::front_end::paint::Hooks::parts`]): the extensions, the
    /// frame's `annotations` ([`Prepared::annotations`]), the layout's
    /// typography, and whether the caret is drawn
    /// ([`FrontEnd::caret_visible`] with `window_focused`). Its
    /// [`nodes`](crate::adapter::front_end::paint::PaintParts::nodes) are empty: a front
    /// end that paints node views sets them to the frame's
    /// ([`Prepared::nodes`]).
    pub fn paint_parts<'a>(
        &'a mut self,
        layout: &'a DocumentLayout,
        annotations: &'a [frame::MeasuredAnnotation],
        window_focused: bool,
    ) -> crate::view::paint::PaintParts<'a> {
        let caret_visible = self.caret_visible(window_focused);
        crate::view::paint::PaintParts {
            extensions: &mut self.extensions,
            annotations,
            typography: layout.typography(),
            caret_visible,
            nodes: &[],
        }
    }

    /// The colors.
    pub fn theme(&self) -> Theme {
        self.theme
    }

    /// Paint in `theme` from the next frame on.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// Whether the document may be edited from this view: its access
    /// ([`crate::Document::access`]) as of the last event or frame, and
    /// the view a text input ([`Self::set_text_input`]).
    pub fn is_editable(&self) -> bool {
        self.editable && self.text_input
    }

    /// Whether this view is a text input: on by default. A view that is
    /// not one is drawn, hovered and named to assistive technology as a
    /// view of a read-only document, and takes no typing, keys or input
    /// method, while the document itself stays writable to code and to
    /// its other views. It still selects, navigates and copies.
    pub fn set_text_input(&mut self, on: bool) {
        self.text_input = on;
    }

    /// Whether this view is a text input ([`Self::set_text_input`]).
    pub fn is_text_input(&self) -> bool {
        self.text_input
    }

    /// Whether the view holds keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Record whether the view holds keyboard focus. The platform's focus
    /// is the truth; the adapter copies it here before a frame.
    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    /// Device pixels per logical pixel: the window's scale factor, the
    /// display's backing scale. Text is laid out for it, and a change lays
    /// every block out again.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Set the device pixels per logical pixel the next frame lays out at.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// Whether the platform asks for reduced motion. The view only
    /// carries the flag; an extension that animates reads
    /// [`Host::reduced_motion`](crate::extension::Host::reduced_motion).
    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Record whether the platform asks for reduced motion.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    /// Where each event reads the time it happens at, which the engine
    /// groups undo by ([`crate::view::clock`]) and the caret blinks by
    /// ([`FrontEnd::blink`]). The wall clock unless replaced; the session's
    /// clock for a view of a shared document ([`crate::adapter::front_end::Mount::open`]), where each
    /// event takes the time the session sampled for it. A host that edits
    /// the engine directly tells it the time first
    /// (`editor.set_time_ms(core.clock().now_ms())`).
    pub fn clock(&self) -> &dyn Clock {
        &*self.clock
    }

    /// Read the time from `clock` from now on: event times, the blink and
    /// the frames' `dt` (a test's manual clock, a host's animation clock).
    /// On a view of a shared document, its events then stop taking the
    /// session's time.
    pub fn set_clock(&mut self, clock: impl Clock + 'static) {
        self.clock = Box::new(clock);
        self.session_time = false;
    }

    /// Ease the page as a drag scrolls it
    /// ([`crate::view::autoscroll`]): `start` makes an easing for each
    /// drag, dropped when the drag ends, so what it remembers stays within
    /// one. Each frame it is told where the page is and where it is
    /// heading, and answers where the page should be now, which is kept
    /// within the document; frames keep coming until it arrives.
    ///
    /// With none set the page goes straight to where it is heading, as it
    /// does under reduced motion and the moment the drag ends.
    ///
    /// For a view fitted to its content, the steps its host's scroller is
    /// asked for are eased already, and `page` counts them.
    pub fn set_autoscroll_easing<E>(&mut self, start: impl Fn() -> E + 'static)
    where
        E: FnMut(AutoscrollStep) -> f32 + 'static,
    {
        self.control.autoscroll.set_easing(start);
    }

    pub(crate) fn time_by_session(&mut self, clock: Box<dyn Clock>) {
        self.clock = clock;
        self.session_time = true;
    }

    pub(crate) fn set_composing_elsewhere(&mut self, elsewhere: bool) {
        self.composing_elsewhere = elsewhere;
    }

    fn event_ms(&self, editor: &Editor) -> u64 {
        if self.session_time {
            editor.time_ms()
        } else {
            self.clock.now_ms()
        }
    }

    /// Who handles the input the extensions pass on. Changed with
    /// [`Bound::set_input_owner`].
    pub fn input_owner(&self) -> InputOwner {
        self.input
    }

    crate::model::pub_for_internals_item! {
        /// The interaction state (affinity, goal column, drag, resize).
        pub fn edit_state(&self) -> &EditState {
            &self.edit
        }
    }

    /// The extensions, in the order they were installed.
    pub fn extensions(&self) -> &[Box<dyn Extension>] {
        &self.extensions
    }

    /// The extensions, mutably: for removing or reordering them. A
    /// feature added to the document brings its renderers and its engine
    /// configuration; an extension pushed here comes without them.
    pub fn extensions_mut(&mut self) -> &mut Vec<Box<dyn Extension>> {
        &mut self.extensions
    }

    /// Ask the next frame to scroll the caret into view.
    pub fn reveal_caret(&mut self) {
        self.reveal.caret();
    }

    /// What the frame pipeline carries between frames: the scroll, the
    /// last column, the counters.
    pub fn frame_state(&self) -> &FrameState {
        &self.state
    }

    /// What the frame pipeline carries between frames, mutably: how a
    /// host scrolls the view ([`FrameState::scroll_by`]).
    pub fn frame_state_mut(&mut self) -> &mut FrameState {
        &mut self.state
    }

    /// The caret's blink phase, told the time by [`FrontEnd::clock`]. The
    /// timer that asks for the frame that draws the next phase is the
    /// adapter's ([`FrontEnd::next_blink`]).
    pub fn blink(&self) -> &Blink {
        &self.blink
    }

    /// The caret's blink phase, mutably (its interval, a restart).
    pub fn blink_mut(&mut self) -> &mut Blink {
        &mut self.blink
    }

    crate::model::pub_for_internals! {
        #[cfg_attr(not(feature = "internals"), allow(dead_code, reason = "the GPUI adapter calls it"))]
        fn controller(&self) -> &Controller {
            &self.control
        }

        fn controller_mut(&mut self) -> &mut Controller {
            &mut self.control
        }
    }

    /// The last copied payload, kept with the token its copy wrote on the
    /// clipboard.
    pub fn clipboard_cache(&self) -> &ClipboardCache {
        &self.clipboard
    }

    /// The pointer shape the view wants now: a running gesture's
    /// ([`Gesture::cursor`]), else the one for where it is: text, a column
    /// edge, an extension's. Naming the platform's pointer for it is the
    /// adapter's.
    pub fn cursor(&self) -> CursorIcon {
        if let Some(cursor) = self.control.gesture().and_then(|g| g.cursor) {
            return cursor;
        }
        control::cursor(self.input, self.is_editable(), &self.edit, &self.extensions)
    }

    /// Begin a gesture owned by the installed extension of type `E`
    /// ([`Gesture`]): what a hosted element's own press calls (a grip in a
    /// node), since the element may be gone (scrolled off, collapsed)
    /// before the drag ends and its own listeners with it. From now until
    /// the release, Escape or [`FrontEnd::end_gesture`], every move and the
    /// release reach `E`'s [`Extension::gesture`] wherever the pointer is,
    /// and the view takes no press and makes no selection. The adapter
    /// focuses the view, so Escape arrives (a front end's
    /// `begin_gesture::<E>` does). Answers false, and begins nothing, when
    /// no extension of type `E` is installed.
    pub fn begin_gesture<E: Extension>(
        &mut self,
        gesture: Gesture,
        layout: &mut DocumentLayout,
    ) -> bool {
        if self.extension::<E>().is_none() {
            return false;
        }
        self.control
            .begin_gesture(std::any::TypeId::of::<E>(), gesture, &mut self.edit, layout);
        true
    }

    /// End the running gesture without telling its owner.
    pub fn end_gesture(&mut self) {
        self.control.end_gesture();
    }

    /// The gesture running, if one is.
    pub fn gesture(&self) -> Option<Gesture> {
        self.control.gesture()
    }
}

/// A [`FrontEnd`] joined to its document and layout for one call
/// ([`crate::adapter::front_end::Mount::bind`]): every frame goes through
/// here.
#[derive(Debug)]
pub struct Bound<'a> {
    /// The front end's state.
    pub core: &'a mut FrontEnd,
    /// The engine.
    #[cfg(feature = "internals")]
    pub editor: &'a mut Editor,
    #[cfg(not(feature = "internals"))]
    pub(crate) editor: &'a mut Editor,
    /// The layout cache.
    pub layout: &'a mut DocumentLayout,
}

impl Bound<'_> {
    /// Hand input to the extensions or take it back. Handing it over ends
    /// any drag and cancels any composition; taking it back resets the
    /// interaction state and reveals the caret. Every extension is told
    /// afterwards.
    pub fn set_input_owner(&mut self, input: InputOwner) {
        if input == self.core.input {
            return;
        }
        self.core.input = input;
        self.core.marked = None;
        let (control, parts) = self.control_and_parts();
        control.input_owner_changed(input, parts);
        for extension in &mut self.core.extensions {
            extension.input_owner_changed(input);
        }
    }

    crate::model::pub_for_internals_item! {
        /// Merge a peer's changes into the document on screen (`peer` is a
        /// replica of this document), and bring the layout up to date with
        /// them. The selection follows the text it was on, and nothing
        /// scrolls: it is not this user's edit.
        ///
        /// # Errors
        ///
        /// [`ModelError::DocumentMismatch`](crate::model::ModelError::DocumentMismatch) for a peer
        /// that is not a replica of this document, and the store's error.
        pub fn merge(&mut self, peer: &mut Document) -> crate::model::Result<crate::engine::Outcome> {
            let mut parts = self.parts();
            parts.stamp();
            let outcome = parts.editor.merge(peer);
            parts.sync();
            outcome
        }
    }

    crate::model::pub_for_internals! {
        fn parts(&mut self) -> Parts<'_> {
            self.control_and_parts().1
        }

        fn control_and_parts(&mut self) -> (&mut Controller, Parts<'_>) {
            let now_ms = self.core.event_ms(self.editor);
            let core = &mut *self.core;
            (
                &mut core.control,
                Parts {
                    editor: self.editor,
                    layout: self.layout,
                    edit: &mut core.edit,
                    blink: &mut core.blink,
                    reveal: &mut core.reveal,
                    now_ms,
                },
            )
        }

        fn split<'s>(
            &'s mut self,
            shaper: &'s dyn Shaper,
        ) -> (&'s mut Controller, Parts<'s>, Session<'s>) {
            let now_ms = self.core.event_ms(self.editor);
            let core = &mut *self.core;
            core.control.set_fitted(core.sizing.fit().is_some());
            (
                &mut core.control,
                Parts {
                    editor: self.editor,
                    layout: self.layout,
                    edit: &mut core.edit,
                    blink: &mut core.blink,
                    reveal: &mut core.reveal,
                    now_ms,
                },
                Session {
                    extensions: &mut core.extensions,
                    state: &mut core.state,
                    cache: &mut core.clipboard,
                    shaper,
                },
            )
        }
    }

    /// One frame of the pipeline for a view of `size` logical pixels,
    /// drawing nothing ([`crate::extension::frame`]). The caret
    /// blinks at the interval the layout's typography gives it, unless it
    /// is held steady ([`FrontEnd::set_caret_steady`]).
    ///
    /// Separable from painting, so a front end that is asked for its size
    /// before it draws can measure with this alone.
    ///
    /// A view fitted to its content is drawn at `size` as well: pass the
    /// size [`Bound::frame_size`] answers. The height it fitted is kept
    /// for [`FrontEnd::take_height_change`].
    pub fn prepare(&mut self, shaper: &dyn Shaper, size: (f32, f32)) -> Prepared {
        self.drop_refused_composition();
        #[cfg(feature = "reflow")]
        let before = (self.core.state.scroll_y(), self.core.fitted_height);
        let core = &mut *self.core;
        core.blink.set_interval(if core.caret_steady {
            Duration::ZERO
        } else {
            self.layout.typography().caret.blink_interval
        });
        let accepts_input = core.accepts_input();
        let clock = &core.clock;
        let prepared = frame::prepare_on(
            &mut core.state,
            Inputs {
                editor: self.editor,
                layout: self.layout,
                edit: &mut core.edit,
                extensions: &mut core.extensions,
                reveal: &mut core.reveal,
                shaper,
            },
            Conditions {
                size,
                theme: core.theme,
                scale: core.scale,
                input: core.input,
                focused: core.focused,
                reduced_motion: core.reduced_motion,
                accepts_input,
                sizing: core.sizing,
            },
            || clock.now(),
        );
        core.fitted_height = prepared.fitted.map(|fitted| fitted.height);
        core.control
            .take_gesture(&prepared.effects, &mut core.edit, self.layout);
        #[cfg(feature = "reflow")]
        let prepared = self.reflow_frame(prepared, shaper, before);
        prepared
    }

    #[cfg(feature = "reflow")]
    fn reflow_frame(
        &mut self,
        mut prepared: Prepared,
        shaper: &dyn Shaper,
        before: (f32, Option<f32>),
    ) -> Prepared {
        let core = &mut *self.core;
        core.settled_height = prepared.fitted.map(|fitted| fitted.height);
        if !core.reflow.is_enabled() {
            core.reflow.drew();
            return prepared;
        }
        let started = std::time::Instant::now();
        let now = core.clock.now_ms();
        let snap = core.reduced_motion || !shaper.paints_glyphs();
        core.reflow
            .notice(self.layout, before.0, before.1, now, snap);
        core.reflow.drew();
        self.layout.disarm_edit();
        let scroll = core.state.scroll_y();
        let overscan = core.state.overscan();
        let viewport = prepared.frame.viewport;
        let tall = prepared
            .fitted
            .map_or(viewport.height, |f| f.content_height.max(viewport.height));
        let band = (viewport.y - overscan, viewport.y + tall + overscan);
        core.reflow.build(
            self.layout,
            scroll,
            band,
            &core.theme,
            prepared.fitted.map(|f| f.height),
            shaper.draws_decorations(),
        );
        core.reflow.drop_stale(self.layout);
        if let Some(moment) = core.reflow.advance(now) {
            if let Some(height) = moment.height() {
                core.fitted_height = Some(height);
            }
            let layout = &mut *self.layout;
            let table_firsts: Vec<(crate::model::TableId, Option<usize>)> = layout
                .tables()
                .iter()
                .map(|table| {
                    let first = table
                        .cells
                        .iter()
                        .filter_map(|cell| cell.blocks.first().copied())
                        .min();
                    (table.id.clone(), first)
                })
                .collect();
            let layout: &crate::view::layout::DocumentLayout = layout;
            let mut frame = crate::view::reflow::frame_presented(
                &moment,
                &core.theme,
                layout.typography(),
                (&prepared.nodes, &prepared.inline),
                &|index| layout.block_opacity(index),
                &|id| {
                    table_firsts
                        .iter()
                        .find(|(table, _)| table == id)
                        .and_then(|(_, first)| *first)
                        .map_or(1.0, |first| layout.block_opacity(first))
                },
            );
            frame.gaps = moment
                .gaps()
                .into_iter()
                .filter_map(|gap| Some((gap.after?, gap.rect)))
                .collect();
            prepared.reflow = Some(frame);
        }
        if core.reflow.wants_frames() {
            prepared.effects.animate = true;
        }
        core.state.stats_mut().reflow = started.elapsed();
        prepared
    }

    /// Animate hiding and showing ([`crate::view::reflow`]) or stop: from
    /// the next change of what is hidden on, the text moves to its new
    /// place rather than snapping, the caret and the selection are hidden
    /// while it does, and a key, a click, a scroll or the input method
    /// finishes the motion before it is handled. Off by default; the
    /// platform's reduced motion snaps, and so does a front end that
    /// cannot paint glyphs one by one
    /// ([`crate::extension::shaper::Shaper::paints_glyphs`]). The numbers and
    /// the clock are [`FrontEnd::reflow_mut`]'s.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_reflow(&mut self, on: bool) {
        self.core.reflow.set_enabled(on, self.layout);
    }

    /// Animate the changes to the document the view takes in until its
    /// next frame ([`DocumentLayout::animate_next_edit`]): a host that
    /// edits the document itself calls this first, and the page slides
    /// and fades from what it was to what the edit made of it, text moved
    /// between paragraphs included. Nothing with the motion off
    /// ([`Bound::set_reflow`]); typing and the view's own commands never
    /// animate.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn animate_next_edit(&mut self) {
        self.layout.animate_next_edit();
    }

    /// Animate the Undo and Redo the view runs, as a host's edit is
    /// ([`DocumentLayout::set_animate_undo_redo`]). Off by default.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_animate_undo_redo(&mut self, on: bool) {
        self.layout.set_animate_undo_redo(on);
    }

    /// Run the last motion of hiding and showing again from its start, if
    /// the page it ended on is still the one on screen (to look at it
    /// again while tuning). Answers whether it did; ask for a frame.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn replay_reflow(&mut self) -> bool {
        let now = self.core.clock.now_ms();
        self.core.reflow.replay(self.layout, now)
    }

    /// The height a view fitted to its content is drawn at now while a
    /// motion of hiding and showing moves it: the height before the change
    /// until its first frame, the height in between after. `None` while
    /// nothing moves the height. What a front end asks its framework for
    /// instead of the measured height ([`Bound::frame_size`] does).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn reflow_height(&self) -> Option<f32> {
        self.core.reflow.height_at(self.core.clock.now_ms())
    }

    /// Show the document as `presentation` says from the next frame on
    /// ([`crate::view::presentation`],
    /// [`DocumentLayout::set_presentation`]): nodes dimmed or collapsed and
    /// gaps open, for a host's gesture.
    pub fn set_presentation(&mut self, presentation: crate::view::presentation::Presentation) {
        self.layout
            .set_presentation(self.editor.document(), presentation);
    }

    crate::model::pub_for_internals! {
        fn wheel(
            &mut self,
            dy: f32,
            shaper: &dyn Shaper,
            pasteboard: &mut dyn Pasteboard,
        ) -> Response {
            #[cfg(feature = "reflow")]
            let moving = self.core.reflow.is_moving();
            #[cfg(not(feature = "reflow"))]
            let moving = false;
            #[cfg(feature = "reflow")]
            self.core.reflow.take_over_scroll();
            let before = self.core.state.scroll_y();
            self.core.state.scroll_by(dy);
            let scrolled = self.core.state.scroll_y() != before;
            self.core
                .control
                .shift_origin(before - self.core.state.scroll_y());
            let mut response = Response {
                redraw: moving || scrolled,
                ..Response::default()
            };
            if scrolled && self.core.control.gesture().is_some() {
                let posture = self.core.posture();
                let (control, parts, session) = self.split(shaper);
                let moved = control.gesture_scrolled(parts, session, posture, pasteboard);
                response.redraw |= moved.redraw;
                response.animate |= moved.animate;
            }
            response
        }

        #[cfg_attr(not(feature = "internals"), allow(dead_code, reason = "the GPUI adapter calls it"))]
        fn cancel_gesture(
            &mut self,
            shaper: &dyn Shaper,
            pasteboard: &mut dyn Pasteboard,
        ) -> Response {
            let posture = self.core.posture();
            let (control, parts, session) = self.split(shaper);
            control.cancel_gesture(parts, session, posture, pasteboard)
        }
    }

    /// Begin a gesture owned by the installed extension of type `E`
    /// ([`FrontEnd::begin_gesture`]).
    pub fn begin_gesture<E: Extension>(&mut self, gesture: Gesture) -> bool {
        self.core.begin_gesture::<E>(gesture, self.layout)
    }

    fn finish_reflow(&mut self) {
        #[cfg(feature = "reflow")]
        {
            self.core.reflow.finish();
            self.layout.disarm_edit();
        }
    }

    /// The height the view takes at `width` fitted to its content, drawing
    /// nothing (`crate::view::fit::measure`): every block laid out at the
    /// column `width` gives, in the theme and at the scale of the last
    /// frame (or of [`FrontEnd::set_theme`] and [`FrontEnd::set_scale`]
    /// since), kept between the bounds of [`FrontEnd::sizing`]. While the
    /// view fills its host the content's height is answered unbounded.
    ///
    /// What a front end calls when its framework asks for its size, and
    /// what a host calls to lay out around a note before it is drawn.
    pub fn measure(&mut self, shaper: &dyn Shaper, width: f32) -> Fitted {
        let fitted = fit::measure(
            self.editor,
            self.layout,
            shaper,
            width,
            self.core.theme,
            self.core.scale,
            self.core.sizing.fit().unwrap_or_default(),
        );
        #[cfg(feature = "reflow")]
        if self.core.reflow.is_enabled() {
            let core = &mut *self.core;
            let snap = core.reduced_motion || !shaper.paints_glyphs();
            let now = core.clock.now_ms();
            let scroll = core.state.scroll_y();
            core.reflow
                .notice(self.layout, scroll, core.fitted_height, now, snap);
        }
        fitted
    }

    /// The size to draw a frame at in a host box of `size`: the box itself
    /// while the view fills its host; its width and the fitted height
    /// ([`Bound::measure`]) while the view fits its content.
    pub fn frame_size(&mut self, shaper: &dyn Shaper, size: (f32, f32)) -> (f32, f32) {
        match self.core.sizing {
            Sizing::Fill => size,
            Sizing::FitContent(_) => {
                let height = self.measure(shaper, size.0).height;
                #[cfg(feature = "reflow")]
                let height = self.reflow_height().unwrap_or(height);
                (size.0, height)
            }
        }
    }

    /// Frames until the scroll has settled, and the settled one: for a
    /// front end that draws **one** image and has no later frame to
    /// converge in ([`Prepared::scroll_settled`]). The caret reveal, if
    /// one was asked for, is asked for again before each repeat, so the
    /// sequence is the one a window would have run.
    ///
    /// # Panics
    ///
    /// After [`FrontEnd::SETTLE_PASSES`] frames: a reveal that never
    /// settles means the block heights above the viewport keep changing.
    pub fn prepare_settled(&mut self, shaper: &dyn Shaper, size: (f32, f32)) -> Prepared {
        let wants_caret = self.core.reveal.wants_caret();
        let mut prepared = self.prepare(shaper, size);
        let mut passes = 1;
        while !prepared.scroll_settled {
            assert!(
                passes < FrontEnd::SETTLE_PASSES,
                "the scroll never settled in {} frames: the reveal keeps moving the page, \
                 which means the block heights above the viewport are still changing",
                FrontEnd::SETTLE_PASSES
            );
            if wants_caret {
                self.core.reveal.caret();
            }
            prepared = self.prepare(shaper, size);
            passes += 1;
        }
        prepared
    }

    /// Where document `(0, 0)` lands for a view whose top-left is `at` and
    /// which is `width` wide, once a frame has fixed its `viewport`
    /// ([`Prepared::viewport`]): the column centered in the view, its top
    /// the typography's padding less the scroll the frame settled on. The
    /// controller is told, so pointer events are resolved against it until
    /// the next frame is placed.
    ///
    /// This is the one piece of per-frame arithmetic between document
    /// space and the adapter's coordinates.
    pub fn place(&mut self, at: (f32, f32), width: f32, viewport: Viewport) -> (f32, f32) {
        let padding = self.layout.typography().padding;
        let origin = (
            at.0 + (width - viewport.content_width) / 2.0,
            at.1 + padding - self.core.state.scroll_y(),
        );
        self.core.control.set_origin(Some(origin));
        origin
    }

    crate::model::pub_for_internals! {
        fn key_down(
            &mut self,
            key: &Keystroke,
            shaper: &dyn Shaper,
            pasteboard: &mut dyn Pasteboard,
        ) -> Response {
            self.finish_reflow();
            self.settle_composition_elsewhere();
            self.core.marked = None;
            let posture = self.core.posture();
            let (control, parts, session) = self.split(shaper);
            control.key_down(key, parts, session, posture, pasteboard)
        }

        #[cfg_attr(not(feature = "internals"), allow(dead_code, reason = "the doors deliver each half"))]
        fn pointer(
            &mut self,
            input: PointerInput,
            shaper: &dyn Shaper,
            pasteboard: &mut dyn Pasteboard,
        ) -> Response {
            let mut response = self.pointer_anywhere(input, shaper, pasteboard);
            let r = self.pointer_on_view(input, shaper, pasteboard);
            response.consumed |= r.consumed;
            response.redraw |= r.redraw;
            response.focus |= r.focus;
            response.animate |= r.animate;
            response
        }

        fn pointer_anywhere(
            &mut self,
            input: PointerInput,
            shaper: &dyn Shaper,
            pasteboard: &mut dyn Pasteboard,
        ) -> Response {
            if input.kind != PointerKind::Move {
                return Response::ignored();
            }
            let posture = self.core.posture();
            let (control, parts, session) = self.split(shaper);
            control.pointer_move_any(input, parts, session, posture, pasteboard)
        }

        fn pointer_on_view(
            &mut self,
            input: PointerInput,
            shaper: &dyn Shaper,
            pasteboard: &mut dyn Pasteboard,
        ) -> Response {
            if input.kind == PointerKind::Down {
                self.finish_reflow();
                self.core.marked = None;
            }
            let posture = self.core.posture();
            let (control, parts, session) = self.split(shaper);
            match input.kind {
                PointerKind::Down => control.mouse_down(input, parts, session, posture, pasteboard),
                PointerKind::Move => control.mouse_move(input, parts, session, posture),
                PointerKind::Up => control.mouse_up(input, parts, session, posture, pasteboard),
            }
        }

        fn paste(
            &mut self,
            payload: PastePayload,
            shaper: &dyn Shaper,
        ) -> (Response, Option<Copied>) {
            self.finish_reflow();
            let posture = self.core.posture();
            let (control, parts, session) = self.split(shaper);
            control.paste(payload, parts, session, posture)
        }

        fn copy(&mut self, shaper: &dyn Shaper) -> (Response, Option<Copied>) {
            let posture = self.core.posture();
            let (control, parts, session) = self.split(shaper);
            control.copy(parts, session, posture)
        }

        fn cut(&mut self, shaper: &dyn Shaper) -> (Response, Option<Copied>) {
            self.finish_reflow();
            let posture = self.core.posture();
            let (control, parts, session) = self.split(shaper);
            control.cut(parts, session, posture)
        }

        fn autoscroll(&mut self, shaper: &dyn Shaper) -> Option<Response> {
            if !self.core.control.wants_autoscroll(&self.core.edit) {
                return None;
            }
            let now = self.core.clock.now();
            #[cfg(feature = "reflow")]
            let before = (
                self.core.control.gesture().is_some(),
                self.core.state.scroll_y(),
            );
            let posture = self.core.posture();
            let (control, parts, session) = self.split(shaper);
            let response = control.autoscroll_step(now, parts, session, posture);
            #[cfg(feature = "reflow")]
            if before.0 && self.core.state.scroll_y() != before.1 {
                self.core.reflow.take_over_scroll();
            }
            Some(response)
        }

        fn keeps_scrolling(&self) -> bool {
            let core = &*self.core;
            core.control
                .keeps_scrolling(&core.edit, &core.state, self.layout)
        }

        fn insert_from_input(&mut self, range_utf16: Option<StdRange<usize>>, text: &str) -> bool {
            self.finish_reflow();
            self.settle_composition_elsewhere();
            self.drop_refused_composition();
            let accepts_input = self.core.accepts_input();
            if accepts_input && range_utf16.is_none() {
                self.select_orphaned_marked_text();
            }
            let taken = control::insert_from_input(self.parts(), accepts_input, range_utf16, text);
            self.core.marked = None;
            self.taken(taken)
        }
    }

    fn settle_composition_elsewhere(&mut self) {
        if !self.core.composing_elsewhere || !self.editor.is_composing() {
            return;
        }
        self.core.marked = None;
        let taken = control::accept_marked_text(self.parts());
        self.taken(taken);
    }

    fn drop_refused_composition(&mut self) {
        if self.core.accepts_input() || !self.editor.is_composing() || self.core.composing_elsewhere
        {
            return;
        }
        self.core.marked = None;
        let mut parts = self.parts();
        parts.stamp();
        let canceled = parts.editor.cancel_composition();
        parts.sync();
        if let Err(error) = canceled {
            self.core.control.note_failure(error);
        }
    }

    fn select_orphaned_marked_text(&mut self) {
        if self.editor.is_composing() {
            return;
        }
        let Some(marked) = self.core.marked.take() else {
            return;
        };
        let doc = self.editor.document();
        let Ok(start) = doc.position(&marked.start) else {
            return;
        };
        let end = start + marked.text.chars().count();
        if end <= doc.len() && doc.text_range(crate::model::Range::new(start, end)) == marked.text {
            let _ = self.editor.set_selection(Selection::new(start, end));
        }
    }

    fn marked_now(&self) -> Option<MarkedText> {
        let range = self.editor.composition_range()?;
        let doc = self.editor.document();
        Some(MarkedText {
            start: doc.cursor_at(range.start).ok()?,
            text: doc.text_range(range),
        })
    }

    fn taken(&mut self, taken: crate::model::Result<bool>) -> bool {
        taken.unwrap_or_else(|error| {
            self.core.control.note_failure(error);
            true
        })
    }

    pub(crate) fn responded(&mut self, response: crate::model::Result<Response>) -> Response {
        response.unwrap_or_else(|error| {
            self.core.control.note_failure(error);
            Response {
                redraw: true,
                ..Response::default()
            }
        })
    }

    crate::model::pub_for_internals! {
        fn replace_and_mark(
            &mut self,
            range_utf16: Option<StdRange<usize>>,
            text: &str,
            caret_utf16: Option<StdRange<usize>>,
        ) -> bool {
            self.finish_reflow();
            self.settle_composition_elsewhere();
            self.drop_refused_composition();
            let accepts_input = self.core.accepts_input();
            if accepts_input && range_utf16.is_none() {
                self.select_orphaned_marked_text();
            }
            let taken =
                control::replace_and_mark(self.parts(), accepts_input, range_utf16, text, caret_utf16);
            self.core.marked = if text.is_empty() {
                None
            } else {
                self.marked_now()
            };
            self.taken(taken)
        }

        fn accept_marked_text(&mut self) -> bool {
            self.core.marked = None;
            let taken = control::accept_marked_text(self.parts());
            self.taken(taken)
        }

        fn delete_surrounding(&mut self, before: usize, after: usize) -> bool {
            self.finish_reflow();
            self.settle_composition_elsewhere();
            self.drop_refused_composition();
            let accepts_input = self.core.accepts_input();
            let taken = control::delete_surrounding(self.parts(), accepts_input, before, after);
            self.taken(taken)
        }

        fn ime_caret_rect(&mut self, shaper: &dyn Shaper) -> Rect {
            if !self.editor.is_composing() && self.editor.is_collapsed() {
                let head = self.editor.selection_ends().1;
                if head.inner > 0 {
                    return self.layout.bounds_for_caret_at(
                        self.editor.document(),
                        head,
                        crate::view::layout::Affinity::Downstream,
                        shaper,
                    );
                }
            }
            let range_utf16 = match ime::marked_range_utf16(self.editor, self.layout) {
                Some(range) => range,
                None => ime::selected_range_utf16(self.editor, self.layout).0,
            };
            let range = ime::doc_range(self.editor, self.layout, &range_utf16);
            self.layout
                .bounds_for_position(self.editor.document(), range.start, shaper)
        }
    }
}
