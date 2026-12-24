//! Smooth reflow when what is hidden changes: with the motion on, hiding
//! or showing text ([`crate::engine::hidden`]) slides and fades the page
//! to its new place instead of snapping, and so does an edit a host asks
//! to animate ([After an edit](#after-an-edit)).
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

mod curve;
mod driver;
mod edit;
mod moment;
pub(crate) mod motion;
pub(crate) mod paint;
mod timing;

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
