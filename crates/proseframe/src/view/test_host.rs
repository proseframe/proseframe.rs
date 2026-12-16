//! [`TestHost`]: a front end with no window, for driving an extension in
//! a test.
//!
//! An extension written against this crate runs on every front end, and
//! it can be tested without any of them: a `TestHost` owns the engine,
//! the layout and everything a view carries between events, and drives
//! them through the same doors a toolkit's adapter calls
//! ([`crate::adapter::front_end::View`]): its pointer, key, text and wheel
//! events go through [`crate::adapter::front_end::View::event`]'s
//! sequence, its input method through
//! [`crate::adapter::front_end::View::ime`], and each frame is drawn
//! through [`crate::adapter::front_end::View::frame`], as a still
//! ([`crate::adapter::front_end::Area::still`]), onto a
//! [`crate::adapter::front_end::Surface`] that writes a list of what was
//! drawn ([`Drawn`]) instead of pixels. Text is shaped by the monospace
//! [`MonoShaper`] (ten pixels a character) unless a test brings its own
//! shaper, so every rectangle in a failure reads as a number of
//! characters.
//!
//! Document space is window space here: the column's top-left is
//! `(0, 0)`, so a pointer event's coordinates are the document-space
//! points an extension measured and drew at.
//!
//! The state and the sequencing are [`FrontEnd`]'s, which a `TestHost`
//! keeps beside its engine and layout and dereferences to
//! (`host.theme`, `host.focused`, `host.extension::<E>()`); what is its
//! own is the recording surface, the fixed clock and window, and the
//! conveniences a test wants. A feature goes on with
//! [`TestHost::add_feature`], as it goes on a document and its views.
//!
//! ```
//! # #[cfg(feature = "automerge")] {
//! use proseframe::document::Feature;
//! use proseframe::model::Document;
//! use proseframe::extension::{Canvas, Extension, Layer, Painter, Slot};
//! use proseframe::view::Rect;
//! use proseframe::view::test_host::{Drawn, TestHost};
//! use proseframe::view::theme::Color;
//!
//! struct Corner;
//!
//! impl Extension for Corner {
//!     fn slots(&self) -> Vec<Slot> {
//!         vec![Layer::AboveCaret.into()]
//!     }
//!
//!     fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
//!         canvas.fill_rect(Rect::new(0.0, 0.0, 4.0, 4.0), 0.0, Color::rgb(0xff0000));
//!     }
//! }
//!
//! let mut host = TestHost::new(Document::new());
//! host.add_feature(Feature::new("corner").extension(|| Corner)).unwrap();
//! let drawn = host.draw();
//! assert_eq!(
//!     drawn.last().and_then(Drawn::fill),
//!     Some(Color::rgb(0xff0000))
//! );
//! # }
//! ```

use std::any::Any;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::time::Duration;

use crate::engine::{Command, Editor, Keystroke, Platform, SurfaceConfig};
use crate::model::Document;

use crate::view::clock::ManualClock;
use crate::view::control::Response;
use crate::view::extension::{
    self, CursorIcon, InputOwner, PointerButton, PointerInput, PointerKind,
};
use crate::view::frame::Prepared;
use crate::view::front_end::{Bound, FrontEnd};
use crate::view::layout::{DocumentLayout, Rect};
use crate::view::seam::{
    Area, Event, ImeAnswer, ImeEvent, ImeQuery, Platform as Window, Pointer, Recording, Seam,
    Toolkit, Written, text_inks,
};
use crate::view::shaper::{MonoShaper, Shaper};
use crate::view::theme::Color;
use crate::view::typography::Typography;

/// A front end with no window: one document, its extensions, and a log of
/// what each frame draws.
///
/// Everything a view carries between events beside the engine and the
/// layout is the [`FrontEnd`] it dereferences to. Its clock is a
/// [`ManualClock`] at zero, so every event happens at the same instant
/// unless a test replaces [`FrontEnd::clock`] with a clock it keeps a
/// handle to.
#[derive(Debug)]
pub struct TestHost {
    /// The engine.
    pub editor: Editor,
    /// The layout cache.
    pub layout: DocumentLayout,
    core: FrontEnd,
    /// The view's size in pixels; the column is this less the
    /// typography's padding on each side.
    pub size: (f32, f32),
    shaper: Box<dyn Shaper>,
    pub(crate) features: Vec<Rc<dyn Any>>,
    seam: Seam,
}

