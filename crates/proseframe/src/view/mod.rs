//! How a view looks: typography, theme, the look of marks and
//! annotations, the presentation of blocks and gaps, how a view takes
//! its height, motion and drag tuning, search highlights, fonts, and the
//! clock.
//!
//! Nothing here names a UI framework: `proseframe::gpui` and
//! `proseframe::egui` read these settings and draw by them. An app sets
//! them on its view. The pieces a toolkit's adapter builds on are in
//! [`crate::adapter::front_end`], and the extension API, with the
//! layout an extension reads, in [`crate::extension`].
//!
//! - [`typography`], [`theme`], [`fonts`]: sizes, colors, what a face is.
//!   [`theme`] speaks the editor's own [`theme::Color`] and
//!   [`theme::Appearance`], so a backend converts at its own boundary.
//! - [`look`]: how a mark or an annotation kind is drawn.
//! - [`presentation`]: how a block or a gap between blocks is presented.
//! - [`fit`]: how a view takes its height, filling its host or fitting
//!   its content at the width it is given.
//! - `reflow`, behind the `reflow` feature: the motion of text that moves
//!   when an edit reflows it, and its tuning.
//! - [`block_drag`]: dragging a block by its handle, and its tuning.
//! - [`search`]: how search matches are highlighted.
//! - [`clock`]: the time the view's motion reads.
//! - `test_host`, behind the `internals` feature, is a front end with no
//!   window, for testing an extension: events sequenced as a window
//!   sequences them, frames drawn into a list.

pub(crate) mod a11y;
pub(crate) mod accessible;
pub(crate) mod bezier;
pub(crate) mod blink;
pub(crate) mod block_atoms;
pub mod block_drag;
pub(crate) mod bullet;
pub(crate) mod clipboard;
pub mod clock;
#[cfg_attr(
    not(feature = "internals"),
    allow(
        unreachable_pub,
        reason = "the internals feature reaches it as adapter::front_end::control"
    )
)]
pub(crate) mod control;
pub(crate) mod crossings;
#[cfg_attr(
    not(feature = "internals"),
    allow(
        unreachable_pub,
        reason = "the internals feature reaches it as adapter::front_end::editing"
    )
)]
pub(crate) mod editing;
pub(crate) mod extension;
pub mod fit;
pub mod fonts;
pub(crate) mod frame;
pub(crate) mod front_end;
pub(crate) mod glyphs;
#[cfg_attr(
    not(feature = "internals"),
    allow(
        unreachable_pub,
        reason = "the internals feature reaches the engine-side calls as adapter::front_end::ime"
    )
)]
pub(crate) mod ime;
pub(crate) mod inline;
#[cfg(feature = "internals")]
pub mod input;
#[cfg(not(feature = "internals"))]
pub(crate) mod input;
pub(crate) mod layout;
pub mod look;
pub(crate) mod node;
pub(crate) mod paint;
pub mod presentation;
#[cfg(feature = "reflow")]
#[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
pub mod reflow;
#[cfg_attr(
    not(feature = "internals"),
    allow(
        unreachable_pub,
        reason = "the internals feature reaches it as adapter::front_end::reveal"
    )
)]
pub(crate) mod reveal;
pub(crate) mod rules;
pub(crate) mod seam;
pub mod search;
pub(crate) mod shaper;
pub(crate) mod tables;
#[cfg(any(test, feature = "internals"))]
#[cfg_attr(docsrs, doc(cfg(feature = "internals")))]
pub mod test_host;
pub mod theme;
pub mod typography;

pub(crate) use extension::{BlockRenderer, Extension, InlineRenderer, TextColors};
pub use layout::Rect;
pub use look::Look;
pub use presentation::{Gap, GapHeight, NodeLook, Presentation};
#[cfg(feature = "testing")]
#[cfg_attr(docsrs, doc(cfg(feature = "testing")))]
pub use seam::Drawn;
#[cfg(feature = "internals")]
pub use shaper::MonoLine;
pub use shaper::MonoShaper;
pub use tables::TablePainting;
pub use theme::{Appearance, Color, MarkColors, Theme};
pub use typography::{FontVariation, Typography};
