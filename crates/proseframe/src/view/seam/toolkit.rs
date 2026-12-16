use std::any::Any;
use std::ops::Range as StdRange;
use std::time::Duration;

use crate::engine::Keystroke;
use crate::view::extension::{CursorIcon, Modifiers, PointerButton, PointerInput, PointerKind};
use crate::view::layout::{BlockLayout, Rect};
use crate::view::paint::TextShadow;
use crate::view::shaper::{MarkerInk, PaintGlyphs, Shaper};
use crate::view::theme::Color;

/// What a toolkit paints with: the verbs every frame is drawn in.
///
/// [`View::frame`](crate::adapter::front_end::View::frame) calls these in paint order, back to
/// front, and every coordinate is in the toolkit's own space: the
/// [`Area`]'s origin is already added, so a rectangle is where it lands
/// in the window. Overlapping shapes are drawn in the order they come,
/// later over earlier. Colors are straight (not premultiplied) and in the
/// editor's color space ([`Color`]); convert each one as it arrives.
///
/// A clip and a part are scopes: what is drawn inside one is drawn
/// through the surface their `paint` is handed, which may be another
/// surface than the one called (a toolkit whose clips and layers are
/// closures, as GPUI's are, hands one made inside its closure).
///
/// Every verb but [`Surface::native`] is required. A surface that cannot
/// clip still answers [`Surface::clip`] by calling `paint` with itself
/// (draw unclipped); one that keeps nothing between frames answers
/// [`Surface::part`] the same way; one that cannot fade glyphs ignores
/// [`Surface::set_opacity`].
pub trait Surface {
    /// Fill `rect` with `color`, its corners rounded by `radius`.
    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color);

    /// Fill `rect` with `fill` and draw a border `border_width` wide in
    /// `border` inside its edge, the corners rounded by `radius`. A width
    /// of 0 is no border.
    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    );

    /// Stroke the open polyline through `points`, `width` wide. Never
    /// called with fewer than two points, a width that is not positive or
    /// a transparent color.
    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color);

    /// Draw shaped text: a block's lines, a list marker, a label, or the
    /// glyphs of text in motion ([`Glyphs`]). The glyphs were shaped by
    /// the toolkit's own [`Shaper`]: take the line it made back out with
    /// [`PaintGlyphs::downcast`] or [`MarkerInk::downcast`] and paint it
    /// from that shaping, never shaping again.
    fn draw_glyphs(&mut self, glyphs: Glyphs<'_>);

    /// Clip what `paint` draws to `rect`, inside any clip already in
    /// effect: call it once, with the surface to draw on inside the clip.
    fn clip(&mut self, rect: Rect, paint: &mut dyn FnMut(&mut dyn Surface));

    /// One part of the frame's paint ([`PartKey`]): call `paint` once,
    /// with the surface to draw it on (inside a compositing layer of its
    /// own when the key says it is a layer), or do not call it and draw
    /// again what this surface drew for the same [`PartKey::key`] the last
    /// time it painted it. A surface that lays out before it paints may
    /// also decline a part it cannot paint yet: the view keeps the frame's
    /// paint for the toolkit to paint later.
    fn part(&mut self, part: PartKey, paint: &mut dyn FnMut(&mut dyn Surface));

    /// The opacity, 0 to 1, that the text and marker glyphs drawn from
    /// now on are drawn at ([`Glyphs::Text`], [`Glyphs::Marker`]): 1 but
    /// in a node the presentation dims or a block fading while text
    /// moves. Rectangles, lines and labels arrive with their colors
    /// already faded; the glyphs of text in motion carry their own
    /// opacity. It is told before every glyph draw it applies to.
    fn set_opacity(&mut self, opacity: f32);

    /// The toolkit's own painter, for an extension, a renderer or a node
    /// view that paints with the toolkit itself rather than through the
    /// verbs above: what [`crate::extension::Painter::backend`] hands it,
    /// and what the toolkit's own accessor downcasts (on GPUI,
    /// `GpuiPainter::from(painter)`). It paints in order with the verbs,
    /// inside the clips and parts in effect. `None`, the default, for a
    /// surface that has none.
    fn native(&mut self) -> Option<&mut dyn Any> {
        None
    }
}

