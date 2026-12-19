use std::cell::{OnceCell, RefCell};
use std::ops::Range as StdRange;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::document::Backend;
use crate::engine::{Command, Editor, Keystroke, Outcome};
use crate::model::Range;
use crate::model::{Place, TextRange};
#[cfg(feature = "gpui")]
use gpui::{A11ySubtreeBuilder, Role};
use gpui::{
    App, AvailableSpace, Bounds, Context, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement, KeyDownEvent,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render,
    Rgba, Size, Style, Task, UTF16Selection, Window, WindowAppearance, div, prelude::*, px,
    relative,
};

#[cfg(feature = "gpui")]
use crate::adapter::front_end::A11yAction;
use crate::adapter::front_end::{
    Accessible, Area, Event, Framed, ImeAnswer, ImeEvent, ImeQuery, Pointer, Response, Toolkit,
    View,
};
use crate::gpui::a11y;
use crate::gpui::compat;
use crate::gpui::compat::ScrollEvent;
use crate::gpui::convert::{
    color as to_color, cursor_style as to_cursor_style, modifiers as to_modifiers, pointer_button,
    to_point,
};
use crate::gpui::input;
use crate::gpui::painter::to_window_rect;
use crate::gpui::shaper::{GpuiShaper, PaintShaper};
use crate::gpui::toolkit::{GpuiClipboard, GpuiPlatform, GpuiSurface, PlanSurface};
use crate::view::a11y::{self as view_a11y, TextRunNode};
#[cfg(all(test, feature = "gpui"))]
use crate::view::accessible::A11ySnapshot;
use crate::view::clock::Clock;
use crate::view::editing::EditState;
use crate::view::extension::{
    BlockRenderer, CursorIcon, Dispatch, Frame, InputOwner, PointerInput, PointerKind,
};
use crate::view::fit::Sizing;
use crate::view::front_end::{Bound, FrontEnd};
use crate::view::ime;
use crate::view::layout::{BlockLayout, DocumentLayout, Rect};
use crate::view::paint;
#[cfg(feature = "reflow")]
use crate::view::reflow::ReflowFrame;
use crate::view::seam::PartKey;
use crate::view::shaper::Shaper;
use crate::view::theme::Theme;
use crate::view::typography::Typography;

use crate::view::frame::FrameStats;

/// Whether the carets of every [`EditorView`] in an app blink: an app-wide
/// setting, kept as a GPUI global. Without one each view's caret blinks at
/// its typography's interval
/// ([`CaretStyle::blink_interval`](crate::view::typography::CaretStyle::blink_interval)).
///
/// [`CaretBlink::Steady`] holds every caret steady and asks for no blink
/// frames ([`FrontEnd::set_caret_steady`]): a host's "don't blink the
/// caret" preference, or a headless capture or test that must not depend
/// on where in the blink its frame lands. A view reads it when it renders,
/// so set it before the windows open (or notify the views after).
///
/// ```ignore
/// cx.set_global(proseframe::gpui::CaretBlink::Steady);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaretBlink {
    /// The caret blinks at the typography's interval.
    #[default]
    Blinks,
    /// The caret never blinks.
    Steady,
}

impl gpui::Global for CaretBlink {}

impl CaretBlink {
    /// The app's setting: [`CaretBlink::Blinks`] unless the host set one.
    pub fn of(cx: &App) -> CaretBlink {
        cx.try_global::<CaretBlink>().copied().unwrap_or_default()
    }
}

/// What an [`EditorView`] tells the entities subscribed to it
/// (`cx.subscribe(&editor_view, |this, view, event, cx| ..)`).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum EditorEvent {
    /// The document changed: TipTap's `onUpdate`, for an autosave, an
    /// "unsaved" mark or a word count. Emitted once per transaction that
    /// changed the document (a command, a keystroke, typed or pasted
    /// text, an undo, each step of an input method's composition, a
    /// change an extension made), never for a selection that only moved,
    /// focus, scrolling or styling
    /// ([`crate::extension::layout::DocumentLayout::document_changes`]).
    ///
    /// A change from the user's input is announced as the event is
    /// handled; what the host changed through the view
    /// ([`EditorView::execute`]) when the view next renders, which the
    /// `cx.notify()` that follows such a change asks for.
    ///
    /// On a view over a shared [`crate::Document`] ([`EditorView::new`]) it
    /// says that this view's text changed: a change made anywhere is
    /// announced when the view next renders, which it asks for itself, and
    /// each mounted view of the document announces it. Work that belongs to
    /// the document (saving it, keeping an index) observes the document
    /// ([`crate::Document::observe`]), which tells it once.
    Changed,
    /// The user's input met an engine or store error: a keystroke, typed
    /// or pasted text, an input method's step, a pointer gesture or an
    /// assistive technology's action whose edit failed. The event was
    /// handled and the view shows the document as the failure left it;
    /// this is so the host can log it, tell the user or recover. A
    /// command the engine refuses is not a failure and is not announced,
    /// as in ProseMirror. Announced as the event is handled, after any
    /// [`EditorEvent::Changed`] it also caused.
    Failed(Rc<crate::model::ModelError>),
    /// The view's height changed, while it fits its content
    /// ([`FrontEnd::set_sizing`]): the new height, padding included, so
    /// a host that places what is around the view itself (the rows under
    /// a note box) can move it. Once per change, after the frame drawn at
    /// that height, and once for the first frame
    /// ([`FrontEnd::take_height_change`]). A host whose GPUI layout holds
    /// the view needs none of this: the view's element already asks for
    /// that height in the same frame.
    ///
    /// Its own event rather than part of [`EditorEvent::Changed`]: most
    /// document changes leave the height alone, and a new width, a new
    /// typography or an empty hint change it without changing the
    /// document.
    ///
    /// While a motion of hiding and showing runs (the `reflow` feature,
    /// [`ViewStyleMut::set_reflow`](crate::gpui::ViewStyleMut::set_reflow)), the view is drawn at a
    /// new height every frame and this is announced for each; `SettledHeightChanged` says where it
    /// ends.
    HeightChanged(Pixels),
    /// The height the view comes to rest at changed, while it fits its
    /// content and the motion of hiding and showing is on
    /// ([`ViewStyleMut::set_reflow`](crate::gpui::ViewStyleMut::set_reflow), [`FrontEnd::take_settled_height_change`]):
    /// when a motion starts, the height it ends at, announced once beside
    /// the [`EditorEvent::HeightChanged`] of every frame it draws on the
    /// way; and a height that changes without a motion (an edit that adds
    /// a line), once with its [`EditorEvent::HeightChanged`]. A host that
    /// wants to know at once where a note box ends up listens to this; one
    /// that follows the box frame by frame listens to the other. Never
    /// announced with the motion off.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    SettledHeightChanged(Pixels),
    /// What the host's scroller should bring into view, while the view
    /// fits its content and so does not scroll the caret into view itself
    /// (below its maximum height): the caret after an edit or a move, or
    /// a range an extension revealed, grown by the reveal margin, in the
    /// **view's** coordinates, its top-left corner at `(0, 0)`
    /// ([`crate::extension::frame::Prepared::host_reveal`]). Announced after the
    /// frame that revealed it; [`EditorView::bounds`] is where the view is
    /// in the window.
    Reveal(Bounds<Pixels>),
    /// The view had the keyboard and an element hosted in one of its
    /// nodes took it ([`crate::gpui::GpuiNodeView`]: a field nested in a
    /// card, a menu): the view's focus handle is no longer focused, one of
    /// its descendants is. The selection is kept and drawn as a blurred
    /// view draws it; a host that wants Escape or a press outside to hand
    /// the keyboard back listens here and focuses the view again.
    FocusLeft,
    /// An element hosted in one of the view's nodes had the keyboard, taken
    /// from the view ([`EditorEvent::FocusLeft`]), and the view has it
    /// again.
    FocusReturned,
    /// The view shows a field ([`crate::document::Field`]) and the user
    /// asked it to undo: the undo is the outer document's to run, and was
    /// not run here. The key was handled and went no further; the host
    /// runs [`crate::engine::Command::Undo`] on the outer document.
    ForwardUndo,
    /// [`EditorEvent::ForwardUndo`], for redo.
    ForwardRedo,
    /// A drag asks the host's scroller to scroll by `dy` pixels (positive
    /// down), while the view fits its content and cannot scroll itself, as
    /// it can only at its maximum height
    /// ([`FrontEnd::set_sizing`](crate::adapter::front_end::FrontEnd::set_sizing)):
    /// a selection dragged past the view's visible edge, or a
    /// [`crate::extension::Gesture`] that scrolls. Announced each frame,
    /// already timed and eased ([`crate::view::autoscroll`]), so the host
    /// scrolls by all of it at once.
    AutoscrollRequested {
        /// How far, positive down.
        dy: Pixels,
    },
}