impl Deref for TestHost {
    type Target = FrontEnd;

    fn deref(&self) -> &FrontEnd {
        &self.core
    }
}

impl DerefMut for TestHost {
    fn deref_mut(&mut self) -> &mut FrontEnd {
        &mut self.core
    }
}

/// What one delivered event came to: what the view owes the platform, and
/// the text that went on the clipboard while it was handled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delivered {
    /// Stop propagating, redraw, take focus, animate.
    pub response: Response,
    /// What was written to the clipboard, if anything.
    pub clipboard: Option<String>,
}

pub use crate::view::seam::Drawn;

impl TestHost {
    /// A host over a document, laid out in [`TestHost::typography`] by
    /// the ten-pixel monospace shaper, 500 by 600 pixels, focused and
    /// editable, with the view owning input.
    pub fn new(document: Document) -> TestHost {
        TestHost::with(
            document,
            TestHost::typography(),
            MonoShaper { advance: 10.0 },
        )
    }

    /// A host with its own typography and shaper.
    pub fn with(
        document: Document,
        typography: Typography,
        shaper: impl Shaper + 'static,
    ) -> TestHost {
        let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
        config.allowed_blocks = SurfaceConfig::every_block_of(document.schema());
        let (editor, layout, mut core) = FrontEnd::open(document, config, typography);
        core.control.set_origin(Some((0.0, 0.0)));
        core.reduced_motion = true;
        core.clock = Box::new(ManualClock::new(0));
        TestHost {
            editor,
            layout,
            core,
            size: (500.0, 600.0),
            shaper: Box::new(shaper),
            features: Vec::new(),
            seam: Seam::default(),
        }
    }

    /// A typography whose numbers are round: body text 10 pixels on
    /// 20-pixel rows, 10 pixels between blocks, 40 pixels of padding
    /// either side of the column, so with the monospace shaper a
    /// character is 10 pixels wide and a paragraph's first row is 20
    /// pixels tall.
    pub fn typography() -> Typography {
        let mut t = Typography::with_family("Mono", None);
        t.body_size = 10.0;
        t.body_line_height = 20.0;
        t.heading_sizes = [14.0, 12.0, 10.0, 10.0, 10.0, 10.0];
        t.heading_line_heights = [24.0, 24.0, 20.0, 20.0, 20.0, 20.0];
        t.block_gap = 10.0;
        t.padding = 40.0;
        t
    }

    /// The shaper text is laid out with.
    pub fn shaper(&self) -> &dyn Shaper {
        self.shaper.as_ref()
    }

    pub(crate) fn layout_and_front_end(&mut self) -> (&mut DocumentLayout, &mut FrontEnd) {
        (&mut self.layout, &mut self.core)
    }

