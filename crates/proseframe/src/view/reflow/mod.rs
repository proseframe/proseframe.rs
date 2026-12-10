//! Smooth reflow when what is hidden changes: with the motion on, hiding
//! or showing text ([`crate::engine::hidden`]) slides and fades the page
//! to its new place instead of snapping, and so does an edit a host asks
//! to animate ([After an edit](#after-an-edit)). Behind the `reflow`
//! feature.
//!
//! # Turning it on
//!
//! One call on the front end, with Proseframe's own numbers: GPUI's
//! [`crate::gpui::ViewStyleMut::set_reflow`], egui's
//! [`crate::egui::WidgetStyleMut::set_reflow`], or, as
//! here, the headless test host's:
//!
//! ```
//! # #[cfg(all(feature = "automerge", feature = "internals"))] {
//! use std::rc::Rc;
//!
//! use proseframe::engine::hidden::{HiddenRange, HiddenText};
//! use proseframe::model::Document;
//! use proseframe::view::test_host::TestHost;
//!
//! /// Hides the filler "um " in "so um we went".
//! struct Fillers;
//!
//! impl HiddenText for Fillers {
//!     fn hidden(&self, _: &Document) -> Vec<HiddenRange> {
//!         vec![HiddenRange::omitted(4..7)]
//!     }
//! }
//!
//! let mut doc = Document::new();
//! doc.insert(1, "so um we went").unwrap();
//! let mut host = TestHost::new(doc);
//! host.set_reduced_motion(false); // the test host starts with it on
//! host.set_reflow(true);
//! host.prepare();
//!
//! host.editor.set_hidden_text("fillers", Rc::new(Fillers));
//! let frame = host.prepare();
//! // "we went" is on its way to where "um " was.
//! assert!(frame.reflow.is_some() && host.reflow().is_moving());
//! # }
//! ```
//!
//! From the next change of what is hidden on, the text moves to its new
//! place; the caret and the selection are hidden while it does; a key, a
//! click, a scroll or the input method finishes the motion at once and is
//! then handled as usual (never blocked, never dropped); the platform's
//! reduced motion snaps; and a view fitted to its content changes height
//! with the text. A front end that cannot paint a glyph on its own (see
//! [Front ends](#front-ends)) snaps as if the motion were off. Hidden
//! text installed before the view's first frame is part of the first
//! page: with nothing on screen to move from, it snaps, and the first
//! frame asks for no other.
//!
//! # Making it yours
//!
//! The rest is on the front end's [`Driver`]
//! ([`crate::adapter::front_end::FrontEnd::reflow_mut`]):
//!
//! - **Every number** is a field of [`ReflowTuning`]: the duration, the
//!   curves, how far a piece changing lines travels, when the fades run
//!   against the slides. [`Driver::tuning_mut`] changes them, during a
//!   motion too.
//! - **Any curve** ([`Curve`]): the named ones, a cubic Bézier, a physical
//!   [`Spring`] (stiffness, damping, mass; it settles by itself, so a
//!   motion on springs is as long as its physics, not a duration; a
//!   movement may overshoot, a fade never leaves 0..1), or a function of
//!   your own ([`Curve::custom`]).
//! - **Your own clock** ([`ReflowClock::Host`]): the motion is drawn where
//!   [`Driver::set_progress`] puts it, forward or back, for scrubbing or an
//!   animation system of your own, until [`Driver::finish`].
//! - **Where everything is now** ([`Moment`]): [`Driver::moment`] for the
//!   host, [`crate::extension::Canvas::reflow`] for an extension while it
//!   paints. [`Moment::range`], [`Moment::row`] and [`Moment::point`]
//!   answer where a stretch of text, a row or any place of either page is
//!   drawn at this moment, so a drawing of your own can follow the text;
//!   [`Moment::placeholders`] where the room of each hidden-text
//!   placeholder is, so what a host draws in it moves with its line.
//!   Proseframe moves only its own drawing (the text, its decorations and
//!   atoms, the tables, the view's height); whether yours follows is yours
//!   to decide.
//! - **The pieces themselves** ([`Reflow`]): build one from a layout's
//!   [`Snapshot`] with [`Reflow::new`] and draw it your own way, at any
//!   progress ([`Moment::new`]).
//!
//! ```
//! # #[cfg(all(feature = "automerge", feature = "internals"))] {
//! use proseframe::view::reflow::{Curve, Order, ReflowClock, Spring};
//! # use proseframe::model::Document;
//! # use proseframe::view::test_host::TestHost;
//! # let mut host = TestHost::new(Document::new());
//!
//! let driver = host.reflow_mut();
//! // A spring for everything that moves: no duration, it settles.
//! driver.tuning_mut().movement = Curve::Spring(Spring::new(300.0, 24.0, 1.0));
//! // Hidden words fade while the gap closes, not before.
//! driver.tuning_mut().words.order = Order::During;
//! // A fade of your own.
//! driver.tuning_mut().fade = Curve::custom(|t| t * t);
//! // Your own clock: the motion is drawn where you put it.
//! driver.set_clock(ReflowClock::Host);
//! driver.set_progress(0.5);
//! # }
//! ```
//!
//! An extension that draws over the text follows it with the moment its
//! canvas carries ([`crate::extension::Canvas::reflow`]):
//!
//! ```
//! use proseframe::extension::{Canvas, Extension, Layer, Painter, Slot};
//! use proseframe::view::theme::Color;
//!
//! /// A wash over a range of the document, which moves with the text.
//! struct Wash(std::ops::Range<usize>);
//!
//! impl Extension for Wash {
//!     fn slots(&self) -> Vec<Slot> {
//!         vec![Layer::BelowText.into()]
//!     }
//!
//!     fn paint(&mut self, _: Slot, canvas: &mut Canvas<'_>) {
//!         let Some(stretches) = canvas.reflow().map(|m| m.range(self.0.clone())) else {
//!             // At rest: the rectangles the layout gives (not shown).
//!             return;
//!         };
//!         for stretch in stretches {
//!             let ink = Color { a: 0.3 * stretch.opacity, ..Color::rgb(0xffd966) };
//!             canvas.fill_rect(stretch.rect, 2.0, ink);
//!         }
//!     }
//! }
//! ```
//!
//! A change of what is hidden while a motion runs **takes it over**: the
//! next motion starts from where everything is drawn at that moment
//! ([`After::interrupted`]), on a spring at the velocity it had, and what
//! the first one was still fading out goes on fading from where it was
//! ([`PieceKind::Leftover`]).
//!
//! # The motion
//!
//! Hiding never changes the document, so every visible character has a
//! place before a change of what is hidden and after it, found by its
//! block and its byte in the block's text. The layout records the page
//! just before the change ([`Snapshot`],
//! [`crate::extension::layout::DocumentLayout::set_reflow_snapshots`]) and lays
//! the blocks out again after it; [`Reflow::new`] matches the two.
//!
//! - **Pieces.** In a block whose hidden text changed, each row splits
//!   into the fewest stretches of glyphs that move as one: maximal runs
//!   of glyphs visible before and after that stay on the same pair of
//!   rows and keep their offsets from each other. A piece that keeps its
//!   row slides from its old place to its new one. A piece that changes
//!   rows leaves its old line at one end and enters its new line at the
//!   other: moving to a later row (the paragraph grew) it leaves to the
//!   right and comes in from the left; moving to an earlier one (the
//!   paragraph shrank), the reverse. Its inline atoms, the room of its
//!   inline placeholders, its underlines and strikethroughs and its code
//!   backgrounds move with it.
//! - **Words hidden or shown** fade where they are, riding with the piece
//!   before them on their row, while the gap closes or opens.
//! - **Blocks hidden or shown whole** fade, and everything below slides
//!   by their height; a view fitted to its content changes height with
//!   it. A table's frame and hairlines move with its cells, and fade with
//!   them when the whole table is hidden or shown.
//! - **Every other block** slides as one, by what the blocks above it
//!   gained or lost, and so does a band standing in place of blocks hidden
//!   whole on both pages.
//!
//! Text is only translated and faded, never scaled or shaped again: every
//! glyph is drawn from the shaping the layout already holds.
//!
//! # After an edit
//!
//! A host that edits the document itself (a paragraph split or joined,
//! words moved from the end of one paragraph to the start of the next, a
//! paragraph put in or taken out) can ask for the same motion for that
//! edit: [`crate::extension::layout::DocumentLayout::animate_next_edit`], which
//! the front ends forward (`animate_next_edit` on GPUI's and egui's views,
//! the test host and [`crate::adapter::front_end::Bound`]). The changes to
//! the document the layout takes in until the next frame are then
//! animated, in one motion with any change of what is hidden or of the
//! presentation made before that frame. Nothing else changes: typing,
//! the view's commands, merges and every edit nobody asked to animate snap
//! as before, and a key, a click or the input method ends the request.
//! [`crate::extension::layout::DocumentLayout::set_animate_undo_redo`] animates
//! the view's own Undo and Redo the same way.
//!
//! ```
//! # #[cfg(all(feature = "automerge", feature = "internals"))] {
//! use proseframe::model::{BlockType, Document, Range};
//! use proseframe::view::test_host::TestHost;
//!
//! let mut doc = Document::new();
//! doc.insert(1, "so we went down to the river").unwrap();
//! doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
//! doc.insert(doc.len(), "and it was cold").unwrap();
//! let mut host = TestHost::new(doc);
//! host.set_reduced_motion(false); // the test host starts with it on
//! host.set_reflow(true);
//! host.prepare();
//!
//! // "the river" goes to the start of the next paragraph.
//! host.animate_next_edit();
//! let doc = host.editor.document_mut();
//! let next = doc.block(1).unwrap().range.start;
//! doc.delete(Range::new(next, next + 1)).unwrap(); // the two join
//! doc.insert(next, " ").unwrap();
//! let the = 1 + "so we went down to".len();
//! doc.delete(Range::new(the, the + 1)).unwrap(); // and split before "the"
//! doc.split_block(the, BlockType::Paragraph).unwrap();
//! let frame = host.prepare();
//! assert!(frame.reflow.is_some() && host.reflow().is_moving());
//! # }
//! ```
//!
//! An edit renumbers blocks and moves text between them, so the page
//! before is matched to the page after by its text rather than by block
//! and byte. Blocks the edit did not touch keep their identity
//! ([`crate::extension::layout::BlockLayout::key`]). Between them, whole
//! blocks are compared first, so a paragraph the edit left as it was
//! keeps its identity whatever happened around it, and then words, spaces
//! and block markers, in order (a shortest edit script). A character in a
//! word both pages have is the same character wherever its block went,
//! however the host made the edit: as a marker moved, or as two
//! paragraphs deleted and typed again. Then:
//!
//! - **Rows are paired**, before with after and in order, so that as many
//!   glyphs as possible stay on their pair; a block kept whole pairs its
//!   rows by number, as a change of what is hidden does. A piece that
//!   stays on its pair slides, one that goes to a later row leaves its
//!   line to the right and enters from the left, one that goes to an
//!   earlier row the reverse: the same rule, now across blocks, so words
//!   moved to the next paragraph leave their line to the right and come
//!   in at the start of the next.
//! - **Text the edit put in** fades in where it is
//!   ([`PieceKind::Insert`]); **text it took out** fades out where it was
//!   ([`PieceKind::Delete`]); a character whose glyph the edit changed (a
//!   mark, a font) is both. Typed text is put in, so it fades.
//! - **A paragraph put in or taken out whole** fades, and what is below
//!   slides ([`BlockRole::FadesIn`], [`BlockRole::FadesOut`]); a block the
//!   edit removed has an index past the last block of the page after
//!   ([`BlockMotion::index`]) and its index before
//!   ([`BlockMotion::index_before`]).
//! - **A block whose letters the edit left as they were**, changing only
//!   its marks and so what it hides, moves as a change of what is hidden
//!   moves it, with no fade, though it was far from the viewport before
//!   the edit or its layout was dropped: an undo of a hide brings it in
//!   at full opacity from where it was. The layout knows a block's letters
//!   once it has laid the block out since they last changed; a block it
//!   has not fades in as a changed one does.
//! - **The presentation's gaps** are matched by the block below them: one
//!   on both pages rides its block and changes height, one that opens
//!   grows from nothing and fades in, one that closes the reverse
//!   ([`Moment::gaps`]).
//!
//! A drawing of an extension's own follows the text as it does after a
//! change of what is hidden, with three more answers:
//! [`Moment::range`] takes positions of the page after (the document as
//! it is now) and has no box for text the edit took out; [`Reflow::edit`]
//! maps a position of the page before to the page after ([`EditMap`]),
//! across a split or a join, for a mark an extension keeps of its own;
//! and [`Moment::gaps`] says where each gap is and how opaque what it
//! holds should be, so a header drawn in a gap moves and fades with its
//! block. [`Moment::row`] and [`Moment::point`] of [`Page::Before`] take
//! the page before's block indices and places. The motion matches only
//! what it draws: a block far from the viewport on both pages is not
//! compared, and its positions map to nothing.
//!
//! # The timeline
//!
//! One progress `p` from 0 to 1 runs the whole motion. Within it each
//! part has its own [`Span`]: when the words fade against when the gap
//! closes ([`ReflowTuning::words`]), when blocks fade against when the
//! page slides ([`ReflowTuning::blocks`]), and the two halves of a line
//! change ([`ReflowTuning::line_overlap`]). Showing plays the hiding
//! timeline backwards, each part keeping its own curve, so "fade, then
//! close the gap" shows as "open the gap, then fade in". A part on a
//! [`Spring`] starts where its span starts and runs until it settles.
//!
//! # Front ends
//!
//! Proseframe computes every glyph's place and opacity; a front end needs
//! one ability to draw them, painting one glyph of a line it shaped at a
//! place and an opacity ([`crate::adapter::front_end::paint::Hooks::paint_glyphs`]), and
//! says it has it ([`crate::extension::shaper::Shaper::paints_glyphs`]). Both
//! have defaults that cannot: a front end that implements neither still
//! compiles, and snaps. GPUI's and egui's do both.
//!
//! While a motion runs, the front end core's frame
//! ([`crate::adapter::front_end::Bound::prepare`]) hands back
//! [`crate::extension::frame::Prepared::reflow`], a [`ReflowFrame`], and the
//! front end paints it with [`paint`](crate::adapter::front_end::reflow::paint) (through a painter whose exposed
//! blocks are [`ReflowFrame::blocks`]) instead of the frame's steps. A
//! block that fades is painted through [`Faded`]; a hook or a renderer
//! that draws with its own backend rather than the painter reads
//! [`crate::extension::Painter::opacity`] to fade with it.
//!
//! # The height of a view fitted to its content
//!
//! While a motion runs, the view is as tall as the motion has it at each
//! frame ([`crate::adapter::front_end::FrontEnd::fitted_height`],
//! [`crate::adapter::front_end::FrontEnd::take_height_change`], GPUI's
//! `EditorEvent::HeightChanged`), and the height it comes to rest at is
//! announced apart, once per change
//! ([`crate::adapter::front_end::FrontEnd::settled_height`],
//! [`crate::adapter::front_end::FrontEnd::take_settled_height_change`],
//! GPUI's `EditorEvent::HeightSettled`).

mod curve;
mod driver;
mod edit;
mod moment;
pub(crate) mod motion;
pub(crate) mod paint;
mod timing;

pub use crate::view::paint::Faded;
pub use curve::{Curve, CustomCurve, MAX_SPRING_MS, Spring};
pub use driver::{Driver, ReflowClock};
pub use edit::EditMap;
pub use moment::{
    AtomAt, BlockAt, DecorationAt, GapAt, GlyphDraw, Moment, Page, PlaceholderAt, RangeAt, TableAt,
};
pub use motion::{
    After, BlockMotion, BlockRole, Follow, GapMotion, Piece, PieceDecoration, PieceKind, Reflow,
    SourceGlyph, TableMotion,
};
pub(crate) use motion::{GapShot, Snapshot, TableShot};
pub(crate) use paint::ReflowFrame;
pub(crate) use paint::frame_presented;
pub use timing::{Order, Phasing, ReflowTuning, Span, Timeline};
