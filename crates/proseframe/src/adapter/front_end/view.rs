use std::cell::Cell;
use std::rc::Rc;

use crate::document::mount::Mount;
use crate::document::{Backend, Document, Subscription};
use crate::view::fit::Fitted;
use crate::view::front_end::{Bound, FrontEnd};
use crate::view::layout::DocumentLayout;
use crate::view::seam::Seam;
use crate::view::typography::Typography;
use crate::view_source::Source;

pub use crate::view::seam::{
    A11yAction, Accessible, Area, BlockText, ClipContent, ClipKinds, Clipboard, Event, Framed,
    GlyphPlace, Glyphs, ImeAnswer, ImeEvent, ImeQuery, Label, PartKey, Platform, Pointer, Response,
    Surface, Toolkit,
};

/// A view of a document, as a toolkit's adapter drives it: the eight
/// doors a toolkit calls.
///
/// A view holds the layout of its document and everything a view carries
/// between events (the selection's interaction state, the extensions, the
/// scroll, the caret's blink). It holds nothing of the toolkit's: every
/// door but [`View::new`] is lent the toolkit for that call ([`Toolkit`]).
///
/// # Writing an adapter
///
/// An adapter implements [`Surface`], [`Clipboard`] and [`Platform`], and
/// a [`crate::extension::shaper::Shaper`] (with the five
/// [`crate::adapter::front_end::shaper::ShapedLineData`] methods its lines
/// answer), and calls:
///
/// 1. [`View::new`] once, with a wake that asks the toolkit for a frame.
/// 2. [`View::event`] for each input event, in order, **before** it lays
///    the view out for the frame: a pointer is resolved against the last
///    frame's origin, which is where the person saw the text.
/// 3. [`View::measure`] when the toolkit asks for a size before laying
///    out, for a view fitted to its content.
/// 4. [`View::frame`] once per draw, into a [`Surface`]. Then host an
///    element for each of [`Framed::nodes`], and if [`Framed::again`],
///    frame once more in the same draw.
/// 5. [`View::ime`] and [`View::ime_query`] for the platform's input
///    method.
/// 6. [`View::accessibility`] after a frame that took the snapshot, and
///    [`View::accessibility_action`] for what assistive technology asks.
///
/// Apply each [`Response`]: stop the event when it is consumed, tell the
/// host of changes and failures, lay out again at a new height. What the
/// view asks of the window (a frame, focus, the cursor) it asks during
/// the call, through [`Toolkit::platform`].
///
/// Coordinates are the toolkit's own throughout: the view adds and takes
/// away its origin. Time is the document's session clock
/// ([`crate::document::Session::clock`]).
pub struct View {
    pub(crate) source: Source,
    pub(crate) layout: DocumentLayout,
    pub(crate) core: FrontEnd,
    pub(crate) seam: Seam,
    pub(crate) in_door: Rc<Cell<bool>>,
    pub(crate) _watch: Option<Subscription>,
}

impl std::fmt::Debug for View {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("View")
            .field("source", &self.source)
            .field("origin", &self.seam.origin)
            .finish_non_exhaustive()
    }
}

impl View {
    /// A new view of `doc`, laid out in `typography`. `wake` is called
    /// whenever the document changes from outside the view's own doors (a
    /// teammate's edit, another view, code): ask the toolkit for a frame
    /// there, without drawing in it.
    ///
    /// # Panics
    ///
    /// When called from inside a call on the document, which holds it.
    pub fn new<B: Backend>(
        doc: &Document<B>,
        typography: Typography,
        wake: impl Fn() + 'static,
    ) -> View {
        let mount = Mount::new(doc);
        let (layout, core) = mount
            .open(typography)
            .expect("a view is made outside a call on its document");
        let in_door = Rc::new(Cell::new(false));
        let quiet = in_door.clone();
        let watch = mount.observe(move |_| {
            if !quiet.get() {
                wake();
            }
        });
        View {
            source: Source::Shared(mount),
            layout,
            core,
            seam: Seam::default(),
            in_door,
            _watch: Some(watch),
        }
    }

    fn door<R>(&mut self, f: impl FnOnce(&mut Seam, &mut Bound<'_>) -> R) -> R {
        self.in_door.set(true);
        let seam = &mut self.seam;
        let out = self
            .source
            .bind(&mut self.core, &mut self.layout, |b| f(seam, b))
            .expect("a door is called outside a call on its document");
        self.in_door.set(false);
        out
    }

    /// One input event ([`Event`]). Deliver a pass's events in order, and
    /// all of them before the frame that shows them.
    ///
    /// # Panics
    ///
    /// When called from inside a call on the document.
    pub fn event(&mut self, event: Event, kit: &mut Toolkit<'_>) -> Response {
        self.door(|seam, b| {
            let answer = seam.event(b, event, kit);
            Seam::announce(b, answer.consumed)
        })
    }

    /// How tall the view is at `width` when it is fitted to its content
    /// ([`crate::view::fit::Sizing::FitContent`]), and where its last line
    /// is: for a toolkit that asks an element's size before it lays it
    /// out. While hiding and showing move the view (the `reflow` feature)
    /// the height is the one in between, which the frame is drawn at. A
    /// view that fills its host needs no measure.
    ///
    /// # Panics
    ///
    /// When called from inside a call on the document.
    pub fn measure(&mut self, width: f32, kit: &mut Toolkit<'_>) -> Fitted {
        self.door(|_, b| Seam::measure(b, width, kit))
    }

    /// Lay out and draw one frame into `surface`, in `area`: what is on
    /// screen, laid out and painted in order, with the toolkit's shaper.
    /// It also takes the accessibility snapshot when asked
    /// ([`Area::accessible`]) and asks the platform for the next frame
    /// when anything moves or blinks.
    ///
    /// # Panics
    ///
    /// When called from inside a call on the document.
    pub fn frame(
        &mut self,
        area: Area,
        kit: &mut Toolkit<'_>,
        surface: &mut dyn Surface,
    ) -> Framed {
        let again = self.layout.insets_invalidator();
        self.door(|seam, b| {
            let painted = seam.frame(b, area, kit, surface);
            Framed {
                accessible: painted.accessible,
                origin: painted.origin,
                nodes: painted.nodes,
                host_reveal: painted.host_reveal,
                host_scroll: painted.host_scroll,
                response: Seam::announce(b, false),
                again,
            }
        })
    }

    /// One step of the platform's input method ([`ImeEvent`]).
    ///
    /// # Panics
    ///
    /// When called from inside a call on the document.
    pub fn ime(&mut self, event: ImeEvent, kit: &mut Toolkit<'_>) -> Response {
        self.door(|_, b| {
            let answer = Seam::ime(b, event, kit);
            Seam::announce(b, answer.consumed)
        })
    }

    /// A question from the platform's input method ([`ImeQuery`]).
    ///
    /// # Panics
    ///
    /// When called from inside a call on the document.
    pub fn ime_query(&mut self, query: ImeQuery, kit: &mut Toolkit<'_>) -> ImeAnswer {
        self.door(|seam, b| seam.ime_query(b, query, kit))
    }

    /// What assistive technology asks ([`A11yAction`]), its nodes named by
    /// the keys of the last snapshot's tree.
    ///
    /// # Panics
    ///
    /// When called from inside a call on the document.
    pub fn accessibility_action(
        &mut self,
        action: A11yAction<'_>,
        kit: &mut Toolkit<'_>,
    ) -> Response {
        self.door(|seam, b| {
            let answer = seam.accessibility_action(b, action, kit);
            Seam::announce(b, answer.consumed)
        })
    }
}
