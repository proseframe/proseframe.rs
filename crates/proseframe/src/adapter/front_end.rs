//! For a front-end author: what a GUI toolkit's adapter builds on.
//!
//! Nothing here names a UI framework. A document is laid out, measured,
//! hit-tested and decorated the same way whoever paints it; a front end
//! supplies a shaper, a surface to paint on, the clipboard and the
//! platform's input. Three do: `proseframe::gpui` (a retained toolkit),
//! `proseframe::egui` (immediate mode) and `proseframe-cosmic` (a
//! windowless rasterizer that writes pages to PNG). The extension API they
//! host is [`crate::extension`].
//!
//! # Writing an adapter
//!
//! A toolkit's adapter drives a [`View`] through **eight doors** and lends
//! it the toolkit for each call ([`Toolkit`]). Start from [`View`]'s
//! documentation, which says what to call when.
//!
//! It **implements** four things:
//!
//! 1. [`Surface`], the verbs every frame is drawn in: two rectangle
//!    fills, a polyline, shaped glyphs ([`Glyphs`]), a clip and a part
//!    (each a scope the surface paints inside), and the opacity glyphs are
//!    drawn at.
//! 2. [`Clipboard`]: read and write the system clipboard's text, HTML and
//!    the token a copy puts beside its text ([`ClipContent`]).
//! 3. [`Platform`]: ask for a frame, set the cursor, take focus.
//! 4. A [`crate::extension::shaper::Shaper`], with its three required
//!    methods, whose lines answer the five methods of
//!    [`shaper::ShapedLineData`] (the core walks their glyphs). Until
//!    shaped lines are plain values, the toolkit also downcasts its own
//!    lines back to paint them ([`crate::extension::shaper::PaintGlyphs::downcast`],
//!    [`shaper::MarkerInk::downcast`]).
//!
//! It **calls** the doors: [`View::new`], [`View::event`],
//! [`View::measure`], [`View::frame`], [`View::ime`], [`View::ime_query`],
//! [`View::accessibility`] and [`View::accessibility_action`]. Each answers
//! a [`Response`] (or the frame's [`Framed`]); what the view needs of the
//! window meanwhile it asks through the [`Platform`] it was lent.
//!
//! The toolkit's own protocols stay its own: its widget or element, its
//! input method object (each of its calls one line onto [`View::ime`] or
//! [`View::ime_query`]), its key and pointer events turned into [`Event`]s,
//! and its accessibility tree built from [`View::accessibility`]'s nodes.
//!
//! A whole adapter, with a surface that only counts what it is asked to
//! draw:
//!
//! ```
//! use std::time::Duration;
//!
//! use proseframe::adapter::front_end::{
//!     Area, ClipContent, ClipKinds, Clipboard, Event, Glyphs, PartKey, Platform, Surface, Toolkit,
//!     View,
//! };
//! use proseframe::document::{Initial, Memory, Profile, Session};
//! use proseframe::extension::CursorIcon;
//! use proseframe::model::Schema;
//! use proseframe::view::theme::Color;
//! use proseframe::view::typography::Typography;
//! use proseframe::view::{MonoShaper, Rect};
//! use proseframe::{Document, SurfaceConfig};
//!
//! #[derive(Default)]
//! struct Counting {
//!     fills: usize,
//!     blocks: usize,
//! }
//!
//! impl Surface for Counting {
//!     fn fill_rect(&mut self, _: Rect, _: f32, _: Color) {
//!         self.fills += 1;
//!     }
//!     fn fill_bordered_rect(&mut self, _: Rect, _: f32, _: Color, _: f32, _: Color) {
//!         self.fills += 1;
//!     }
//!     fn stroke_polyline(&mut self, _: &[(f32, f32)], _: f32, _: Color) {}
//!     fn draw_glyphs(&mut self, glyphs: Glyphs<'_>) {
//!         if let Glyphs::Text(text) = glyphs {
//!             self.blocks += 1;
//!             for (_line, _at) in text.lines() {
//!                 // paint the line the toolkit's shaper made, at `_at`
//!             }
//!         }
//!     }
//!     fn clip(&mut self, _: Rect, paint: &mut dyn FnMut(&mut dyn Surface)) {
//!         paint(self);
//!     }
//!     fn part(&mut self, _: PartKey, paint: &mut dyn FnMut(&mut dyn Surface)) {
//!         paint(self);
//!     }
//!     fn set_opacity(&mut self, _: f32) {}
//! }
//!
//! #[derive(Default)]
//! struct Held(ClipContent);
//!
//! impl Clipboard for Held {
//!     fn read(&mut self, _: ClipKinds) -> ClipContent {
//!         self.0.clone()
//!     }
//!     fn write(&mut self, content: &ClipContent) {
//!         self.0 = content.clone();
//!     }
//! }
//!
//! #[derive(Default)]
//! struct Window {
//!     frames: usize,
//! }
//!
//! impl Platform for Window {
//!     fn request_frame(&mut self, _: Option<Duration>) {
//!         self.frames += 1;
//!     }
//!     fn set_cursor(&mut self, _: CursorIcon) {}
//!     fn request_focus(&mut self) {}
//! }
//!
//! let profile = Profile::new("notes", Schema::builtin(), SurfaceConfig::rich_text());
//! let doc = Document::create(Memory, profile, Session::new("p-17"), Initial::new())?;
//! let mut view = View::new(&doc, Typography::with_family("Mono", None), || {});
//!
//! let shaper = MonoShaper { advance: 10.0 };
//! let (mut clipboard, mut window) = (Held::default(), Window::default());
//! let mut kit = Toolkit { shaper: &shaper, clipboard: &mut clipboard, platform: &mut window };
//!
//! view.event(Event::Focus(true), &mut kit);
//! let typed = view.event(Event::Text("Agenda".into()), &mut kit);
//! assert!(typed.consumed);
//! assert_eq!(typed.changed, 1);
//!
//! let mut surface = Counting::default();
//! let framed = view.frame(Area::new((0.0, 0.0), (400.0, 300.0)), &mut kit, &mut surface);
//! assert!(!framed.again());
//! assert_eq!(surface.blocks, 1);
//! assert!(surface.fills > 0, "the background, at least");
//! assert!(window.frames > 0);
//! assert_eq!(doc.read(|read| read.plain_text().as_str().to_owned())?, "Agenda");
//! # Ok::<(), proseframe::document::Error>(())
//! ```
//!
//! # Below the doors
//!
//! Input reaches a view through the doors only: the controller that
//! sequences each event, and the event methods it backs, are the crate's
//! own. What the doors are built on for drawing stays public, for a
//! renderer that draws a document without a window or input
//! (`proseframe-cosmic` writes pages to PNG this way):
//!
//! - [`FrontEnd`], the state a view carries between frames (the scroll,
//!   the theme, the caret's blink, the extensions). [`Mount::open`] makes
//!   one for a document, beside its layout, and [`Mount::bind`] joins the
//!   two to the document as a [`Bound`] for one call.
//! - [`Bound::prepare`] lays out one frame, and [`Bound::prepare_settled`]
//!   repeats it until the scroll stops moving, for one still image;
//!   [`Bound::place`] says where document `(0, 0)` goes.
//! - [`paint::draw`] draws the prepared frame's steps onto a [`Surface`],
//!   placed and shaped as its [`paint::Scene`] says.
//! - The shaping helpers ([`shaper`]), the accessibility runs ([`a11y`]),
//!   the input method's UTF-16 arithmetic ([`ime`]) and the clipboard's
//!   payloads ([`clipboard`]), which a toolkit's own protocols convert
//!   from.