/// What [`Surface::part`] is told about the part it paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PartKey {
    /// The same from frame to frame while the part draws the same, so a
    /// surface that keeps what it drew for a key may draw that again
    /// instead of painting it: a run of the view's own drawing whose
    /// frame did not change, or an extension slot no extension in it
    /// repaints ([`crate::extension::Extension::repaints`]). `None` for a
    /// part drawn afresh every frame, and for every part while the view
    /// does not name its parts
    /// ([`ViewStyleMut::set_replay_unchanged`](crate::gpui::ViewStyleMut::set_replay_unchanged)).
    pub key: Option<u64>,
    /// Whether the part is a compositing layer: shapes drawn in one batch,
    /// in one order, which keeps a block's panel under the boxes behind
    /// its inline code (GPUI's `paint_layer`). A surface without layers
    /// ignores it.
    pub layer: bool,
}

impl PartKey {
    pub(crate) fn layer() -> PartKey {
        PartKey {
            key: None,
            layer: true,
        }
    }

    pub(crate) fn named(key: Option<u64>) -> PartKey {
        PartKey { key, layer: false }
    }
}

/// Where a line of glyphs goes, in the toolkit's space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphPlace {
    /// The left edge of the line's first glyph box.
    pub left: f32,
    /// The top of its first row.
    pub top: f32,
    /// How tall each of its rows is: a line that wrapped is drawn one row
    /// below the other, this far apart.
    pub line_height: f32,
    /// For a block's text, where the baseline is: `(glyph box top,
    /// ascent)`, the top of the glyph box below each row's top and the
    /// baseline below that, which every front end draws the same. `None`
    /// for a marker or a label: center the glyph box in the row, as the
    /// shaper's metrics say.
    pub baseline: Option<(f32, f32)>,
}

/// What [`Surface::draw_glyphs`] is asked to draw.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Glyphs<'a> {
    /// A block's text: every shaped line of it, each at its own place
    /// ([`BlockText::lines`]). One call per block.
    Text(BlockText<'a>),
    /// The shadow some of a block's glyphs cast, drawn just before its
    /// [`Glyphs::Text`]: the glyphs of `shadow.bytes` again, moved by each
    /// of [`TextShadow::copies`] and inked in its color (or blurred by
    /// [`TextShadow::blur`], for a toolkit that can blur a glyph). A
    /// toolkit that draws nothing for it shows the text without it.
    Shadow {
        /// The block, placed as for [`Glyphs::Text`].
        text: BlockText<'a>,
        /// The shadow.
        shadow: &'a TextShadow,
    },
    /// A block's list marker, its first row's top-left at `at`.
    Marker {
        /// The block's index in the document.
        block: usize,
        /// The marker as the shaper made it ([`MarkerInk::downcast`]);
        /// `None` from a shaper that draws no ink of its own, which leaves
        /// nothing to draw.
        ink: Option<&'a MarkerInk>,
        /// Where it goes.
        at: GlyphPlace,
    },
    /// A label the view puts on the page that is not the document's text:
    /// an inline atom's fallback text, a line clamp's ellipsis, an
    /// extension's label.
    Label(Label<'a>),
    /// The glyphs of a line while text moves after a change of what is
    /// hidden, each at its own place and opacity
    /// ([`crate::view::reflow`]). Only asked of a toolkit whose shaper
    /// says it can ([`Shaper::paints_glyphs`]); every other one's hiding
    /// and showing snaps. Each glyph's `x` is its origin and `y` its
    /// baseline, already in the toolkit's space; its `color` is its ink
    /// with its opacity applied. Draw each from `line`, where it is found
    /// at [`GlyphDraw::at`](crate::view::reflow::GlyphDraw::at).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    Moving {
        /// The shaped line the glyphs come from.
        line: &'a PaintGlyphs,
        /// The glyphs.
        glyphs: &'a [crate::view::reflow::GlyphDraw],
    },
}

/// A block's text, as [`Glyphs::Text`] hands it over.
#[derive(Clone, Copy, Debug)]
pub struct BlockText<'a> {
    /// The block's index in the document.
    pub block: usize,
    /// The top-left of its first row, in the toolkit's space.
    pub origin: (f32, f32),
    layout: &'a BlockLayout,
    #[allow(dead_code, reason = "the GPUI surface reads it")]
    pub(crate) at: (f32, f32),
    #[allow(dead_code, reason = "the GPUI surface reads it")]
    pub(crate) view_origin: (f32, f32),
}