/// Two `Changed` are equal, two `Failed` that carry the same error, and
/// two `HeightChanged` or two `Reveal` that carry the same value.
impl PartialEq for EditorEvent {
    fn eq(&self, other: &EditorEvent) -> bool {
        match (self, other) {
            (EditorEvent::Changed, EditorEvent::Changed) => true,
            (EditorEvent::Failed(a), EditorEvent::Failed(b)) => Rc::ptr_eq(a, b),
            (EditorEvent::HeightChanged(a), EditorEvent::HeightChanged(b)) => a == b,
            #[cfg(feature = "reflow")]
            (EditorEvent::SettledHeightChanged(a), EditorEvent::SettledHeightChanged(b)) => a == b,
            (EditorEvent::Reveal(a), EditorEvent::Reveal(b)) => a == b,
            (EditorEvent::FocusLeft, EditorEvent::FocusLeft)
            | (EditorEvent::FocusReturned, EditorEvent::FocusReturned)
            | (EditorEvent::ForwardUndo, EditorEvent::ForwardUndo)
            | (EditorEvent::ForwardRedo, EditorEvent::ForwardRedo) => true,
            (
                EditorEvent::AutoscrollRequested { dy: a },
                EditorEvent::AutoscrollRequested { dy: b },
            ) => a == b,
            _ => false,
        }
    }
}

impl EventEmitter<EditorEvent> for EditorView {}

/// The editor view.
///
/// Everything a view carries between events that is not GPUI's is the
/// [`FrontEnd`] it dereferences to, as every front end over
/// [`crate::view`] does: `view.editable`, `view.input`, `view.theme`,
/// `view.extensions`, `view.extension::<E>()`, `view.accepts_input()`.
/// Handing input to the extensions runs a hand-over
/// ([`ViewStyleMut::set_input_owner`](crate::gpui::ViewStyleMut::set_input_owner)), so that one is a method here.
///
/// A view made with [`EditorView::new`] shows a shared
/// [`crate::Document`]: any number of views of one document, in one window
/// or several, share its selection, its Undo and its composition, and the
/// focused one takes the keys and the input method. A change made anywhere
/// (another view, a toolbar, code holding the document) repaints every view
/// of it on its own, after the call that made it returns: the host never
/// notifies a view for an edit. The view borrows the document for each event
/// and each frame ([`crate::document::mount::Mount`]); asked for a frame or for geometry from
/// inside a call on its document (an edit's closure, a command an extension
/// runs), it panics.
///
/// [`EditorEvent::Changed`] says that this view's text changed, so with two
/// views mounted one edit is announced by each. Work that belongs to the
/// document, such as saving it, observes the document
/// ([`crate::Document::observe`]) instead, which is told once.
#[derive(Debug)]
pub struct EditorView {
    view: View,
    themes: (Theme, Theme),
    theme_override: Option<Theme>,
    collect_a11y_stats: bool,
    a11y_label: String,
    last_exposed: Vec<(usize, (f32, f32), Rc<BlockLayout>)>,

    focus_handle: OnceCell<FocusHandle>,
    tab_stop: bool,
    interactive: bool,
    blink_task: Option<Task<()>>,
    cursor: CursorIcon,
    #[cfg_attr(not(feature = "gpui"), allow(dead_code))]
    a11y_frame: Rc<RefCell<Option<Accessible>>>,
    #[cfg(feature = "gpui")]
    a11y_nodes: Rc<RefCell<Vec<(gpui::accesskit::NodeId, u64)>>>,
    #[cfg_attr(not(feature = "gpui"), allow(dead_code))]
    pub(super) a11y_hosted: Rc<RefCell<Vec<(usize, usize)>>>,
    a11y_active: bool,

    page_colors: Option<(Rgba, Rgba)>,
    reduced_motion_override: Option<bool>,
    platform_reduced_motion: bool,
    bounds: Option<Bounds<Pixels>>,
    marked_start: Option<usize>,
    inherit_fonts: bool,
    host_reveal: Option<Rect>,
    host_scroll: Option<f32>,

    pub(super) hosting: super::node::Hosting,
    pub(super) last_nodes: Vec<crate::view::node::ExposedNode>,
    pub(super) last_hosted: usize,

    replay_on: bool,
    replay: super::replay::Replay,

    shown: u64,
    wakes: u64,
}

const BUSY: &str = "an EditorView was drawn or asked for geometry from inside a call on its \
     document; code running inside a call reaches the document through that call";

fn free<R>(answer: Result<R, crate::document::Error>) -> R {
    answer.unwrap_or_else(|_| panic!("{BUSY}"))
}

impl EditorView {
    /// A view over an editor, set in the fonts of the GPUI element it is
    /// placed in.
    ///
    /// The text family is the one the enclosing element's text style
    /// names (`window.text_style()`: GPUI's default is the platform's UI
    /// font, and a `div().font_family(..)` around the view changes it,
    /// as it would for any text inside), read every frame; code is set in
    /// the platform's monospace ([`fonts::PLATFORM_MONO_FAMILY`]). Sizes,
    /// spacing and everything else are [`Typography::default`]'s. Nothing
    /// is loaded first: the GPUI front end uses none of the font files the
    /// crate ships (those are the egui front end's).
    ///
    /// For other sizes, or families named outright, call
    /// [`ViewStyleMut::set_typography`](crate::gpui::ViewStyleMut::set_typography).
    ///
    /// The view subscribes to the document here and repaints itself for
    /// every change to it, wherever it was made; dropping the view ends the
    /// subscription. Its clock is the document's session clock
    /// ([`crate::document::Session::clock`]), which also stamps every change
    /// made through it.
    ///
    /// ```ignore
    /// let view = cx.new(|cx| EditorView::new(doc.clone(), cx));
    /// ```
    ///
    /// # Panics
    ///
    /// When made from inside a call on the document (an edit's closure).
    ///
    /// [`fonts::PLATFORM_MONO_FAMILY`]: crate::gpui::fonts::PLATFORM_MONO_FAMILY
    pub fn new<B: Backend>(doc: crate::Document<B>, cx: &mut Context<EditorView>) -> EditorView {
        let weak = cx.weak_entity();
        let app = cx.to_async();
        let executor = cx.foreground_executor().clone();
        let pending = Rc::new(std::cell::Cell::new(false));
        let wake = move || {
            if pending.replace(true) {
                return;
            }
            let (weak, mut app, pending) = (weak.clone(), app.clone(), pending.clone());
            executor
                .spawn(async move {
                    pending.set(false);
                    let _ = weak.update(&mut app, |view, cx| view.wake(cx));
                })
                .detach();
        };
        let view = View::new(&doc, Typography::default(), wake);
        let mut view = EditorView::assemble(view);
        view.inherit_fonts = true;
        view.shown = view.generation();
        view
    }

    fn assemble(view: View) -> EditorView {
        let mut view = view;
        view.front_end_mut().frame_state_mut().set_overscan(400.0);
        EditorView {
            view,
            themes: (Theme::light(), Theme::dark()),
            theme_override: None,
            collect_a11y_stats: false,
            a11y_label: "Document".to_owned(),
            last_exposed: Vec::new(),
            focus_handle: OnceCell::new(),
            tab_stop: false,
            interactive: true,
            blink_task: None,
            cursor: CursorIcon::IBeam,
            a11y_frame: Rc::new(RefCell::new(None)),
            #[cfg(feature = "gpui")]
            a11y_nodes: Rc::new(RefCell::new(Vec::new())),
            a11y_hosted: Rc::new(RefCell::new(Vec::new())),
            a11y_active: false,
            page_colors: None,
            reduced_motion_override: None,
            platform_reduced_motion: false,
            bounds: None,
            marked_start: None,
            inherit_fonts: false,
            host_reveal: None,
            host_scroll: None,
            hosting: super::node::Hosting::default(),
            last_nodes: Vec::new(),
            last_hosted: 0,
            replay_on: false,
            replay: super::replay::Replay::default(),
            shown: 0,
            wakes: 0,
        }
    }

    fn generation(&self) -> u64 {
        self.view
            .source
            .mount()
            .map_or(0, |mount| mount.generation())
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if self.unshown() {
            self.redraw(cx);
        }
    }

    fn unshown(&self) -> bool {
        self.view.source.mount().is_some() && self.shown < self.generation()
    }

    fn redraw(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation();
        if self.view.source.mount().is_some() && self.shown < generation {
            self.shown = generation;
            self.wakes += 1;
        }
        cx.notify();
    }

    /// How many frames the view asked for because its document changed,
    /// over its life: one per change, or per burst of changes made before
    /// the view could ask, whoever made them.
    #[doc(hidden)]
    pub fn document_wakes(&self) -> u64 {
        self.wakes
    }

    /// Whether the view takes its families from the element it is placed
    /// in ([`EditorView::new`]) rather than from its typography
    /// ([`ViewStyleMut::set_typography`](crate::gpui::ViewStyleMut::set_typography)).
    #[cfg(feature = "internals")]
    pub fn inherits_fonts(&self) -> bool {
        self.inherit_fonts
    }

    pub(crate) fn set_typography(&mut self, typography: Typography) {
        self.inherit_fonts = false;
        self.view.layout_mut().set_typography(typography);
    }

    fn inherited_typography(&self, window: &Window) -> Option<Typography> {
        if !self.inherit_fonts {
            return None;
        }
        let family = window.text_style().font_family;
        let current = self.view.typography();
        let mono = crate::gpui::fonts::PLATFORM_MONO_FAMILY;
        if current.family == family.as_ref()
            && current.bold_family.is_none()
            && current.mono_family == mono
        {
            return None;
        }
        Some(Typography {
            family: family.to_string(),
            bold_family: None,
            mono_family: mono.to_owned(),
            ..current.clone()
        })
    }