pub mod a11y;
pub mod binding;
pub mod blink;
pub mod clipboard;
#[cfg(feature = "internals")]
#[cfg_attr(docsrs, doc(cfg(feature = "internals")))]
pub mod control;
#[cfg(feature = "internals")]
#[cfg_attr(docsrs, doc(cfg(feature = "internals")))]
pub mod editing;
pub mod ime;
pub mod paint;
#[cfg(feature = "reflow")]
#[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
pub mod reflow;
#[cfg(feature = "internals")]
#[cfg_attr(docsrs, doc(cfg(feature = "internals")))]
pub mod reveal;
pub mod shaper;
mod view;

pub use crate::document::mount::Mount;
#[allow(
    unused_imports,
    unreachable_pub,
    reason = "empty without a toolkit with AccessKit, which src/lib.rs alone names"
)]
pub use crate::front_end_tree::*;
#[allow(
    unused_imports,
    unreachable_pub,
    reason = "empty without the GPUI adapter, which src/lib.rs alone names"
)]
pub use crate::gpui_front_end::*;
pub use crate::view::frame::FrameState;
#[doc(hidden)]
pub use crate::view::frame::FrameStats;
pub use crate::view::front_end::{Bound, FrontEnd};
pub use crate::view::glyphs::{RowGlyphs, row_glyphs};
pub use crate::view::layout::CellPosition;
pub use view::{
    A11yAction, Accessible, Area, BlockText, ClipContent, ClipKinds, Clipboard, Event, Framed,
    GlyphPlace, Glyphs, ImeAnswer, ImeEvent, ImeQuery, Label, PartKey, Platform, Pointer, Response,
    Surface, Toolkit, View,
};