impl<'a> BlockText<'a> {
    pub(crate) fn new(
        block: usize,
        at: (f32, f32),
        view_origin: (f32, f32),
        layout: &'a BlockLayout,
    ) -> BlockText<'a> {
        BlockText {
            block,
            origin: (at.0 + view_origin.0, at.1 + view_origin.1),
            layout,
            at,
            view_origin,
        }
    }

    /// The block's layout: what a toolkit reads beside [`BlockText::lines`]
    /// to find a [`Glyphs::Shadow`]'s glyphs by their bytes
    /// ([`BlockLayout::paint`]'s start bytes, [`BlockLayout::atom_bytes`]).
    pub fn layout(&self) -> &'a BlockLayout {
        self.layout
    }

    /// Each shaped line of the block (a paragraph line, up to a hard
    /// break, which wraps onto as many rows as it takes) and where it
    /// goes. Draw them all.
    pub fn lines(&self) -> impl Iterator<Item = (&'a PaintGlyphs, GlyphPlace)> + 'a {
        let layout = self.layout;
        let origin = self.origin;
        let baseline = Some((layout.glyph_box_top(), layout.ascent));
        layout.paint.iter().map(move |line| {
            (
                &line.line,
                GlyphPlace {
                    left: origin.0 + layout.line_left(line),
                    top: origin.1 + layout.row_top(line.row),
                    line_height: layout.style.line_height,
                    baseline,
                },
            )
        })
    }
}

/// A label, as [`Glyphs::Label`] hands it over.
#[derive(Clone, Copy, Debug)]
pub struct Label<'a> {
    /// The text, as it was shaped.
    pub text: &'a str,
    /// The family it was shaped in.
    pub family: &'a str,
    /// Its size in pixels.
    pub size: f32,
    /// Its ink, faded already.
    pub color: Color,
    /// The box it is centered in, across and down.
    pub bounds: Rect,
    /// Whether its glyphs are clipped to `bounds`: an inline atom's
    /// fallback text, kept inside its chip. Other labels are drawn whole.
    pub clip: bool,
    /// The label as the shaper made it ([`MarkerInk::downcast`]); `None`
    /// from a shaper that draws no ink of its own.
    pub ink: Option<&'a MarkerInk>,
    /// Where its glyphs go: centered in `bounds` across, its row at the
    /// top of `bounds`.
    pub at: GlyphPlace,
    #[allow(dead_code, reason = "the GPUI surface reads it")]
    pub(crate) kind: LabelKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code, reason = "the GPUI surface reads it")]
pub(crate) enum LabelKind {
    Plain,
    Chip {
        cell: Rect,
        view_origin: (f32, f32),
        line_height: f32,
    },
    Ellipsis {
        at: (f32, f32),
        view_origin: (f32, f32),
        line_height: f32,
        ink: Color,
        opacity: f32,
    },
}

/// Which of the clipboard's flavors a read wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipKinds {
    /// Plain text.
    pub text: bool,
    /// HTML.
    pub html: bool,
    /// The token a copy of this view's put beside its text, which says
    /// the clipboard still holds that copy
    /// ([`crate::adapter::front_end::clipboard`]).
    pub token: bool,
}

impl ClipKinds {
    /// Every flavor.
    pub const ALL: ClipKinds = ClipKinds {
        text: true,
        html: true,
        token: true,
    };
}

/// What is on the clipboard, or goes on it: each flavor the platform
/// holds, `None` for one it does not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipContent {
    /// Plain text.
    pub text: Option<String>,
    /// HTML.
    pub html: Option<String>,
    /// The token beside the text. A clipboard that keeps no metadata
    /// beside its text answers `None`, and every paste then comes from
    /// its text and HTML.
    pub token: Option<String>,
}

/// The system clipboard, lent for one call.
///
/// The view decides what goes on it and which flavor wins on paste; the
/// toolkit only reads and writes.
pub trait Clipboard {
    /// What the clipboard holds, in the flavors `kinds` asks for. Read
    /// at most once per call, and only when a paste needs it.
    fn read(&mut self, kinds: ClipKinds) -> ClipContent;

    /// Replace what the clipboard holds with `content`'s flavors. The
    /// token goes beside the text as the same item, so that a later write
    /// by anyone else replaces both.
    fn write(&mut self, content: &ClipContent);
}

/// The window and the event loop, lent for one call.
pub trait Platform {
    /// Ask for another frame: as soon as the toolkit can with `None`
    /// (an edit, a hover, an animation step), else after the wait (the
    /// caret's next blink). A later ask for an earlier frame wins.
    fn request_frame(&mut self, after: Option<Duration>);

