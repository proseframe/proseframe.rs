//! How a view looks: typography, theme, the look of marks and
//! annotations, the presentation of blocks and gaps, how a view takes
//! its height, motion and drag tuning, search highlights, fonts, and the
//! clock.

pub(crate) mod a11y;
pub(crate) mod accessible;
pub mod autoscroll;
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