    fn bound(&mut self) -> Bound<'_> {
        self.core.bind(&mut self.editor, &mut self.layout)
    }

    fn door<R>(
        &mut self,
        painting: bool,
        f: impl FnOnce(&mut Seam, &mut Bound<'_>, &mut Toolkit<'_>) -> R,
    ) -> (R, Option<String>) {
        #[cfg(feature = "reflow")]
        let wrapped = Painting(self.shaper.as_ref());
        #[cfg(feature = "reflow")]
        let shaper: &dyn Shaper = if painting {
            &wrapped
        } else {
            self.shaper.as_ref()
        };
        #[cfg(not(feature = "reflow"))]
        let shaper: &dyn Shaper = {
            let _ = painting;
            self.shaper.as_ref()
        };
        let mut clipboard = Written::default();
        let mut window = Unwatched;
        let mut kit = Toolkit {
            shaper,
            clipboard: &mut clipboard,
            platform: &mut window,
        };
        let mut bound = self.core.bind(&mut self.editor, &mut self.layout);
        let out = f(&mut self.seam, &mut bound, &mut kit);
        (out, clipboard.text)
    }

    fn deliver(&mut self, event: Event) -> Delivered {
        let (response, clipboard) = self.door(false, |seam, b, kit| seam.event(b, event, kit));
        Delivered {
            response,
            clipboard,
        }
    }

    /// Hand input to the extensions or take it back, telling every
    /// extension, as a window does.
    pub fn set_input_owner(&mut self, input: InputOwner) {
        self.bound().set_input_owner(input);
    }

    /// One frame of the pipeline, drawing nothing. A view fitted to its
    /// content ([`FrontEnd::set_sizing`]) is drawn [`TestHost::size`]'s
    /// width wide and as tall as it fits ([`Bound::frame_size`]).
    pub fn prepare(&mut self) -> Prepared {
        #[cfg(feature = "reflow")]
        let painting = Painting(self.shaper.as_ref());
        #[cfg(feature = "reflow")]
        let shaper: &dyn Shaper = &painting;
        #[cfg(not(feature = "reflow"))]
        let shaper = self.shaper.as_ref();
        let mut bound = self.core.bind(&mut self.editor, &mut self.layout);
        let size = bound.frame_size(shaper, self.size);
        bound.prepare(shaper, size)
    }

    /// The height the view takes at `width` fitted to its content,
    /// drawing nothing ([`Bound::measure`]).
    pub fn measure(&mut self, width: f32) -> crate::view::fit::Fitted {
        self.door(true, |_, b, kit| Seam::measure(b, width, kit)).0
    }

    /// Animate hiding and showing ([`Bound::set_reflow`]). The host
    /// paints glyphs one by one into its log ([`Drawn::Glyph`]), so it
    /// animates; it starts with reduced motion on, which snaps, so a test
    /// of the motion also turns that off
    /// (`host.set_reduced_motion(false)`).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_reflow(&mut self, on: bool) {
        self.bound().set_reflow(on);
    }

    /// Run the last motion of hiding and showing again from its start
    /// ([`Bound::replay_reflow`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn replay_reflow(&mut self) -> bool {
        self.bound().replay_reflow()
    }

    /// Animate the changes to the document taken in until the next frame
    /// ([`Bound::animate_next_edit`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn animate_next_edit(&mut self) {
        self.bound().animate_next_edit();
    }

    /// Animate the view's Undo and Redo ([`Bound::set_animate_undo_redo`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_animate_undo_redo(&mut self, on: bool) {
        self.bound().set_animate_undo_redo(on);
    }

    /// One frame, drawn into a list. The caret is drawn while the view is
    /// focused and takes typing, or while it is kept
    /// ([`FrontEnd::set_caret_kept`]); nothing blinks.
    pub fn draw(&mut self) -> Vec<Drawn> {
        self.frame(false).0
    }

    fn frame(
        &mut self,
        accessible: bool,
    ) -> (Vec<Drawn>, Option<crate::adapter::front_end::Accessible>) {
        let mut area = Area::new((0.0, 0.0), self.size);
        area.still = true;
        area.accessible = accessible;
        let mut surface = Recording::new(self.core.theme());
        let (painted, _) = self.door(true, |seam, b, kit| seam.frame(b, area, kit, &mut surface));
        (surface.into_log(), painted.accessible)
    }

    /// The image of `node` ([`DocumentLayout::node_image`]) drawn where
    /// `transform` puts it, recorded as [`TestHost::draw`] records a frame:
    /// what a host's lifted card paints. The recording painter only moves
    /// what it records, so it draws an image at its own scale and unrotated
    /// and refuses any other ([`crate::adapter::front_end::paint::ImageTransform::check`]).
    /// `Ok` with nothing drawn for a node not found.
    ///
    /// # Errors
    ///
    /// The transform's refusal.
    pub fn draw_node_image(
        &mut self,
        node: crate::engine::NodeRef,
        transform: crate::view::paint::ImageTransform,
    ) -> Result<Vec<Drawn>, crate::view::paint::ImageRefusal> {
        transform.check(false, false)?;
        let shaper = self.shaper.as_ref();
        let Some(image) = self.layout.node_image(self.editor.document(), node, shaper) else {
            return Ok(Vec::new());
        };
        let frame = self.prepare().frame;
        let mut surface = Recording::new(*self.layout.theme());
        let scene = crate::view::seam::Scene {
            frame,
            origin: transform.translate,
            shaper: self.shaper.as_ref(),
        };
        crate::view::seam::draw_image(
            &image,
            transform.opacity,
            scene,
            self.layout.typography(),
            &mut surface,
        );
        Ok(surface.into_log())
    }

    /// Show the document as `presentation` says
    /// ([`crate::view::presentation`]), as a front end's `set_presentation`
    /// does.
    pub fn set_presentation(&mut self, presentation: crate::view::presentation::Presentation) {
        self.bound().set_presentation(presentation);
    }

    /// The gaps open, as placed ([`DocumentLayout::gap_frames`]).
    pub fn gap_frames(&mut self) -> Vec<(usize, Rect)> {
        self.layout.gap_frames()
    }

    /// The room `node` takes in the flow where it stands, measured with the
    /// host's shaper ([`DocumentLayout::node_room`]).
    pub fn node_room(&mut self, node: crate::engine::NodeRef) -> Option<f32> {
        let shaper = self.shaper.as_ref();
        self.layout.node_room(self.editor.document(), node, shaper)
    }

    /// One frame's runs and selection for assistive technology, as a
    /// front end builds them ([`Bound::a11y_snapshot`]), placed at the
    /// window's `(0, 0)`.
    pub fn a11y_snapshot(&mut self) -> crate::view::accessible::A11ySnapshot {
        self.frame(true).1.map(|a| a.snapshot).unwrap_or_default()
    }

    /// One frame's accessibility tree, as a toolkit's adapter builds it
    /// ([`crate::adapter::front_end::Accessible::tree`]): the editor's node
    /// labeled `label`, the rest with the ids `id` gives their keys.
    ///
    /// # Panics
    ///
    /// If the frame took no snapshot, which a frame asked for one always
    /// does.
    #[cfg(any(feature = "egui", feature = "gpui-crates"))]
    #[cfg_attr(docsrs, doc(cfg(any(feature = "egui", feature = "gpui-crates"))))]
    pub fn accessibility(
        &mut self,
        label: &str,
        scale: f32,
        id: &dyn Fn(u64) -> accesskit::NodeId,
    ) -> crate::adapter::front_end::Tree {
        self.frame(true)
            .1
            .expect("a frame asked for its accessibility")
            .tree(label, scale, id)
    }

    /// [`Self::a11y_snapshot`] with no block laid out: every block read
    /// from its text alone, as a block far from the screen is
    /// ([`crate::adapter::front_end::a11y`], "Blocks that are not laid out").
    pub fn a11y_snapshot_unlaid(&mut self) -> crate::view::accessible::A11ySnapshot {
        self.prepare();
        self.bound().a11y_snapshot(&[], (0.0, 0.0))
    }

    /// A request from assistive technology, naming positions in `runs`
    /// (a snapshot's), as a front end hands it on
    /// ([`Bound::a11y_request`]).
    pub fn a11y_request(
        &mut self,
        runs: &[crate::view::a11y::TextRunNode],
        request: crate::view::accessible::A11yRequest<'_>,
    ) -> crate::view::control::Response {
        self.door(false, |_, b, kit| Seam::request(b, runs, request, kit))
            .0
    }

    /// A wheel's scroll by `dy` pixels ([`Bound::wheel`]): answers whether
    /// the page moved.
    pub fn wheel(&mut self, dy: f32) -> bool {
        self.deliver(Event::Wheel { dy }).response.redraw
    }

    /// Begin a gesture owned by the installed extension of type `E`
    /// ([`FrontEnd::begin_gesture`]), as a hosted element's press does.
    pub fn begin_gesture<E: extension::Extension>(
        &mut self,
        gesture: crate::view::extension::Gesture,
    ) -> bool {
        self.bound().begin_gesture::<E>(gesture)
    }

    /// One autoscroll step, as a window's next frame runs it
    /// ([`Bound::autoscroll`]); `None` when nothing asks for one.
    pub fn autoscroll(&mut self) -> Option<Response> {
        let shaper = self.shaper.as_ref();
        self.core
            .bind(&mut self.editor, &mut self.layout)
            .autoscroll(shaper)
    }

    /// The nodes a view is registered for that one frame exposes
    /// ([`Prepared::nodes`], drawing nothing): each one's frame, text
    /// frame and insets in document space (which is this host's window
    /// space), whether it is selected, its first and last rows. These are
    /// the nodes a window would host live elements for this frame, and the
    /// only ones.
    pub fn node_frames(&mut self) -> Vec<crate::view::node::ExposedNode> {
        self.prepare().nodes
    }

    /// Deliver a pointer event, as a window does
    /// ([`crate::adapter::front_end::View::event`]): a move reaches the
    /// extensions wherever it is, and then the view while it is over the
    /// view or drags; a press over the view and a release reach the
    /// extensions and then the view. Answers what the event came to.
    pub fn pointer(&mut self, input: PointerInput) -> Delivered {
        let mut pointer = Pointer::new(input.kind, input.window_point);
        pointer.button = match input.kind {
            PointerKind::Move => input.dragging.then_some(PointerButton::Left),
            _ => input.button,
        };
        pointer.modifiers = input.modifiers;
        pointer.inside = input.inside;
        pointer.clicks = (input.kind == PointerKind::Down).then_some(input.click_count);
        self.deliver(Event::Pointer(pointer))
    }

    /// Deliver a key, written the way the keymap writes one
    /// (`"cmd-alt-m"`, `"escape"`).
    ///
    /// # Panics
    ///
    /// On a keystroke that does not parse, which is a mistake in the test.
    pub fn key(&mut self, key: &str) -> Delivered {
        let keystroke = Keystroke::parse(key).expect("a keystroke the test wrote");
        self.deliver(Event::Key(keystroke))
    }

    /// Merge a peer's changes, as a collaborating host does
    /// ([`Bound::merge`]).
    ///
    /// # Errors
    ///
    /// As [`Bound::merge`].
    pub fn merge(&mut self, peer: &mut Document) -> crate::model::Result<crate::engine::Outcome> {
        self.bound().merge(peer)
    }

    /// Put the caret at `from`, or select `from..to`.
    pub fn select(&mut self, from: usize, to: usize) {
        self.editor.set_time_ms(self.core.clock.now_ms());
        let _ = self.editor.execute(Command::MoveTo {
            pos: from,
            extend: false,
        });
        if to != from {
            let _ = self.editor.execute(Command::MoveTo {
                pos: to,
                extend: true,
            });
        }
    }

    /// The selection's anchor and head.
    pub fn selection(&self) -> (usize, usize) {
        let selection = self.editor.selection();
        (selection.anchor(), selection.head())
    }

    /// Text from the platform's input method, as typing delivers it:
    /// inserted at the selection. Answers whether it was taken (not while
    /// the view is read-only or the extensions own input).
    pub fn type_text(&mut self, text: &str) -> bool {
        self.deliver(Event::Text(text.to_owned())).response.consumed
    }

    /// A step of the platform's input method, as it arrives
    /// ([`crate::adapter::front_end::View::ime`]): answers whether it was
    /// taken.
    pub fn ime(&mut self, event: ImeEvent) -> bool {
        self.door(false, |_, b, kit| Seam::ime(b, event, kit))
            .0
            .consumed
    }

    /// A question from the platform's input method
    /// ([`crate::adapter::front_end::View::ime_query`]), in this host's
    /// window space, which is document space.
    pub fn ime_query(&mut self, query: ImeQuery) -> ImeAnswer {
        self.door(false, |seam, b, kit| seam.ime_query(b, query, kit))
            .0
    }

    /// The transactions that changed the document since the last call:
    /// the "on change" notification, headless
    /// ([`FrontEnd::take_document_changes`]). A selection that moved is
    /// not one.
    pub fn take_document_changes(&mut self) -> u64 {
        self.core.take_document_changes(&self.layout)
    }

    /// The inks a block's glyphs are drawn in, as every front end resolves
    /// them ([`crate::extension::shaper::StyledRun::ink`] over the runs the
    /// block was shaped from, in the palette it was shaped in):
    /// `(character range in the block's text, ink)`, in order, with
    /// neighbors of the same ink merged. `None` until the block is laid
    /// out ([`TestHost::draw`] lays out what is on screen).
    ///
    /// The monospace shaper draws no glyphs, so this is where a test sees
    /// the color an extension gave text ([`extension::TextColors`]).
    pub fn text_inks(&self, block: usize) -> Option<Vec<(std::ops::Range<usize>, Color)>> {
        let layout = self.layout.block_layout(block)?;
        Some(text_inks(layout, self.layout.theme()))
    }

    /// Where inline node `id` (an inline container or an atom) is, in
    /// document space, which is this host's window space
    /// ([`crate::extension::layout::DocumentLayout::inline_geometry`]).
    pub fn inline_geometry(
        &mut self,
        id: &crate::model::InstanceId,
    ) -> Option<crate::view::inline::InlineGeometry> {
        self.layout
            .inline_geometry(self.editor.document(), id, self.shaper.as_ref())
    }

    /// Inline node `id`'s state now, as the next frame paints it
    /// ([`crate::extension::Host::inline_state`]).
    pub fn inline_state(
        &self,
        id: &crate::model::InstanceId,
    ) -> Option<crate::view::inline::InlineState> {
        crate::view::inline::state_now(
            &self.editor,
            (
                self.core.input_owner(),
                self.core.accepts_input(),
                self.core.is_focused(),
            ),
            self.core.frame_state().inline_hover(),
            id,
        )
    }

    /// What the pointer was over at its last move among the inline nodes
    /// ([`crate::adapter::front_end::FrameState::inline_hover`]).
    pub fn inline_hover(&self) -> Option<crate::view::inline::InlineHover> {
        self.core.frame_state().inline_hover().cloned()
    }

    /// Move the pointer over the view to `point` (document space, which is
    /// this host's window space), no button held.
    pub fn hover(&mut self, point: (f32, f32)) -> Delivered {
        self.pointer(PointerInput::moved(point, false))
    }

    /// The first text position of a block: its marker plus one.
    pub fn block_start(&self, block: usize) -> Option<usize> {
        Some(self.editor.document().block(block)?.range.start + 1)
    }
}