    /// Show `cursor` while the pointer is over the view.
    fn set_cursor(&mut self, cursor: CursorIcon);

    /// Give the view the toolkit's keyboard focus. The view already
    /// counts itself focused; keys and text should now come to it.
    fn request_focus(&mut self);
}

/// What the toolkit lends a view for one call: its shaper, its clipboard
/// and its platform. Every door but [`View::new`](crate::adapter::front_end::View::new) takes
/// one, because a toolkit's shaper and clipboard often borrow the window
/// or the app for that call alone.
pub struct Toolkit<'a> {
    /// Shapes the document's text. It must be the same shaper, or one
    /// that shapes the same way, from call to call: the view keeps what
    /// it shaped until the text or the shaper's
    /// [`Shaper::generation`] changes.
    pub shaper: &'a dyn Shaper,
    /// The system clipboard.
    pub clipboard: &'a mut dyn Clipboard,
    /// The window and the event loop.
    pub platform: &'a mut dyn Platform,
}

impl std::fmt::Debug for Toolkit<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Toolkit").finish_non_exhaustive()
    }
}

/// One input event, as the toolkit delivers it to
/// [`View::event`](crate::adapter::front_end::View::event).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Event {
    /// A press, a move or a release.
    Pointer(Pointer),
    /// A wheel or trackpad scroll, `dy` pixels down (negative is up).
    Wheel {
        /// How far, in pixels.
        dy: f32,
    },
    /// A key press, written as the keymap writes one.
    Key(Keystroke),
    /// Text typed through the platform's text path, outside any
    /// composition. Text with a control character in it is ignored: keys
    /// such as Enter and Tab come as [`Event::Key`].
    Text(String),
    /// A paste the toolkit read the clipboard for itself (an immediate
    /// mode toolkit that owns the input queue). A toolkit that lends its
    /// clipboard sends the paste key instead, and the view reads it.
    Paste(ClipContent),
    /// A copy the toolkit asked for: what is copied goes to
    /// [`Clipboard::write`].
    Copy,
    /// A cut the toolkit asked for.
    Cut,
    /// The view gained (`true`) or lost the toolkit's keyboard focus.
    Focus(bool),
}

/// A pointer event.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Pointer {
    /// Press, move or release.
    pub kind: PointerKind,
    /// Where, in the toolkit's space.
    pub at: (f32, f32),
    /// The button pressed or released. For a move, the button held,
    /// and `None` while none is: a move with a button held drags.
    pub button: Option<PointerButton>,
    /// The modifier keys held.
    pub modifiers: Modifiers,
    /// Whether the pointer is over the view. A press outside it is
    /// ignored; a move outside it reaches the extensions, and the view
    /// while it drags.
    pub inside: bool,
    /// For a press, its click count (2 for a double click) when the
    /// toolkit counts clicks; `None` and the view counts them, by the
    /// time between presses and the distance.
    pub clicks: Option<usize>,
    /// When the event happened, in milliseconds on a clock that only
    /// moves forward, for the view to count clicks by; `None` and it reads
    /// the session's clock.
    pub ms: Option<u64>,
}

impl Pointer {
    /// A pointer event of `kind` at `at`, over the view, with the
    /// primary button for a press or a release, no modifiers and the
    /// clicks left to the view to count.
    pub fn new(kind: PointerKind, at: (f32, f32)) -> Pointer {
        Pointer {
            kind,
            at,
            button: (kind != PointerKind::Move).then_some(PointerButton::Left),
            modifiers: Modifiers::default(),
            inside: true,
            clicks: None,
            ms: None,
        }
    }
}

/// The pointer event an extension hears, as the toolkit's event at its
/// window point: a move keeps its button only while it drags, and a press
/// or a release keeps its click count.
impl From<PointerInput> for Pointer {
    fn from(input: PointerInput) -> Pointer {
        Pointer {
            kind: input.kind,
            at: input.window_point,
            button: match input.kind {
                PointerKind::Move => input.button.filter(|_| input.dragging),
                PointerKind::Down | PointerKind::Up => input.button,
            },
            modifiers: input.modifiers,
            inside: input.inside,
            clicks: (input.kind != PointerKind::Move).then_some(input.click_count),
            ms: None,
        }
    }
}