    pub(crate) fn set_clock(&mut self, clock: impl Clock + 'static) {
        self.view.front_end_mut().set_clock(clock);
    }

    pub(crate) fn set_autoscroll_easing<E>(&mut self, start: impl Fn() -> E + 'static)
    where
        E: FnMut(crate::view::autoscroll::AutoscrollStep) -> f32 + 'static,
    {
        self.view.front_end_mut().set_autoscroll_easing(start);
    }

    /// The label assistive technology announces for the document node.
    pub fn set_a11y_label(&mut self, label: impl Into<String>) {
        self.a11y_label = label.into();
    }

    pub(crate) fn set_tab_stop(&mut self, tab_stop: bool) {
        self.tab_stop = tab_stop;
    }

    pub(crate) fn set_interactive(&mut self, on: bool) {
        self.interactive = on;
    }

    pub(crate) fn set_empty_hint(&mut self, hint: Option<String>) {
        self.view.layout_mut().set_empty_hint(hint);
    }

    pub(crate) fn set_input_owner(&mut self, input: InputOwner) {
        self.bound(|bound| bound.set_input_owner(input));
    }

    pub(crate) fn cursor_style(&self) -> CursorStyle {
        to_cursor_style(self.view.front_end().cursor())
    }

    pub(crate) fn set_page_colors(&mut self, colors: Option<(Rgba, Rgba)>) {
        self.page_colors = colors;
    }

    pub(crate) fn page_colors(&self) -> Option<(Rgba, Rgba)> {
        self.page_colors
    }

    pub(crate) fn set_reduced_motion(&mut self, reduced: Option<bool>) {
        self.reduced_motion_override = reduced;
        let reduced = self.reduced_motion();
        self.view.front_end_mut().set_reduced_motion(reduced);
    }

    pub(crate) fn reduced_motion(&self) -> bool {
        self.reduced_motion_override
            .unwrap_or(self.platform_reduced_motion)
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
    /// ([`Bound::replay_reflow`]). Answers whether it did; the host
    /// redraws.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn replay_reflow(&mut self) -> bool {
        self.bound(|bound| bound.replay_reflow())
    }

    fn bound<R>(&mut self, f: impl FnOnce(&mut Bound<'_>) -> R) -> R {
        self.view.with_bound(f)
    }

    fn query<R>(&mut self, f: impl FnOnce(&Editor, &mut DocumentLayout) -> R) -> R {
        self.view.with_bound(|bound| f(bound.editor, bound.layout))
    }

    pub(crate) fn read_engine<R>(&self, f: impl FnOnce(&Editor) -> R) -> R {
        free(self.view.source.read(f))
    }

    #[cfg(feature = "internals")]
    pub(crate) fn with_engine<R>(&mut self, f: impl FnOnce(&mut Editor) -> R) -> R {
        self.bound(|bound| {
            let out = f(bound.editor);
            bound.layout.sync(bound.editor.document());
            out
        })
    }

    crate::model::pub_for_testing! {
        #[cfg_attr(not(feature = "testing"), allow(dead_code, reason = "a headless twin for tests"))]
        fn pointer_event(&mut self, input: PointerInput, shaper: &dyn Shaper) -> Dispatch {
            let posture = self.view.front_end().posture();
            self.bound(|bound| {
                let (control, parts, session) = bound.split(shaper);
                control.pointer_event(input, parts, session, posture)
            })
        }

        #[cfg_attr(not(feature = "testing"), allow(dead_code, reason = "a headless twin for tests"))]
        fn dispatch_key(&mut self, key: &Keystroke, shaper: &dyn Shaper) -> Dispatch {
            let posture = self.view.front_end().posture();
            self.bound(|bound| {
                let (control, parts, session) = bound.split(shaper);
                control.dispatch_key(key, parts, session, posture)
            })
        }
    }

    crate::model::pub_for_internals! {
        #[cfg_attr(not(feature = "internals"), allow(dead_code, reason = "a reach-in for tests"))]
        fn edit_state(&self) -> &EditState {
            self.view.front_end().edit_state()
        }
    }

    #[cfg_attr(
        not(feature = "internals"),
        allow(dead_code, reason = "a reach-in for tests")
    )]
    pub(crate) fn insert_from_input(
        &mut self,
        range_utf16: Option<StdRange<usize>>,
        text: &str,
    ) -> bool {
        self.view
            .source
            .bind(&mut self.view.core, &mut self.view.layout, |bound| {
                bound.insert_from_input(range_utf16, text)
            })
            .unwrap_or_default()
    }

