#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(any(feature = "egui", feature = "gpui-crates"))]
mod accesskit_runs;
pub mod adapter;
pub mod document;
#[cfg(feature = "egui")]
#[cfg_attr(docsrs, doc(cfg(feature = "egui")))]
pub mod egui;
pub mod engine;
pub mod extension;
#[cfg(feature = "gpui-crates")]
#[cfg_attr(docsrs, doc(cfg(feature = "gpui-crates")))]
pub mod gpui;
pub mod model;
pub mod store;
pub mod view;
#[cfg_attr(not(feature = "gpui-crates"), allow(dead_code, unused_imports))]
mod view_source;

#[cfg(any(feature = "egui", feature = "gpui-crates"))]
#[path = "adapter/front_end/view_adapters.rs"]
mod view_adapters;

#[cfg(any(feature = "egui", feature = "gpui-crates"))]
#[path = "adapter/front_end/tree.rs"]
mod tree;

mod front_end_tree {
    #[cfg(any(feature = "egui", feature = "gpui-crates"))]
    #[cfg_attr(docsrs, doc(cfg(any(feature = "egui", feature = "gpui-crates"))))]
    pub use crate::tree::{Tree, TreeNode};
}

mod gpui_extension {
    #[cfg(feature = "gpui-crates")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gpui-crates")))]
    pub use crate::gpui::{
        doors::ViewGeometry,
        image::{ImagePrepaint, NodeImageElement},
        node::{GpuiNodeView, nested_editor},
        painter::{GpuiPainter, GpuiTarget},
    };
}

mod gpui_front_end {
    #[cfg(all(feature = "gpui-crates", feature = "testing"))]
    pub use crate::gpui::doors::ViewFrontEnd;
    #[cfg(all(feature = "gpui-crates", not(feature = "testing")))]
    #[allow(unused_imports, reason = "only a build with testing reaches the trait")]
    pub(crate) use crate::gpui::doors::ViewFrontEnd;
}

/// The document, its writes and reads, sync, plugins and features
/// ([`document`]).
pub use document::{
    Changed, Checkpoint, Delivered, Document, Edit, EditOptions, Feature, Initial, Kit, Look,
    Notice, Packet, Plugin, PluginKey, Profile, Read, Received, Session, Watch, Where,
};
/// Commands, their outcomes, the selection and the surface configuration
/// ([`engine`]).
pub use engine::{Command, Outcome, Selection, SurfaceConfig};
/// Places, ranges, blocks, fragments, the schema, marks and annotations
/// ([`model`]).
pub use model::{
    Annotation, Block, BlockId, BlockRef, BlockType, Fragment, Mark, Place, Schema, TextRange,
};
/// The shipped backends: `Memory`, and `Automerge` and `Yrs` behind their
/// features ([`document::Backend`]).
pub use store::backend::markers::*;
/// The view's theme, typography, colors and rectangles ([`view`]).
pub use view::{Color, Rect, Theme, Typography};
