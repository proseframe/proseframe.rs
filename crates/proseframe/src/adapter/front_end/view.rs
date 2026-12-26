use std::cell::Cell;
use std::rc::Rc;

use crate::document::mount::Mount;
use crate::document::{Backend, Document, Subscription};
use crate::view::fit::Fitted;
use crate::view::front_end::{Bound, FrontEnd};
use crate::view::layout::DocumentLayout;
use crate::view::seam::Seam;
use crate::view::typography::Typography;

pub use crate::view::layout::Anchor as ScrollAnchor;
pub use crate::view::seam::{
    A11yAction, Accessible, Area, BlockText, ClipContent, ClipKinds, Clipboard, Event, Framed,
    GlyphPlace, Glyphs, ImeAnswer, ImeEvent, ImeQuery, Label, PartKey, Platform, Pointer, Response,
    Surface, Toolkit,
};

/// A view of a document, as a toolkit's adapter drives it: the eight
/// doors a toolkit calls.
pub struct View {
    pub(crate) mount: Mount,
    pub(crate) layout: DocumentLayout,
    pub(crate) core: FrontEnd,
    pub(crate) seam: Seam,
    pub(crate) in_door: Rc<Cell<bool>>,
    pub(crate) _watch: Option<Subscription>,
}

impl std::fmt::Debug for View {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("View")
            .field("mount", &self.mount)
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
            mount,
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
            .mount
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
    /// out.
    ///
    /// # Panics
    ///
    /// When called from inside a call on the document.
    pub fn measure(&mut self, width: f32, kit: &mut Toolkit<'_>) -> Fitted {
        self.door(|_, b| Seam::measure(b, width, kit))
    }

    /// Lay out and draw one frame into `surface`, in `area`: what is on
    /// screen, laid out and painted in order, with the toolkit's shaper.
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

    /// What is at the top of the view: the block there, and how far past
    /// its top the view is scrolled. A scroll offset counts the heights of
    /// every block above, which are estimates until each is laid out, so
    /// the same offset can show other text in another view of the document;
    /// a block and an offset within it show the same text in both.
    pub fn scroll_anchor(&mut self) -> ScrollAnchor {
        self.core.state.scroll_anchor(&mut self.layout)
    }

    /// Scroll `anchor` ([`View::scroll_anchor`]) to the top of the view, or
    /// as near it as the document's end allows. Set before the first frame,
    /// it is where that frame opens. A block past the document's last is
    /// its last.
    pub fn set_scroll_anchor(&mut self, anchor: ScrollAnchor) {
        self.core.state.set_scroll_anchor(anchor, &mut self.layout);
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