/// A step of the platform's input method, to
/// [`View::ime`](crate::adapter::front_end::View::ime). Ranges are UTF-16 code units in the
/// caret's block ([`crate::adapter::front_end::ime`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImeEvent {
    /// Composing: mark `text`, replacing `replacing` (or the marked text,
    /// or the selection), with the input method's caret at `caret` within
    /// it. Marking the empty string gives the composition up.
    Mark {
        /// The range it replaces, if the input method names one.
        replacing: Option<StdRange<usize>>,
        /// The marked text.
        text: String,
        /// The caret within it.
        caret: Option<StdRange<usize>>,
    },
    /// The final text: it replaces `replacing` (or the marked text, or
    /// the selection) and ends the composition as one Undo step.
    Commit {
        /// The range it replaces, if the input method names one.
        replacing: Option<StdRange<usize>>,
        /// The text.
        text: String,
    },
    /// Delete `before` characters before the caret and `after` after it,
    /// as one Undo step: an input method's correction.
    DeleteSurrounding {
        /// Characters before the caret.
        before: usize,
        /// Characters after it.
        after: usize,
    },
    /// End the composition and keep what was composed (AppKit's
    /// `unmarkText`).
    Accept,
}

/// A question from the platform's input method, to
/// [`View::ime_query`](crate::adapter::front_end::View::ime_query).
#[derive(Clone, Debug, PartialEq)]
pub enum ImeQuery {
    /// The selection, as a UTF-16 range in the caret's block.
    Selected,
    /// The marked text's range, if composing.
    Marked,
    /// The text in a range; the range may be clamped.
    Text(StdRange<usize>),
    /// Where a range is on screen, in the toolkit's space.
    Rect(StdRange<usize>),
    /// Where the candidate window goes: the caret, or the start of the
    /// marked text while composing.
    CandidateRect,
    /// The UTF-16 index under a point in the toolkit's space.
    Index((f32, f32)),
}

/// The answer to an [`ImeQuery`], in the variant of the same name.
#[derive(Clone, Debug, PartialEq)]
pub enum ImeAnswer {
    /// For [`ImeQuery::Selected`].
    Selected {
        /// The range.
        range: StdRange<usize>,
        /// Whether the head is before the anchor.
        reversed: bool,
    },
    /// For [`ImeQuery::Marked`].
    Marked(Option<StdRange<usize>>),
    /// For [`ImeQuery::Text`].
    Text {
        /// The text.
        text: String,
        /// The range it actually covers.
        actual: StdRange<usize>,
    },
    /// For [`ImeQuery::Rect`] and [`ImeQuery::CandidateRect`].
    Rect(Rect),
    /// For [`ImeQuery::Index`].
    Index(Option<usize>),
}

/// The view's rectangle and what the frame is told about the window, for
/// [`View::frame`](crate::adapter::front_end::View::frame).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Area {
    /// The view's top-left, in the toolkit's space.
    pub origin: (f32, f32),
    /// Its width and height. A view fitted to its content is drawn as
    /// tall as [`View::measure`](crate::adapter::front_end::View::measure) said.
    pub size: (f32, f32),
    /// Physical pixels per logical pixel.
    pub scale: f32,
    /// Whether the view has the toolkit's keyboard focus, when the
    /// toolkit tracks it per frame; `None` leaves the view's own record
    /// ([`Event::Focus`]).
    pub focused: Option<bool>,
    /// Whether the window is the active one: the caret blinks only in an
    /// active window.
    pub window_focused: bool,
    /// The band of the view a scrolling host shows, top and bottom in the
    /// toolkit's space, for a view fitted to its content inside a host's
    /// scroller. `None` when all of it may show.
    pub visible: Option<(f32, f32)>,
    /// Whether assistive technology is listening: the frame then takes the
    /// snapshot [`View::accessibility`](crate::adapter::front_end::View::accessibility) reads.
    pub accessible: bool,
    /// A still of the page rather than a live view. Off (the default),
    /// the frame fills the area with the theme's background and clips to
    /// it, centers the column in it and scrolls it, and steps a drag that
    /// has left the view. On, the frame draws the page in document space,
    /// the column's top-left at `origin` and unscrolled, with no
    /// background, nothing stepped and the caret shown whatever its blink:
    /// what a host that records or prints the page draws.
    pub still: bool,
}

impl Area {
    /// A live view at `origin`, `size` big, at a scale of 1, in an active
    /// window, with focus left to the view and no assistive technology.
    pub fn new(origin: (f32, f32), size: (f32, f32)) -> Area {
        Area {
            origin,
            size,
            scale: 1.0,
            focused: None,
            window_focused: true,
            visible: None,
            accessible: false,
            still: false,
        }
    }
}