    fn shaper<'a>(&self, window: &'a Window) -> GpuiShaper<'a> {
        GpuiShaper {
            window,
            typography: self.view.typography().clone(),
        }
    }

    fn door<R>(
        &mut self,
        window: &Window,
        cx: &mut App,
        f: impl FnOnce(&mut View, &mut Toolkit<'_>) -> R,
    ) -> (R, GpuiPlatform) {
        let shaper = self.shaper(window);
        let mut platform = GpuiPlatform::default();
        let mut clipboard = GpuiClipboard { app: cx };
        let mut kit = Toolkit {
            shaper: &shaper,
            clipboard: &mut clipboard,
            platform: &mut platform,
        };
        let out = f(&mut self.view, &mut kit);
        (out, platform)
    }

    /// Deliver an input event ([`Event`]) as the window's own handlers do,
    /// its effects applied: the view takes focus, changes the cursor, asks
    /// for frames and announces its [`EditorEvent`]s as for the platform's
    /// event. What a story or a test drives the view with in a window that
    /// gets no real input (a click, a drag, a key, typed text).
    pub fn deliver(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.is_focused(window);
        if self.view.front_end().is_focused() != focused {
            self.view.front_end_mut().set_focused(focused);
        }
        let (response, platform) = self.door(window, cx, |view, kit| view.event(event, kit));
        self.apply(response, platform, window, cx);
    }

    fn wheel(&mut self, dy: f32, window: &mut Window, cx: &mut Context<Self>) {
        let (response, platform) =
            self.door(window, cx, |view, kit| view.event(Event::Wheel { dy }, kit));
        let response = Response {
            consumed: false,
            ..response
        };
        self.apply(response, platform, window, cx);
    }

    fn deliver_ime(&mut self, event: ImeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (response, platform) = self.door(window, cx, |view, kit| view.ime(event, kit));
        self.apply(response, platform, window, cx);
    }

    fn ask(&mut self, query: ImeQuery, window: &Window, cx: &mut Context<Self>) -> ImeAnswer {
        self.door(window, cx, |view, kit| view.ime_query(query, kit))
            .0
    }

    fn apply(
        &mut self,
        response: Response,
        platform: GpuiPlatform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let consumed = response.consumed;
        self.announce(response, cx);
        if platform.focus {
            let handle = self.focus_handle(cx);
            compat::focus(window, &handle, cx);
        }
        if let Some(cursor) = platform.cursor {
            self.cursor = cursor;
        }
        if let Some(wait) = platform.wait {
            self.blink_after(wait, cx);
        }
        if consumed {
            cx.stop_propagation();
        }
        if platform.frame || self.unshown() {
            self.redraw(cx);
        }
    }

    fn announce(&mut self, response: Response, cx: &mut Context<Self>) {
        for _ in 0..response.changed {
            cx.emit(EditorEvent::Changed);
        }
        for failure in response.failed {
            cx.emit(EditorEvent::Failed(Rc::new(failure)));
        }
        for command in response.forwarded {
            match command {
                Command::Undo => cx.emit(EditorEvent::ForwardUndo),
                Command::Redo => cx.emit(EditorEvent::ForwardRedo),
                _ => {}
            }
        }
        #[cfg(feature = "reflow")]
        if let Some(height) = self.view.front_end_mut().take_settled_height_change() {
            cx.emit(EditorEvent::SettledHeightChanged(px(height)));
        }
        if let Some(height) = response.height {
            cx.emit(EditorEvent::HeightChanged(px(height)));
        }
        if let Some(rect) = self.host_reveal.take() {
            cx.emit(EditorEvent::Reveal(to_window_rect(rect, (0.0, 0.0))));
        }
        if let Some(dy) = self.host_scroll.take() {
            cx.emit(EditorEvent::AutoscrollRequested { dy: px(dy) });
        }
    }

    fn blink_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.blink_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
    }

    /// Run a command at this view, as a toolbar button does: the layout
    /// takes in only the blocks it changed, and the caret is revealed and
    /// the blink restarts as after a keystroke. Every view of the
    /// document repaints on its own.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]); a refused command is
    /// `Ok(Outcome::Rejected(..))`.
    pub fn execute(&mut self, command: Command) -> crate::model::Result<Outcome> {
        self.bound(|bound| bound.parts().execute(command))
    }

    pub(crate) fn layout(&self) -> &DocumentLayout {
        &self.view.layout
    }

    pub(crate) fn layout_mut(&mut self) -> &mut DocumentLayout {
        self.view.layout_mut()
    }

    pub(super) fn core(&self) -> &FrontEnd {
        self.view.front_end()
    }

    pub(super) fn core_mut(&mut self) -> &mut FrontEnd {
        self.view.front_end_mut()
    }

    pub(crate) fn recolor_changed(&mut self, name: &str) -> usize {
        self.query(|editor, layout| layout.recolor_changed(name, editor.document()))
    }

    /// The height the view takes at `width` fitted to its content, with
    /// the given shaper, drawing nothing ([`Bound::measure`]; headless use
    /// and tests, the element measures with the window's shaper when GPUI
    /// asks for its size). Kept between the bounds of
    /// [`FrontEnd::sizing`]; unbounded while the view fills its host.
    #[cfg(feature = "internals")]
    pub fn measure_with(&mut self, width: f32, shaper: &dyn Shaper) -> crate::view::fit::Fitted {
        self.bound(|bound| bound.measure(shaper, width))
    }

    /// Lay out every block with the given shaper (headless use and tests;
    /// the element does this with the window's shaper).
    #[cfg(feature = "internals")]
    pub fn layout_all_with(&mut self, shaper: &dyn crate::view::shaper::Shaper) -> usize {
        self.query(|editor, layout| layout.layout_all(editor.document(), shaper))
    }

    /// Lay out the blocks in a document-space viewport with the given shaper.
    #[cfg(feature = "internals")]
    pub fn layout_visible_with(
        &mut self,
        viewport: StdRange<f32>,
        overscan: f32,
        shaper: &dyn crate::view::shaper::Shaper,
    ) -> crate::view::layout::LayoutPass {
        self.query(|editor, layout| {
            layout.layout_visible(editor.document(), viewport, overscan, shaper)
        })
    }

    pub(crate) fn glyph_rects_for_range_with(
        &mut self,
        range: Range,
        shaper: &dyn Shaper,
    ) -> Vec<crate::view::layout::GlyphRect> {
        self.query(|editor, layout| layout.glyph_rects_for_range(editor.document(), range, shaper))
    }

    pub(crate) fn rows_for_range_with(
        &mut self,
        range: Range,
        shaper: &dyn Shaper,
    ) -> Vec<crate::view::layout::RowRef> {
        self.query(|editor, layout| layout.rows_for_range(editor.document(), range, shaper))
    }

    pub(crate) fn boundary_at(
        &mut self,
        x: f32,
        y: f32,
    ) -> Option<crate::view::layout::BoundaryLine> {
        self.query(|editor, layout| layout.boundary_at(editor.document(), x, y))
    }

    /// A block's geometry, with the given shaper.
    #[cfg(feature = "internals")]
    pub fn block_geometry_with(
        &mut self,
        index: usize,
        shaper: &dyn Shaper,
    ) -> Option<crate::view::layout::BlockGeometry> {
        self.query(|editor, layout| layout.block_geometry(editor.document(), index, shaper))
    }

    pub(crate) fn hit_test_with(
        &mut self,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> (usize, crate::view::layout::Affinity) {
        self.query(|editor, layout| layout.hit_test(editor.document(), x, y, shaper))
    }

    pub(crate) fn adjacent_row_with(
        &mut self,
        row: crate::view::layout::RowRef,
        up: bool,
        goal_x: f32,
        shaper: &dyn Shaper,
    ) -> Option<crate::view::layout::RowRef> {
        self.query(|editor, layout| layout.adjacent_row(editor.document(), row, up, goal_x, shaper))
    }

    pub(crate) fn row_range_with(
        &mut self,
        row: crate::view::layout::RowRef,
        shaper: &dyn Shaper,
    ) -> Range {
        self.query(|editor, layout| layout.row_range(editor.document(), row, shaper))
    }

    pub(crate) fn document_origin(&self) -> Option<Point<Pixels>> {
        self.view
            .front_end()
            .controller()
            .origin()
            .map(|(x, y)| gpui::point(px(x), px(y)))
    }

    pub(crate) fn set_block_renderer(
        &mut self,
        type_name: impl Into<String>,
        renderer: Rc<dyn BlockRenderer>,
    ) -> Option<Rc<dyn BlockRenderer>> {
        self.view
            .layout_mut()
            .set_block_renderer(type_name, renderer)
    }

    pub(crate) fn set_theme_override(&mut self, theme: Option<Theme>) {
        self.theme_override = theme;
    }

    pub(crate) fn set_themes(&mut self, light: Theme, dark: Theme) {
        self.themes = (light, dark);
    }

    pub(crate) fn effective_theme(&self, appearance: WindowAppearance) -> Theme {
        let (light, dark) = self.themes;
        let mut theme =
            self.theme_override
                .unwrap_or(match crate::gpui::convert::appearance(appearance) {
                    crate::view::theme::Appearance::Light => light,
                    crate::view::theme::Appearance::Dark => dark,
                });
        if let Some((light, dark)) = self.page_colors {
            theme.background = if theme.dark {
                to_color(dark)
            } else {
                to_color(light)
            };
        }
        theme
    }

    pub(crate) fn set_replay_unchanged(&mut self, on: bool) {
        if self.replay_on != on {
            self.replay_on = on;
            self.view.seam.replay.on = on;
            self.view.seam.replay.forget = true;
        }
    }

    /// Whether unchanged parts are drawn again
    /// ([`ViewStyleMut::set_replay_unchanged`](crate::gpui::ViewStyleMut::set_replay_unchanged)).
    #[cfg(feature = "internals")]
    pub fn replays_unchanged(&self) -> bool {
        self.replay_on
    }

    pub(crate) fn forget_replays(&mut self) {
        self.view.seam.replay.forget = true;
    }

    /// The parts of the last frame's paint and whether each was painted
    /// afresh rather than drawn again from the frame before
    /// ([`ViewStyleMut::set_replay_unchanged`](crate::gpui::ViewStyleMut::set_replay_unchanged)). Empty when the last frame
    /// was painted whole (replay off, or text moving).
    #[cfg(feature = "testing")]
    pub fn painted_parts(&self) -> &[(paint::Part, bool)] {
        &self.replay.painted
    }

    /// What every frame's paint did since the view was made: frames painted
    /// whole, and part by part how many of each part were painted afresh
    /// and how many drawn again ([`ViewStyleMut::set_replay_unchanged`](crate::gpui::ViewStyleMut::set_replay_unchanged)). A
    /// frame a cached ancestor drew again whole is not counted.
    #[cfg(feature = "testing")]
    pub fn replay_totals(&self) -> &super::ReplayTotals {
        &self.replay.totals
    }

    pub(crate) fn set_overscan(&mut self, overscan: f32) {
        self.view
            .front_end_mut()
            .frame_state_mut()
            .set_overscan(overscan);
    }

    /// Current scroll offset (document-space y at the top of the viewport,
    /// with the top padding folded in: 0 shows the top of the page).
    pub fn scroll_y(&self) -> f32 {
        self.view.front_end().frame_state().scroll_y()
    }

    pub(crate) fn max_scroll(&self) -> f32 {
        self.view.front_end().frame_state().max_scroll()
    }

    /// Scroll by `dy` pixels (positive scrolls down), clamped.
    pub fn scroll_by(&mut self, dy: f32) {
        self.view.front_end_mut().frame_state_mut().scroll_by(dy);
    }

    /// Set the scroll offset, clamped to the last known range.
    pub fn set_scroll_y(&mut self, y: f32) {
        self.view.front_end_mut().frame_state_mut().set_scroll_y(y);
    }

    /// The element's bounds in window coordinates as of the last frame:
    /// where a host's scroller finds the view, to bring an
    /// [`EditorEvent::Reveal`] rectangle (in the view's coordinates) into
    /// view. `None` before the first frame.
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds
    }

    pub(crate) fn viewport_height(&self) -> Option<f32> {
        self.view
            .front_end()
            .frame_state()
            .viewport()
            .map(|v| v.height)
    }

    /// Timing of the last frame.
    #[doc(hidden)]
    pub fn frame_stats(&self) -> FrameStats {
        self.view.front_end().frame_state().stats()
    }

    /// Time the first frame spent laying out the visible region.
    #[doc(hidden)]
    pub fn first_layout_time(&self) -> Option<Duration> {
        self.view.front_end().frame_state().first_layout_time()
    }

    /// Ask the next frame to lay out the entire document from scratch
    /// (every block is invalidated first) and time it.
    #[doc(hidden)]
    pub fn request_layout_all(&mut self) {
        self.view
            .front_end_mut()
            .frame_state_mut()
            .request_layout_all();
    }

    /// The result of the last [`EditorView::request_layout_all`]: time
    /// and blocks laid out.
    #[doc(hidden)]
    pub fn layout_all_result(&self) -> Option<(Duration, usize)> {
        self.view.front_end().frame_state().layout_all_result()
    }

    /// Count accessibility runs every frame (costs a little; off by default).
    #[doc(hidden)]
    pub fn set_collect_a11y_stats(&mut self, on: bool) {
        self.collect_a11y_stats = on;
    }

    /// The accessibility runs of the blocks the last frame laid out, with
    /// their geometry: the runs of every other block, which a screen
    /// reader also gets, are not among them.
    #[doc(hidden)]
    pub fn exposed_text_runs(&self) -> Vec<TextRunNode> {
        view_a11y::text_runs(&self.last_exposed)
    }

    #[cfg(all(test, feature = "gpui"))]
    pub(crate) fn exposed_accessible(&mut self) -> Accessible {
        let blocks = self.last_exposed.clone();
        let snapshot: A11ySnapshot = self.bound(|bound| bound.a11y_snapshot(&blocks, (0.0, 0.0)));
        Accessible {
            snapshot,
            node: self.view.front_end().a11y_node(),
            placeholder: None,
        }
    }

    fn to_document(&self, p: Point<Pixels>) -> Option<(f32, f32)> {
        self.view
            .front_end()
            .controller()
            .to_document((f32::from(p.x), f32::from(p.y)))
    }

    pub(super) fn to_window(&self, r: Rect) -> Option<Bounds<Pixels>> {
        let origin = self.view.front_end().controller().origin()?;
        Some(to_window_rect(r, origin))
    }

    pub(crate) fn gap_cursor_frame(&mut self) -> Option<Bounds<Pixels>> {
        if !self.view.front_end().accepts_input() {
            return None;
        }
        let rect =
            self.bound(|bound| bound.core.edit.gap_cursor_rect(bound.editor, bound.layout))?;
        self.to_window(rect)
    }

    /// The place a window point hits: in the paragraph under it, at the
    /// nearest caret stop. `None` before the first frame.
    pub fn place_for_point(&mut self, p: Point<Pixels>, window: &Window) -> Option<Place> {
        let pos = self.flat_position_for_point(p, window)?;
        Some(self.read_engine(|editor| editor.document().place_at_position(pos)))
    }

    /// The caret rectangle at `place`, in window coordinates. `None` for a
    /// place whose paragraph changed or went, and before the first frame.
    pub fn bounds_for_place(&mut self, place: &Place, window: &Window) -> Option<Bounds<Pixels>> {
        let pos = self
            .read_engine(|editor| editor.document().place_position(place))
            .ok()?;
        self.flat_bounds(pos, window)
    }

    /// The selection rectangles of `range`, in window coordinates. None
    /// for a range whose ends' paragraphs changed or went.
    pub fn rects_for(&mut self, range: &TextRange, window: &Window) -> Vec<Bounds<Pixels>> {
        match self.read_engine(|editor| editor.document().range_positions(range)) {
            Ok(range) => self.flat_rects(range, window),
            Err(_) => Vec::new(),
        }
    }

    /// Ask the next frame to scroll `range` into view.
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

    /// Show the caret where it is: drawn solid for one blink interval, and
    /// scrolled into view by the next frame, as after the reader's own
    /// edit. For a host whose edit through the document
    /// ([`crate::Document::edit`]) moved the caret on the reader's behalf.
    /// Call `cx.notify()` after it.
    pub fn reveal_caret(&mut self) {
        let core = self.view.front_end_mut();
        let now = core.clock().now_ms();
        core.blink_mut().note_activity(now);
        core.reveal_caret();
    }

    fn flat_position_for_point(&mut self, p: Point<Pixels>, window: &Window) -> Option<usize> {
        let (x, y) = self.to_document(p)?;
        let shaper = self.shaper(window);
        Some(
            self.query(|editor, layout| {
                layout.position_for_point(editor.document(), x, y, &shaper)
            }),
        )
    }

    fn flat_bounds(&mut self, pos: usize, window: &Window) -> Option<Bounds<Pixels>> {
        let shaper = self.shaper(window);
        let r = self
            .query(|editor, layout| layout.bounds_for_position(editor.document(), pos, &shaper));
        self.to_window(r)
    }

    fn flat_rects(&mut self, range: Range, window: &Window) -> Vec<Bounds<Pixels>> {
        let shaper = self.shaper(window);
        let rects =
            self.query(|editor, layout| layout.rects_for_range(editor.document(), range, &shaper));
        rects
            .into_iter()
            .filter_map(|r| self.to_window(r))
            .collect()
    }

    pub(crate) fn laid_out_bounds_for_range(
        &mut self,
        range: Range,
        window: &Window,
    ) -> Option<Bounds<Pixels>> {
        let shaper = self.shaper(window);
        let mut rects = self.query(|editor, layout| {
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

    fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle
            .get()
            .is_some_and(|h| h.is_focused(window))
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_focused(window) {
            return;
        }
        let Some(key) = input::to_engine_keystroke(&event.keystroke) else {
            return;
        };
        self.deliver(Event::Key(key), window, cx);
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.focus_handle(cx);
        compat::focus(window, &handle, cx);
        let pointer = Pointer {
            kind: PointerKind::Down,
            at: to_point(event.position),
            button: pointer_button(event.button),
            modifiers: to_modifiers(event.modifiers),
            inside: true,
            clicks: Some(event.click_count),
            ms: None,
        };
        self.deliver(Event::Pointer(pointer), window, cx);
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        inside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pointer = Pointer {
            kind: PointerKind::Move,
            at: to_point(event.position),
            button: event
                .pressed_button
                .filter(|_| event.dragging())
                .and_then(pointer_button),
            modifiers: to_modifiers(event.modifiers),
            inside,
            clicks: None,
            ms: None,
        };
        self.deliver(Event::Pointer(pointer), window, cx);
    }

    /// One autoscroll step, as the frame after one that asked for it runs
    /// it: for a test window, whose platform delivers no frame requests.
    #[doc(hidden)]
    pub fn autoscroll_now(&mut self, _window: &Window, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.bounds.is_some_and(|b| b.contains(&event.position));
        let pointer = Pointer {
            kind: PointerKind::Up,
            at: to_point(event.position),
            button: pointer_button(event.button),
            modifiers: to_modifiers(event.modifiers),
            inside,
            clicks: Some(event.click_count),
            ms: None,
        };
        self.deliver(Event::Pointer(pointer), window, cx);
    }

    #[cfg(feature = "gpui")]
    fn run_key(&self, node: gpui::accesskit::NodeId) -> Option<u64> {
        self.a11y_nodes
            .borrow()
            .iter()
            .find(|(id, _)| *id == node)
            .map(|(_, key)| *key)
    }

    #[cfg(feature = "gpui")]
    fn act(&mut self, action: A11yAction<'_>, cx: &mut Context<Self>) {
        let shaper = crate::view::MonoShaper { advance: 10.0 };
        let mut platform = GpuiPlatform::default();
        let mut clipboard = GpuiClipboard { app: cx };
        let mut kit = Toolkit {
            shaper: &shaper,
            clipboard: &mut clipboard,
            platform: &mut platform,
        };
        let response = self.view.accessibility_action(action, &mut kit);
        let changed = response.changed > 0;
        self.announce(response, cx);
        if platform.frame || changed || self.unshown() {
            self.redraw(cx);
        }
    }

    /// One AccessKit action aimed at the view's node: what its action
    /// listeners call, and what a test without a screen reader can call
    /// in their place. Answers whether the view took the action.
    ///
    /// A selection moves
    /// whatever the view is, and an edit (`ReplaceSelectedText`, or
    /// `SetValue`, which makes the value the whole text) is refused while
    /// the view does not accept input. A selection naming a run the last
    /// frame did not expose is not taken.
    #[cfg(feature = "gpui")]
    pub fn a11y_action(
        &mut self,
        action: gpui::accesskit::Action,
        data: Option<&gpui::accesskit::ActionData>,
        cx: &mut Context<Self>,
    ) -> bool {
        use gpui::accesskit::{Action, ActionData};
        match (action, data) {
            (Action::SetTextSelection, Some(ActionData::SetTextSelection(selection))) => {
                let (Some(anchor), Some(focus)) = (
                    self.run_key(selection.anchor.node),
                    self.run_key(selection.focus.node),
                ) else {
                    return false;
                };
                self.act(
                    A11yAction::SetSelection {
                        anchor: (anchor, selection.anchor.character_index),
                        focus: (focus, selection.focus.character_index),
                    },
                    cx,
                );
            }
            (Action::ReplaceSelectedText, Some(ActionData::Value(text))) => {
                self.act(A11yAction::ReplaceSelection(text), cx);
            }
            (Action::SetValue, Some(ActionData::Value(text))) => {
                self.act(A11yAction::SetValue(text), cx);
            }
            _ => return false,
        }
        true
    }

    /// AccessKit's `ScrollIntoView` aimed at one of the view's run nodes,
    /// which the Windows adapter sends for a text range's `ScrollIntoView`
    /// to the run the range starts or ends in
    /// ([`crate::view::accessible::A11yRequest::ScrollIntoView`]). Answers whether the node was a
    /// run of the last frame's.
    #[cfg(feature = "gpui")]
    pub fn a11y_scroll_into_view(
        &mut self,
        node: gpui::accesskit::NodeId,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(key) = self.run_key(node) else {
            return false;
        };
        self.act(A11yAction::ScrollIntoView(key), cx);
        true
    }

    fn take_window_settings(&mut self, window: &Window) -> Theme {
        if let Some(typography) = self.inherited_typography(window) {
            self.view.layout_mut().set_typography(typography);
        }
        self.view.front_end_mut().set_scale(window.scale_factor());
        self.effective_theme(window.appearance())
    }

    fn fitted_size(&mut self, width: Option<f32>, window: &Window, cx: &mut App) -> (f32, f32) {
        let width = width.unwrap_or_else(|| match self.bounds {
            Some(bounds) => f32::from(bounds.size.width),
            None => self.view.layout.width() + 2.0 * self.view.typography().padding,
        });
        let theme = self.take_window_settings(window);
        self.view.front_end_mut().set_theme(theme);
        let (fitted, _) = self.door(window, cx, |view, kit| view.measure(width, kit));
        (width, fitted.height)
    }

    /// The height the view takes at `width` fitted to its content, drawing
    /// nothing: shaped by the window's text system in the fonts, theme and
    /// scale the view's next frame takes from the window, kept between the
    /// bounds of [`FrontEnd::sizing`] (unbounded while the view fills its
    /// host). What a host asks to lay out around a note before it is on
    /// screen, or to size one it shows read-only; the element asks the
    /// same of GPUI's layout every frame.
    pub fn measure(&mut self, width: f32, window: &Window) -> crate::view::fit::Fitted {
        let theme = self.take_window_settings(window);
        self.view.front_end_mut().set_theme(theme);
        let shaper = self.shaper(window);
        self.bound(|bound| bound.measure(&shaper, width))
    }

    fn frame(
        &mut self,
        bounds: Bounds<Pixels>,
        visible: Bounds<Pixels>,
        window: &Window,
        cx: &mut App,
    ) -> Framing {
        let theme = self.take_window_settings(window);
        self.view.front_end_mut().set_theme(theme);
        self.bounds = Some(bounds);
        let mut area = Area::new(
            (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
            (f32::from(bounds.size.width), f32::from(bounds.size.height)),
        );
        area.scale = window.scale_factor();
        area.focused = Some(self.is_focused(window));
        area.window_focused = window.is_window_active();
        area.visible = Some((
            f32::from(visible.origin.y),
            f32::from(visible.origin.y + visible.size.height),
        ));
        area.accessible = self.a11y_active;
        let mut plan = PlanSurface::default();
        let (framed, platform) =
            self.door(window, cx, |view, kit| view.frame(area, kit, &mut plan));
        self.shown = self.generation();
        let origin = framed.origin;
        self.last_exposed = self
            .view
            .seam
            .painting
            .as_ref()
            .map_or_else(Vec::new, |painting| {
                painting
                    .blocks
                    .iter()
                    .map(|(i, (x, y), layout)| (*i, (origin.0 + x, origin.1 + y), layout.clone()))
                    .collect()
            });
        if self.collect_a11y_stats {
            let stats = view_a11y::stats(&view_a11y::text_runs(&self.last_exposed));
            self.view.front_end_mut().frame_state_mut().stats_mut().a11y = Some(stats);
        }
        if let Some(accessible) = &framed.accessible {
            *self.a11y_frame.borrow_mut() = Some(accessible.clone());
        }
        if framed.host_reveal.is_some() {
            self.host_reveal = framed.host_reveal;
        }
        if framed.host_scroll.is_some() {
            self.host_scroll = framed.host_scroll;
        }
        self.last_nodes.clone_from(&framed.nodes);
        Framing {
            framed,
            platform,
            parts: plan.parts,
        }
    }

    crate::model::pub_for_testing! {
        #[cfg_attr(not(feature = "testing"), allow(dead_code, reason = "a headless frame for tests"))]
        fn prepaint_with(
            &mut self,
            bounds: Bounds<Pixels>,
            theme: Theme,
            shaper: &dyn Shaper,
            focused: bool,
        ) -> Prepaint {
            self.view.front_end_mut().set_theme(theme);
            self.view.front_end_mut().set_focused(focused);
            self.bounds = Some(bounds);
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let at = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            #[cfg_attr(
                not(feature = "reflow"),
                expect(unused_mut, reason = "the motion takes its frame out")
            )]
            let (mut prepared, origin) = self.bound(|bound| {
                let prepared = bound.prepare(shaper, (width, height));
                let origin = bound.place(at, width, prepared.viewport);
                (prepared, origin)
            });
            self.shown = self.generation();
            #[cfg(feature = "reflow")]
            let reflow = prepared.reflow.take();
            if prepared.host_reveal.is_some() {
                self.host_reveal = prepared.host_reveal;
            }
            let to_window = |r: Rect| to_window_rect(r, origin);
            let blocks: Vec<(usize, (f32, f32), Rc<BlockLayout>)> = prepared
                .blocks
                .iter()
                .map(|(i, (x, y), layout)| (*i, (origin.0 + x, origin.1 + y), layout.clone()))
                .collect();
            self.last_exposed = blocks.clone();
            let paint::Decorations {
                selection,
                caret,
                selected_atoms,
                ..
            } = prepared.decorations;
            #[cfg(feature = "reflow")]
            let nodes = match &reflow {
                Some(motion) => motion.nodes.clone(),
                None => prepared.nodes,
            };
            #[cfg(not(feature = "reflow"))]
            let nodes = prepared.nodes;
            self.last_nodes.clone_from(&nodes);
            #[cfg(feature = "reflow")]
            let (selection, caret, selected_atoms) = if reflow.is_some() {
                (Vec::new(), None, Vec::new())
            } else {
                (selection, caret, selected_atoms)
            };
            Prepaint {
                steps: prepared.steps,
                blocks,
                theme,
                typography: self.view.typography().clone(),
                selection: selection.into_iter().map(to_window).collect(),
                selected_atoms,
                decorations: prepared.annotations,
                caret: caret.map(to_window),
                frame: prepared.frame,
                nodes,
                origin,
                #[cfg(feature = "reflow")]
                reflow,
            }
        }
    }

    /// One frame drawn headless into a list, in paint order: every
    /// rectangle, line, label and block of text the view, its extensions
    /// and its node and inline views draw, with the clips around them
    /// ([`crate::view::Drawn`]). It is drawn as a still
    /// ([`crate::adapter::front_end::Area::still`]) in `theme`, laid out
    /// by `shaper`, focused or not: the column's top-left at
    /// `bounds.origin`, unscrolled, with no background and the caret shown
    /// whatever its blink. For a test that reads what a frame paints
    /// without a window to paint into; the window's own frames are not
    /// drawn this way.
    #[cfg(feature = "testing")]
    #[cfg_attr(docsrs, doc(cfg(feature = "testing")))]
    pub fn draw_with(
        &mut self,
        bounds: Bounds<Pixels>,
        theme: Theme,
        shaper: &dyn Shaper,
        focused: bool,
    ) -> Vec<crate::view::Drawn> {
        self.view.front_end_mut().set_theme(theme);
        self.bounds = Some(bounds);
        let mut area = Area::new(
            (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
            (f32::from(bounds.size.width), f32::from(bounds.size.height)),
        );
        area.still = true;
        area.focused = Some(focused);
        let mut surface = crate::view::seam::Recording::new(theme);
        let mut clipboard = crate::view::seam::Written::default();
        let mut platform = GpuiPlatform::default();
        let mut kit = Toolkit {
            shaper,
            clipboard: &mut clipboard,
            platform: &mut platform,
        };
        let framed = self.view.frame(area, &mut kit, &mut surface);
        self.shown = self.generation();
        self.last_nodes.clone_from(&framed.nodes);
        surface.into_log()
    }
}

struct Framing {
    framed: Framed,
    platform: GpuiPlatform,
    parts: Vec<PartKey>,
}

impl Focusable for EditorView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus_handle.get_or_init(|| cx.focus_handle()).clone()
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range_utf16: StdRange<usize>,
        actual_range: &mut Option<StdRange<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let ImeAnswer::Text { text, actual } = self.ask(ImeQuery::Text(range_utf16), window, cx)
        else {
            return None;
        };
        actual_range.replace(actual);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let ImeAnswer::Selected { range, reversed } = self.ask(ImeQuery::Selected, window, cx)
        else {
            return None;
        };
        Some(UTF16Selection { range, reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<StdRange<usize>> {
        self.view
            .source
            .read(|editor| ime::marked_range_utf16(editor, &self.view.layout))
            .ok()?
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.deliver_ime(ImeEvent::Accept, window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<StdRange<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let event = ImeEvent::Commit {
            replacing: range_utf16,
            text: new_text.to_owned(),
        };
        self.deliver_ime(event, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<StdRange<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<StdRange<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let event = ImeEvent::Mark {
            replacing: range_utf16,
            text: new_text.to_owned(),
            caret: new_selected_range_utf16,
        };
        self.deliver_ime(event, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: StdRange<usize>,
        _element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.view.front_end().controller().origin()?;
        let ImeAnswer::Rect(rect) = self.ask(ImeQuery::Rect(range_utf16), window, cx) else {
            return None;
        };
        Some(to_window_rect(rect, (0.0, 0.0)))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.view.front_end().controller().origin()?;
        match self.ask(ImeQuery::Index(to_point(p)), window, cx) {
            ImeAnswer::Index(index) => index,
            _ => None,
        }
    }
}

/// A host's gestures and the presentation ([`crate::view::presentation`]).
impl EditorView {
    /// Begin a gesture owned by the view's extension of type `E`
    /// ([`crate::extension::Gesture`]): what a hosted element's own
    /// press handler calls (a grip in a node), since the element may be
    /// gone before the drag ends (scrolled off, collapsed) and GPUI's own
    /// drag listeners with it. Every move and the release then reach `E`'s
    /// [`crate::extension::Extension::gesture`] wherever the pointer
    /// is, the view takes no press, Escape cancels it, and the view takes
    /// focus so Escape arrives. Answers false when the view has no
    /// extension of type `E`. A host may still paint its image in GPUI's
    /// own drag layer (`on_drag`): the gesture is what routes the pointer
    /// and autoscrolls.
    pub fn begin_gesture<E: crate::view::extension::Extension>(
        &mut self,
        gesture: crate::view::extension::Gesture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.bound(|bound| bound.begin_gesture::<E>(gesture)) {
            return false;
        }
        let handle = self.focus_handle(cx);
        compat::focus(window, &handle, cx);
        cx.notify();
        true
    }

    /// Cancel the running gesture, as Escape does: its owner hears
    /// [`crate::extension::GestureEvent::Cancel`]. Nothing happens when no
    /// gesture runs.
    pub fn cancel_gesture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.core().gesture().is_none() {
            return;
        }
        let response = {
            let shaper = self.shaper(window);
            let mut clipboard = GpuiClipboard { app: cx };
            let mut board = crate::view::seam::Board::lent(&mut clipboard);
            let answer = self.bound(|bound| bound.cancel_gesture(&shaper, &mut board));
            board.flush();
            answer
        };
        let mut platform = GpuiPlatform::default();
        if response.focus {
            platform.focus = true;
        }
        platform.frame = response.redraw || response.animate;
        let response =
            self.bound(|bound| crate::view::seam::Seam::announce(bound, response.consumed));
        self.apply(response, platform, window, cx);
    }

    pub(crate) fn node_image(
        &mut self,
        node: crate::engine::NodeRef,
        window: &Window,
    ) -> Option<crate::view::layout::NodeImage> {
        let shaper = self.shaper(window);
        self.query(|editor, layout| layout.node_image(editor.document(), node, &shaper))
    }

    pub(crate) fn node_room(
        &mut self,
        node: crate::engine::NodeRef,
        window: &Window,
    ) -> Option<f32> {
        let shaper = self.shaper(window);
        self.query(|editor, layout| layout.node_room(editor.document(), node, &shaper))
    }

    pub(crate) fn set_presentation(
        &mut self,
        presentation: crate::view::presentation::Presentation,
        cx: &mut Context<Self>,
    ) {
        self.bound(|bound| bound.set_presentation(presentation));
        cx.notify();
    }

    pub(crate) fn gap_frames(&mut self) -> Vec<(usize, Bounds<Pixels>)> {
        let frames = self.layout_mut().gap_frames();
        frames
            .into_iter()
            .filter_map(|(gap, frame)| Some((gap, self.to_window(frame)?)))
            .collect()
    }
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        a11y::install_macos_focus_forwarder();
        self.platform_reduced_motion = compat::reduce_motion(cx);
        let reduced = self.reduced_motion();
        self.view.front_end_mut().set_reduced_motion(reduced);
        self.view
            .front_end_mut()
            .set_caret_steady(CaretBlink::of(cx) == CaretBlink::Steady);
        let focus = self.focus_handle(cx);
        if self.hosting.subscriptions.is_empty() {
            self.hosting.subscriptions = Self::hosted_focus_listeners(&focus, window, cx);
        }
        let label = self.a11y_label.clone();
        let cursor = to_cursor_style(self.cursor);
        let root = div().id("editor-document");
        let root = match self.view.front_end().sizing() {
            Sizing::Fill => root.size_full(),
            Sizing::FitContent(_) => root.w_full(),
        };
        let root = if self.interactive {
            root.track_focus(&focus.clone().tab_stop(self.tab_stop))
                .on_key_down(cx.listener(Self::on_key_down))
                .cursor(cursor)
                .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
        } else {
            root
        };
        #[cfg(feature = "gpui")]
        let root = self.accessible(root, &label, window, cx);
        root.child(EditorElement::new(cx.entity(), label))
    }
}

#[cfg(feature = "gpui")]
impl EditorView {
    fn accessible(
        &mut self,
        root: gpui::Stateful<gpui::Div>,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let node = self.view.front_end().a11y_node();
        let role = if node.text_input {
            Role::MultilineTextInput
        } else {
            Role::Document
        };
        let actions: &[gpui::accesskit::Action] = if node.accepts_edits {
            &[
                gpui::accesskit::Action::SetTextSelection,
                gpui::accesskit::Action::ReplaceSelectedText,
                gpui::accesskit::Action::SetValue,
            ]
        } else {
            &[gpui::accesskit::Action::SetTextSelection]
        };
        let mut root = root.role(role).aria_label(label.to_owned());
        if let Some(hint) = self.view.layout_mut().empty_hint() {
            root = root.aria_placeholder(hint.to_owned());
        }
        for &action in actions {
            let entity = cx.entity();
            root = root.on_a11y_action(action, move |data, _window, cx| {
                entity.update(cx, |this, cx| this.a11y_action(action, data, cx));
            });
        }
        self.a11y_active = window.is_a11y_active();
        if self.a11y_active {
            let frame = self.a11y_frame.clone();
            let nodes = self.a11y_nodes.clone();
            let hosted = self.a11y_hosted.clone();
            let scale = window.scale_factor();
            let label = label.to_owned();
            root = root.a11y_synthetic_children(move |builder| {
                let frame = frame.borrow();
                let Some(accessible) = frame.as_ref() else {
                    return;
                };
                push_tree(builder, accessible, &label, scale, &hosted.borrow(), &nodes);
            });
        }
        root
    }
}

#[cfg(feature = "gpui")]
fn push_tree(
    builder: &mut A11ySubtreeBuilder<'_>,
    accessible: &Accessible,
    label: &str,
    scale: f32,
    hosted: &[(usize, usize)],
    nodes: &RefCell<Vec<(gpui::accesskit::NodeId, u64)>>,
) {
    use crate::view::a11y::A11yChild;
    let tree = {
        let id = |key: u64| builder.synthetic_node_id(key);
        accessible.tree(label, scale, &id)
    };
    let elements = builder.parent_node().children().to_vec();
    let snapshot = &accessible.snapshot;
    let top: Vec<(gpui::accesskit::NodeId, usize)> = tree
        .root
        .children()
        .iter()
        .zip(&snapshot.children)
        .map(|(&id, child)| {
            let block = match *child {
                A11yChild::Run(i) => snapshot.runs[i].block,
                A11yChild::Inline(i) => snapshot.inlines[i].block,
            };
            (id, block)
        })
        .collect();
    let mut known = nodes.borrow_mut();
    known.clear();
    for node in tree.nodes {
        known.push((node.id, node.key));
        builder.push_child(node.id, node.node);
    }
    let order = a11y::reading_order(&elements, hosted, &top).unwrap_or_else(|| {
        elements
            .iter()
            .copied()
            .chain(top.iter().map(|&(id, _)| id))
            .collect()
    });
    let parent = builder.parent_node();
    parent.set_children(order);
    if let Some(selection) = tree.root.text_selection() {
        parent.set_text_selection(*selection);
    }
    if let Some(value) = tree.root.value() {
        parent.set_value(value);
    }
    if tree.root.is_read_only() {
        parent.set_read_only();
    }
}

#[derive(Debug)]
pub(crate) struct EditorElement {
    view: Entity<EditorView>,
    #[cfg_attr(not(feature = "gpui"), allow(dead_code))]
    a11y_label: String,
}

impl EditorElement {
    pub(crate) fn new(view: Entity<EditorView>, a11y_label: impl Into<String>) -> EditorElement {
        EditorElement {
            view,
            a11y_label: a11y_label.into(),
        }
    }
}

crate::model::pub_for_testing_item! {
    #[cfg_attr(not(feature = "testing"), allow(dead_code))]
    /// What a frame would draw, prepared headless ([`EditorView::prepaint_with`]),
    /// in window coordinates: for a test that reads a frame without a window
    /// to paint into.
    #[derive(Debug)]
    pub struct Prepaint {
        /// What the view itself draws this frame, in document space and in
        /// order ([`crate::adapter::front_end::paint`]). Every field below that carries
        /// geometry is one of these steps in window coordinates, kept for
        /// the consumers that read them.
        pub steps: Vec<paint::Step>,
        /// The exposed blocks: index, window origin, layout.
        pub blocks: Vec<(usize, (f32, f32), Rc<BlockLayout>)>,
        /// The colors in effect.
        pub theme: Theme,
        /// The typography in effect (what a [`BlockRenderer`] is told).
        pub typography: Typography,
        /// Selection rectangles (empty when collapsed, or while the view does
        /// not accept input).
        pub selection: Vec<Bounds<Pixels>>,
        /// The inline atoms the selection covers, as `(block, character
        /// offset)`. The selection quad goes under the text and an atom's
        /// chip goes over it, so the chip is what has to show the selection
        /// ([`crate::extension::AtomInfo::selected`]).
        ///
        /// Empty while the view does not accept input, as `selection` is:
        /// the engine's selection may be set then but is not drawn, so a chip
        /// inside it does not highlight either.
        pub selected_atoms: Vec<(usize, usize)>,
        /// The range annotations on screen of the kinds the extensions draw,
        /// in document order, each with the rows it covers in document
        /// space: what every extension's `Canvas` carries this frame.
        ///
        /// Empty unless an installed bundle draws the kind
        /// (`DocumentLayout::draw_annotations`), because the view draws
        /// nothing for an annotation on its own. Public so a headless test
        /// can assert the geometry without a window to paint into.
        pub decorations: Vec<crate::view::frame::MeasuredAnnotation>,
        /// The caret bar (`None` for a range selection, or while the view does
        /// not accept input).
        pub caret: Option<Bounds<Pixels>>,
        /// The frame as the extension sees it.
        pub frame: Frame,
        /// The nodes a view is registered for that the frame exposes, in
        /// **document space** ([`crate::extension::frame::Prepared::nodes`]; while
        /// text moves, where the motion has them): what the node views paint
        /// and what the element hosts their live elements for.
        pub nodes: Vec<crate::view::node::ExposedNode>,
        /// Window coordinates of document-space `(0, 0)`.
        pub origin: (f32, f32),
        /// While text moves after a change of what is hidden
        /// ([`ViewStyleMut::set_reflow`](crate::gpui::ViewStyleMut::set_reflow)): the motion at this frame
        /// ([`crate::extension::frame::Prepared::reflow`]).
        /// The caret, the selection and the selected atoms are empty then.
        #[cfg(feature = "reflow")]
        #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
        pub reflow: Option<ReflowFrame>,
    }
}

pub(crate) struct Drawing {
    hitbox: Hitbox,
    hosted: super::node::Hosted,
    planned: Option<super::replay::Planned>,
    platform: GpuiPlatform,
    response: Response,
    line_height: f32,
}

#[cfg(not(feature = "gpui"))]
impl IntoElement for EditorElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Drawing;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("editor-view".into()))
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
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        if self.view.read(cx).view.front_end().sizing() == Sizing::Fill {
            style.size.height = relative(1.0).into();
            return (window.request_layout(style, [], cx), ());
        }
        let view = self.view.clone();
        let layout_id = window.request_measured_layout(
            style,
            move |known: Size<Option<Pixels>>,
                  available: Size<AvailableSpace>,
                  window: &mut Window,
                  cx: &mut App| {
                let offered = known.width.or(match available.width {
                    AvailableSpace::Definite(width) => Some(width),
                    AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
                });
                let window_ref: &Window = window;
                let (width, height) = view.update(cx, |view, cx| {
                    view.fitted_size(offered.map(f32::from), window_ref, cx)
                });
                Size {
                    width: offered.unwrap_or(px(width)),
                    height: known.height.unwrap_or(px(height)),
                }
            },
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Drawing {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let visible = window.content_mask().bounds.intersect(&bounds);
        let frame = |window: &Window, cx: &mut App| {
            self.view
                .update(cx, |view, cx| view.frame(bounds, visible, window, cx))
        };
        let mut framing = frame(window, cx);
        let view = self.view.clone();
        let host = |framed: &Framed, window: &mut Window, cx: &mut App| {
            super::node::host(&view, &framed.nodes, framed.origin, bounds, window, cx)
        };
        let hosted = if framing.framed.again() || compat::a11y_active(window) {
            host(&framing.framed, window, cx)
        } else {
            let first = window.transact(|window| {
                let hosted = host(&framing.framed, window, cx);
                if framing.framed.again() {
                    Err(())
                } else {
                    Ok(hosted)
                }
            });
            match first {
                Ok(hosted) => hosted,
                Err(()) => {
                    let again = frame(window, cx);
                    let mut platform = std::mem::take(&mut framing.platform);
                    platform.merge(again.platform);
                    let mut response = std::mem::take(&mut framing.framed.response);
                    merge_response(&mut response, again.framed.response);
                    framing = Framing {
                        framed: Framed {
                            response,
                            ..again.framed
                        },
                        platform,
                        parts: again.parts,
                    };
                    host(&framing.framed, window, cx)
                }
            }
        };
        let planned = self.view.update(cx, |view, cx| {
            let planned = view.replay.plan(&framing.parts, cx);
            if planned.is_none() {
                view.replay.painted_whole();
            }
            planned
        });
        let planned = planned.map(|mut planned| {
            super::replay::Replay::prepaint(&mut planned, bounds, window, cx);
            planned
        });
        let pending = framing.framed.again();
        let line_height = self.view.update(cx, |view, cx| {
            view.last_hosted = hosted.len();
            if pending {
                cx.notify();
            }
            view.view.typography().body_line_height
        });
        Drawing {
            hitbox,
            hosted,
            planned,
            platform: framing.platform,
            response: std::mem::take(&mut framing.framed.response),
            line_height,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        drawing: &mut Drawing,
        window: &mut Window,
        cx: &mut App,
    ) {
        let started = Instant::now();
        let (focus_handle, accepts_input, marked_moved, painting, mut extensions, typography) =
            self.view.update(cx, |view, cx| {
                let handle = view.focus_handle(cx);
                let marked_start = view
                    .view
                    .source
                    .read(|editor| editor.composition_range())
                    .ok()
                    .flatten()
                    .map(|r| r.start);
                let was = std::mem::replace(&mut view.marked_start, marked_start);
                (
                    handle,
                    view.view.front_end().accepts_input(),
                    was.is_some() && marked_start.is_some() && was != marked_start,
                    view.view.seam.painting.clone(),
                    std::mem::take(view.view.front_end_mut().extensions_mut()),
                    view.view.typography().clone(),
                )
            });
        if drawing.platform.focus {
            compat::focus(window, &focus_handle, cx);
        }
        #[cfg(feature = "gpui")]
        if window.is_a11y_active() {
            let nodes = self.view.read(cx).a11y_nodes.borrow().clone();
            for (node, _) in nodes {
                let view = self.view.clone();
                let action = gpui::accesskit::Action::ScrollIntoView;
                window.on_a11y_action(node, action, move |_, _, cx| {
                    view.update(cx, |view, cx| view.a11y_scroll_into_view(node, cx));
                });
            }
        }
        let mut animate = false;
        if let Some(painting) = painting {
            match drawing.planned.as_mut() {
                Some(planned) => {
                    let cell = self.view.read(cx).replay.job();
                    super::replay::Replay::start(
                        &cell,
                        (painting, std::mem::take(&mut extensions), typography),
                        bounds,
                    );
                    super::replay::Replay::paint_planned(planned, bounds, window, cx);
                    let (painted, back) = self.view.update(cx, |view, _| view.replay.finish());
                    animate |= painted;
                    extensions = back;
                }
                None => {
                    let shaper = PaintShaper::of(window, typography.clone());
                    let mut paint_whole = |window: &mut Window| {
                        let mut surface = GpuiSurface::new(
                            window,
                            cx,
                            (painting.frame, painting.origin),
                            bounds,
                            &typography,
                        );
                        let walked =
                            painting.walk(&mut extensions, &typography, &shaper, &mut surface);
                        animate |= walked.animate;
                    };
                    if painting.clip.is_some() {
                        paint_whole(window);
                    } else {
                        window.with_content_mask(Some(compat::content_mask(bounds)), paint_whole);
                    }
                }
            }
        }
        drawing.hosted.paint(bounds, window, cx);

        if accepts_input {
            window.handle_input(
                &focus_handle,
                ElementInputHandler::new(bounds, self.view.clone()),
                cx,
            );
            if marked_moved {
                window.invalidate_character_coordinates();
            }
        }

        if self.view.read(cx).interactive {
            let hitbox = drawing.hitbox.clone();
            let view = self.view.clone();
            let line_height = px(drawing.line_height);
            let scroll_hitbox = hitbox.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && scroll_hitbox.should_handle_scroll(window) {
                    let delta = event.delta.pixel_delta(line_height);
                    view.update(cx, |view, cx| view.wheel(-f32::from(delta.y), window, cx));
                }
            });
            let view = self.view.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    let inside = hitbox.is_hovered(window);
                    view.update(cx, |view, cx| view.on_mouse_move(event, inside, window, cx));
                }
            });
        }

        let paint_time = started.elapsed();
        let view = self.view.clone();
        let platform = std::mem::take(&mut drawing.platform);
        let response = std::mem::take(&mut drawing.response);
        self.view.update(cx, |v, cx| {
            *v.view.front_end_mut().extensions_mut() = extensions;
            v.announce(response, cx);
            v.view.front_end_mut().frame_state_mut().stats_mut().paint = paint_time;
            if let Some(cursor) = platform.cursor {
                v.cursor = cursor;
            }
            match platform.wait {
                Some(wait) => v.blink_after(wait, cx),
                None => v.blink_task = None,
            }
            #[cfg(feature = "reflow")]
            let animate = animate || v.view.front_end().reflow().wants_frames();
            if animate || platform.frame {
                let view = view.clone();
                window.on_next_frame(move |_, cx| {
                    view.update(cx, |_, cx| cx.notify());
                });
            }
        });
    }

    #[cfg(feature = "gpui")]
    fn a11y_role(&self) -> Option<Role> {
        None
    }

    #[cfg(feature = "gpui")]
    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        node.set_label(self.a11y_label.clone());
    }

    #[cfg(feature = "gpui")]
    fn a11y_synthetic_children(
        &mut self,
        _prepaint: &mut Drawing,
        _builder: &mut A11ySubtreeBuilder,
    ) {
    }
}

fn merge_response(into: &mut Response, more: Response) {
    into.consumed |= more.consumed;
    into.changed += more.changed;
    if more.height.is_some() {
        into.height = more.height;
    }
    into.failed.extend(more.failed);
    into.forwarded.extend(more.forwarded);
}