struct Unwatched;

impl Window for Unwatched {
    fn request_frame(&mut self, _after: Option<Duration>) {}

    fn set_cursor(&mut self, _cursor: CursorIcon) {}

    fn request_focus(&mut self) {}
}

#[cfg(feature = "reflow")]
struct Painting<'a>(&'a dyn Shaper);

#[cfg(feature = "reflow")]
impl Shaper for Painting<'_> {
    fn shape(
        &self,
        request: &crate::view::shaper::ShapeRequest<'_>,
    ) -> crate::view::shaper::ShapedText {
        self.0.shape(request)
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> crate::view::shaper::ShapedMarker {
        self.0.shape_label(text, family, font_size, color)
    }

    fn draws_decorations(&self) -> bool {
        self.0.draws_decorations()
    }

    fn paints_glyphs(&self) -> bool {
        true
    }

    fn glyph_detail(&self) -> crate::view::shaper::GlyphDetail {
        self.0.glyph_detail()
    }

    fn face(
        &self,
        font: &crate::view::fonts::FontDescriptor,
    ) -> Option<crate::view::fonts::FaceMatch> {
        self.0.face(font)
    }

    fn generation(&self) -> u64 {
        self.0.generation()
    }

    fn line_metrics(
        &self,
        font_size: f32,
        bold: bool,
        mono: bool,
    ) -> crate::view::shaper::LineMetrics {
        self.0.line_metrics(font_size, bold, mono)
    }

    fn measure_run_text(
        &self,
        text: &str,
        font_size: f32,
        run: &crate::view::shaper::StyledRun,
        bold: bool,
        mono: bool,
    ) -> f32 {
        self.0.measure_run_text(text, font_size, run, bold, mono)
    }
}
