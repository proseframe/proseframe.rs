//! Comments as one feature ([`feature`]): range annotation kinds drawn with
//! a wash by the view itself, on every front end. An application restyles
//! a kind with [`CommentsFeature::look`], and adds kinds with their own
//! looks, without painting its own.
//!
//! ```
//! use proseframe::document::{Kit, comments};
//! use proseframe::view::look::{Ink, Line, Look, Wash};
//! use proseframe::view::Color;
//!
//! let comments = comments::feature("comment")
//!     .look(
//!         "comment",
//!         Look::drawn().with_wash(Wash::new(Ink::pair(Color::rgba(0xffd54f55), Color::rgba(0xffd54f33))).radius(2.0)),
//!     )
//!     .look("question", Look::drawn().with_underline(Line::dotted(Ink::theme(|t| t.link))));
//! let kit = Kit::rich_text().with(comments)?;
//! assert_eq!(kit.features(), ["comments"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use crate::document::Feature;
use crate::view::look::{Ink, Look};
use crate::view::theme::Color;

pub(crate) const FEATURE: &str = "comments";

/// The comments feature, before it goes in a kit ([`feature`]).
#[derive(Clone, Debug)]
pub struct CommentsFeature {
    kinds: Vec<(String, Look)>,
}

/// Comments of the range annotation kind `kind`, washed in the built-in
/// comment ink.
pub fn feature(kind: impl Into<String>) -> CommentsFeature {
    CommentsFeature {
        kinds: vec![(kind.into(), default_look())],
    }
}

fn default_look() -> Look {
    Look::wash(Ink::pair(
        Color::rgba(0xf9_c7_4f_59),
        Color::rgba(0xf9_c7_4f_38),
    ))
}

impl CommentsFeature {
    /// How comments of `kind` look. A kind not in the feature yet is added
    /// with this look.
    #[must_use]
    pub fn look(mut self, kind: impl Into<String>, look: Look) -> CommentsFeature {
        let kind = kind.into();
        match self.kinds.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, had)) => *had = look,
            None => self.kinds.push((kind, look)),
        }
        self
    }
}

impl From<CommentsFeature> for Feature {
    fn from(built: CommentsFeature) -> Feature {
        built
            .kinds
            .into_iter()
            .fold(Feature::new(FEATURE), |feature, (kind, look)| {
                feature.annotation(kind, look)
            })
    }
}
